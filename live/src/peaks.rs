//! Finds a step which takes longer again and again at the same distance. Such peaks are too rare for
//! the slowest 1 %, but tell that a driver or a timer causes them, as load has no rhythm.

use std::collections::VecDeque;

/// How much longer than usual a step takes in a peak, in milliseconds.
const LONGER: f32 = 0.7;
/// Peaks closer than this many frames are one.
const APART: u64 = 20;
/// With many peaks, most gaps are just over `APART`, which is no rhythm.
const MIN_RHYTHM: u64 = 3 * APART;
const MAX_PEAKS: usize = 2000;
const MIN_GAPS: usize = 15;
/// The share of the gaps which need the same length. With random peaks, it is a few percent.
const SHARE: f64 = 0.3;

#[derive(Debug, Clone, Copy)]
struct Peak {
    frame: u64,
    shown: u64,
    extra: f32,
}

#[derive(Debug, Clone, Default)]
pub struct Peaks {
    list: VecDeque<Peak>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rhythm {
    pub frames: u64,
    /// In microseconds.
    pub time: u64,
    /// Whether the number of frames stays the same more than the time.
    pub by_frames: bool,
    /// How much longer the step takes, in milliseconds.
    pub extra: f32,
    /// The share of the gaps with this length.
    pub share: f64,
}

impl Peaks {
    /// `extra` is how much longer than usual the step took, in milliseconds.
    pub fn add(&mut self, frame: u64, shown: u64, extra: f32) {
        let last = self.list.back().map_or(0, |last| last.frame + APART);
        if extra < LONGER || frame <= last {
            return;
        }
        self.list.push_back(Peak {
            frame,
            shown,
            extra,
        });
        if self.list.len() > MAX_PEAKS {
            self.list.pop_front();
        }
    }

    pub fn rhythm(&self) -> Option<Rhythm> {
        let gaps = |of: fn(&Peak) -> u64| -> Vec<u64> {
            let next = self.list.iter().skip(1);
            next.zip(&self.list).map(|(b, a)| of(b) - of(a)).collect()
        };
        let (frames, times) = (gaps(|peak| peak.frame), gaps(|peak| peak.shown));
        let by_frames = most_common(&frames, 2);
        let by_time = most_common(&times, 2000);
        let (gaps, (share, gap), tolerance, is_frames) = match (by_frames, by_time) {
            (Some(a), Some(b)) if b.0 > a.0 => (&times, b, 2000, false),
            (Some(a), _) => (&frames, a, 2, true),
            (None, Some(b)) => (&times, b, 2000, false),
            (None, None) => return None,
        };
        let same: Vec<usize> = (0..gaps.len())
            .filter(|i| gaps[*i].abs_diff(gap) <= slack(gap, tolerance))
            .collect();
        let median = |of: &dyn Fn(usize) -> f64| {
            let mut values: Vec<f64> = same.iter().map(|i| of(*i)).collect();
            values.sort_by(f64::total_cmp);
            values[values.len() / 2]
        };
        let length = median(&|i| frames[i] as f64) as u64;
        if share < SHARE || length < MIN_RHYTHM {
            return None;
        }
        Some(Rhythm {
            frames: length,
            time: median(&|i| times[i] as f64) as u64,
            by_frames: is_frames,
            extra: median(&|i| f64::from(self.list[i + 1].extra)) as f32,
            share,
        })
    }
}

fn slack(gap: u64, least: u64) -> u64 {
    (gap / 100).max(least)
}

/// The gap which explains the most of them, and the share which it explains. A peak in between can be
/// missing, so twice and three times the gap count too.
fn most_common(gaps: &[u64], least: u64) -> Option<(f64, u64)> {
    if gaps.len() < MIN_GAPS {
        return None;
    }
    let mut sorted = gaps.to_vec();
    sorted.sort_unstable();
    let near = |gap: u64, slack: u64| {
        let from = sorted.partition_point(|other| *other < gap.saturating_sub(slack));
        sorted.partition_point(|other| *other <= gap + slack) - from
    };
    let explained = |gap: u64| -> usize {
        let multiples = (1..=3).map(|n| near(gap * n, slack(gap, least) * n));
        multiples.sum()
    };
    let (_, best, gap) = sorted
        .iter()
        // Half of the real gap would explain as much, but nothing has it.
        .map(|gap| (near(*gap, slack(*gap, least)), explained(*gap), *gap))
        .filter(|(same, all, _)| same * 2 >= *all)
        .max_by_key(|(same, all, _)| (*all, *same))?;
    Some((best as f64 / gaps.len() as f64, gap))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Numbers which look random, and are the same each time.
    fn random(seed: &mut u64) -> u64 {
        *seed ^= *seed << 13;
        *seed ^= *seed >> 7;
        *seed ^= *seed << 17;
        *seed
    }

    #[test]
    fn finds_a_rhythm_among_other_peaks() {
        let (mut peaks, mut seed) = (Peaks::default(), 5);
        for frame in 1..40_000 {
            if frame % 341 == 0 {
                peaks.add(frame, frame * 5556, 1.6);
            } else if random(&mut seed) % 1500 == 0 {
                peaks.add(frame, frame * 5556, 2.);
            }
            peaks.add(frame, frame * 5556, 0.1);
        }
        let rhythm = peaks.rhythm().unwrap();
        assert!(rhythm.frames.abs_diff(341) <= 3, "{rhythm:?}");
        assert!((rhythm.extra - 1.6).abs() < 0.01 && rhythm.by_frames);
    }

    #[test]
    fn a_timer_has_the_same_time() {
        // The game makes 300 to 1000 frames per second.
        let (mut peaks, mut seed) = (Peaks::default(), 5);
        let (mut time, mut next) = (0, 300_000);
        for frame in 1..60_000 {
            time += 1000 + (time / 5_000_000 % 3) * 1000 + random(&mut seed) % 100;
            if time >= next {
                next += 300_000;
                peaks.add(frame, time, 0.8);
            }
        }
        let rhythm = peaks.rhythm().unwrap();
        assert!(rhythm.time.abs_diff(300_000) < 5000, "{rhythm:?}");
        assert!(!rhythm.by_frames);
    }

    #[test]
    fn random_peaks_have_no_rhythm() {
        for start in 1..200 {
            let (mut peaks, mut seed) = (Peaks::default(), start * 7919);
            // Also so many that each one comes right after the one before.
            let often = 1 + start * start / 10;
            for frame in 1..100_000 {
                if random(&mut seed) % often == 0 {
                    peaks.add(frame, frame * 1000 + random(&mut seed) % 300, 1.);
                }
            }
            assert_eq!(peaks.rhythm(), None, "{often}");
        }
    }
}
