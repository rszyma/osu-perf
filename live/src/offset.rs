//! Finds out if the offset stays the same during a map: how much later or earlier than usual the
//! screen shows each position of the song.

use std::ops::Range;

const SECOND: u64 = 1_000_000;
/// A larger change in milliseconds is a skip, a pause or a restart.
const JUMP: f64 = 30.;
/// The game's clock needs a moment to settle after the song starts.
const SETTLES: usize = 2;
/// The shortest part of a map which counts, in seconds.
const MIN_SECONDS: usize = 10;
const MIN_FRAMES: usize = 10;
/// Over how many seconds the speed of the sound card's clock is measured, and how often at least.
const APART: usize = 10;
const MIN_SPEEDS: usize = 15;

/// One second of a map, in milliseconds.
#[derive(Debug, Clone, Copy)]
struct Point {
    /// In microseconds.
    time: u64,
    /// Parts without a jump have the same number.
    part: u32,
    /// The speed of the song, such as 1.5 with DT.
    speed: f64,
    /// The time of the update minus the position in the song.
    song: f64,
    /// From the update to the screen.
    picture: f64,
}

#[derive(Debug, Clone, Default)]
pub struct Offsets {
    /// The frames of the current second: update, song and screen in milliseconds.
    frames: Vec<[f64; 3]>,
    second: u64,
    points: Vec<Point>,
}

/// How far the offset was from the usual one of this part of the map, in milliseconds. More is later.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Drift {
    /// In microseconds.
    pub time: u64,
    pub part: u32,
    pub song: f32,
    pub picture: f32,
}

impl Drift {
    pub fn total(&self) -> f32 {
        self.song + self.picture
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stability {
    /// The difference between the earliest and the latest second of a map, in milliseconds.
    pub usual: f32,
    pub most: f32,
    /// The second of the worst map which was the farthest from its usual offset.
    pub farthest: Drift,
    /// Whether the song caused more of it than the picture.
    pub by_song: bool,
}

fn median(mut all: Vec<f64>) -> Option<f64> {
    all.sort_by(f64::total_cmp);
    all.get(all.len().checked_sub(1)? / 2).copied()
}

fn range(all: impl Iterator<Item = f32> + Clone) -> f32 {
    all.clone().fold(f32::MIN, f32::max) - all.fold(f32::MAX, f32::min)
}

impl Offsets {
    /// All in nanoseconds.
    pub fn add(&mut self, update: u64, song: i64, shown: u64) {
        let second = update / 1000 / SECOND;
        if second != self.second {
            self.finish_second();
            self.second = second;
        }
        self.frames
            .push([update as f64 / 1e6, song as f64 / 1e6, shown as f64 / 1e6]);
    }

    pub fn finish_second(&mut self) {
        let frames = std::mem::take(&mut self.frames);
        let (Some(first), Some(last)) = (frames.first(), frames.last()) else {
            return;
        };
        let took = last[0] - first[0];
        // The speed can be set in steps of 0.01.
        let speed = ((last[1] - first[1]) / took * 100.).round() / 100.;
        if frames.len() < MIN_FRAMES || took < 500. || speed.is_nan() || speed < 0.01 {
            return;
        }
        let song: Vec<f64> = frames.iter().map(|f| f[0] - f[1] / speed).collect();
        let (min, max) = song
            .iter()
            .fold((f64::MAX, f64::MIN), |(a, b), x| (a.min(*x), b.max(*x)));
        if max - min > JUMP {
            return;
        }
        let picture = frames.iter().map(|f| f[2] - f[0]).collect();
        let (Some(song), Some(picture)) = (median(song), median(picture)) else {
            return;
        };
        let time = ((first[0] + last[0]) * 500.) as u64;
        let part = self.points.last().map_or(0, |before| {
            let goes_on = before.speed == speed
                && (before.time..before.time + 3 * SECOND).contains(&time)
                && (song - before.song).abs() < JUMP;
            before.part + u32::from(!goes_on)
        });
        self.points.push(Point {
            time,
            part,
            speed,
            song,
            picture,
        });
    }

    /// The clocks of the sound card and the computer never run at exactly the same speed. The game follows
    /// the sound card, so this is no drift.
    fn card_speed(&self) -> Option<f64> {
        let pairs = self.points.iter().zip(self.points.iter().skip(APART));
        let speeds: Vec<f64> = pairs
            .filter(|(a, b)| a.part == b.part)
            .map(|(a, b)| (b.song - a.song) / (b.time - a.time) as f64)
            .collect();
        (speeds.len() >= MIN_SPEEDS).then(|| median(speeds))?
    }

    /// One for each second, without the short parts.
    pub fn drifts(&self) -> Vec<Drift> {
        let Some(card) = self.card_speed() else {
            return Vec::new();
        };
        let parts = self.points.chunk_by(|a, b| a.part == b.part);
        let parts = parts.filter_map(|part| part.get(SETTLES..));
        let mut drifts = Vec::new();
        for part in parts.filter(|part| part.len() >= MIN_SECONDS) {
            let song = |p: &Point| p.song - (p.time - part[0].time) as f64 * card;
            let usual_song = median(part.iter().map(song).collect()).unwrap_or_default();
            let usual_picture =
                median(part.iter().map(|p| p.picture).collect()).unwrap_or_default();
            drifts.extend(part.iter().map(|p| Drift {
                time: p.time,
                part: p.part,
                song: (song(p) - usual_song) as f32,
                picture: (p.picture - usual_picture) as f32,
            }));
        }
        drifts
    }

    /// The second in this time, in microseconds, which was the farthest from the usual offset.
    pub fn farthest_in(&self, times: Range<u64>) -> Option<Drift> {
        let drifts = self.drifts().into_iter();
        drifts
            .filter(|drift| times.contains(&drift.time))
            .max_by(|a, b| a.total().abs().total_cmp(&b.total().abs()))
    }

    pub fn stability(&self) -> Option<Stability> {
        let drifts = self.drifts();
        let parts = drifts.chunk_by(|a, b| a.part == b.part);
        let mut parts: Vec<_> = parts
            .map(|part| (range(part.iter().map(Drift::total)), part))
            .collect();
        parts.sort_by(|a, b| a.0.total_cmp(&b.0));
        let (most, worst) = *parts.last()?;
        let farthest = worst
            .iter()
            .max_by(|a, b| a.total().abs().total_cmp(&b.total().abs()))?;
        let song = range(worst.iter().map(|drift| drift.song));
        let picture = range(worst.iter().map(|drift| drift.picture));
        Some(Stability {
            usual: parts[(parts.len() - 1) / 2].0,
            most,
            farthest: *farthest,
            by_song: song > picture,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 180 frames per second. The offset in milliseconds is added to the song and to the picture.
    fn play(
        offsets: &mut Offsets,
        from: f64,
        seconds: u32,
        speed: f64,
        added: impl Fn(f64) -> [f64; 2],
    ) {
        for i in 0..seconds * 180 {
            let ms = f64::from(i) * 1000. / 180.;
            let [song, picture] = added(ms / 1000.);
            let update = from * 1000. + ms;
            // A sound card which is 0.005 % too slow: 9 ms after 3 minutes.
            let position = (ms * 0.99995 - song) * speed;
            let shown = update + 5. + picture;
            offsets.add(
                (update * 1e6) as u64,
                (position * 1e6) as i64,
                (shown * 1e6) as u64,
            );
        }
        offsets.finish_second();
    }

    #[test]
    fn the_clock_of_the_sound_card_is_no_drift() {
        for speed in [0.75, 1., 1.5] {
            let mut offsets = Offsets::default();
            play(&mut offsets, 100., 180, speed, |_| [0., 0.]);
            let stability = offsets.stability().unwrap();
            assert!(stability.most < 0.05, "{speed}: {stability:?}");
        }
    }

    #[test]
    fn finds_a_shift_and_its_cause() {
        for by_song in [true, false] {
            let mut offsets = Offsets::default();
            play(&mut offsets, 100., 60, 1., |s| {
                let shift = if s < 40. { 0. } else { 2. };
                if by_song { [shift, 0.] } else { [0., shift] }
            });
            let stability = offsets.stability().unwrap();
            assert!((stability.most - 2.).abs() < 0.1, "{stability:?}");
            assert_eq!(stability.by_song, by_song);
            assert!(stability.farthest.time >= 139 * SECOND);
            assert!(
                offsets
                    .farthest_in(110 * SECOND..120 * SECOND)
                    .unwrap()
                    .total()
                    .abs()
                    < 0.1
            );
        }
    }

    #[test]
    fn finds_a_slow_drift_of_the_picture() {
        let mut offsets = Offsets::default();
        play(&mut offsets, 100., 120, 1., |s| [0., s / 40.]);
        let stability = offsets.stability().unwrap();
        assert!((stability.most - 3.).abs() < 0.2, "{stability:?}");
    }

    #[test]
    fn a_skip_and_a_new_map_are_no_drift() {
        let mut offsets = Offsets::default();
        play(&mut offsets, 100., 60, 1., |s| {
            [if s < 20.5 { 0. } else { -700. }, 0.]
        });
        play(&mut offsets, 200., 40, 1.5, |_| [0., 3.]);
        let stability = offsets.stability().unwrap();
        assert!(stability.most < 0.1, "{stability:?}");
    }

    #[test]
    fn tells_nothing_without_enough_of_a_map() {
        let mut offsets = Offsets::default();
        play(&mut offsets, 100., 15, 1., |_| [0., 0.]);
        assert_eq!(offsets.stability(), None);
    }
}
