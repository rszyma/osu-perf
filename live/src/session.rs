//! What happened while the game was played: matches the frames of niri and osu!, and finds the
//! stutter and its causes.

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::ops::Range;

use crate::input::{
    BassWrites, Check, Clocks, Game, Input, LateFrame, NiriFrame, NiriOutput, NiriPress, OsuFrame,
    OsuLine, SoundBuffer, Suspect, VideoMemory,
};
use crate::offset::Offsets;
use crate::peaks::{Peaks, Rhythm};
use crate::view::{plural, thousands};

/// The steps from an input to the screen.
pub const STEPS: usize = 10;
/// How long an input waits on average for the next update which gets to the screen. Without it,
/// tearing would look slower than one frame per refresh, as the many frames make the GPU busy.
pub const WAITS_FOR_UPDATE: usize = 0;
pub const UPDATES: usize = 1;
pub const DRAWS: usize = 3;
pub const GPU: usize = 4;
/// From when the GPU was done until niri had the frame. The driver, the connection or niri can take
/// this time, and the logs do not tell which, so it belongs to none of them.
pub const TO_NIRI: usize = 5;
/// The first step of niri.
pub const NIRI: usize = 6;
pub const WAITS_FOR_NIRI: usize = 6;
pub const RENDERS: usize = 7;
pub const WAITS_FOR_SCREEN: usize = 8;
/// The pause between two pictures, in which nothing can change anymore. It depends on the display mode.
pub const BLANKING: usize = 9;

const SECOND: u64 = 1_000_000;
/// How many frames to keep with all their steps: about 90 minutes at 180 Hz.
const MAX_FRAMES: usize = 1_000_000;
/// How many key presses to keep: some hours.
const MAX_PRESSES: usize = 100_000;
/// How many frames after a stutter each second keeps for good.
const MAX_NOTABLE: usize = 8;
/// Stutter so soon after a break comes from what loads then.
const SETTLE: u64 = 2 * SECOND;
/// The shortest stutter which is a freeze.
const FREEZE: u64 = 50_000;
/// osu! always draws, so a gap is a freeze, but not when it is that long.
const LONGEST_FREEZE: u64 = 5 * SECOND;
/// Other apps draw nothing when nothing changes.
const LONGEST_FREEZE_OF_APPS: u64 = SECOND / 4;
/// A finished frame which waits longer than this belongs to a window which was not visible.
const HIDDEN: u64 = SECOND / 4;
/// Width of the bins of the latency histograms.
const BIN_US: u32 = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cause {
    Freeze,
    Gpu,
    Cpu,
    /// Without osu!'s log, the game was too slow.
    Game,
    Niri,
    Display,
    /// A thread of the game was ready to run, but something else had the CPU.
    Waited,
    /// .NET paused the game to clean up its memory.
    Collected,
    /// A thread of the game slept in the middle of its work.
    Blocked,
    /// The frame was finished, but niri got it late.
    Handover,
    /// The frame was finished too late for its refresh, so a newer one replaced it.
    Missed,
    Unknown,
}

impl Cause {
    pub const ALL: [Self; 12] = [
        Self::Freeze,
        Self::Gpu,
        Self::Cpu,
        Self::Game,
        Self::Niri,
        Self::Display,
        Self::Waited,
        Self::Collected,
        Self::Blocked,
        Self::Handover,
        Self::Missed,
        Self::Unknown,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Freeze => "Freeze",
            Self::Gpu => "GPU too slow",
            Self::Cpu => "CPU too slow",
            Self::Game => "Slow game",
            Self::Niri => "Niri too slow",
            Self::Display => "Display late",
            Self::Waited => "Waited for CPU",
            Self::Collected => "Memory cleanup",
            Self::Blocked => "Blocked",
            Self::Handover => "Handed over late",
            Self::Missed => "Just too late",
            Self::Unknown => "Unknown",
        }
    }
}

/// What made a frame finish later than planned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LateReason {
    Gpu,
    Cpu,
    /// The draw thread had to wait for an update.
    Update,
    /// The draw thread woke up too late.
    Start,
    /// It was finished as planned, so the plan was too tight.
    Plan,
}

impl LateReason {
    pub const ALL: [Self; 5] = [Self::Gpu, Self::Cpu, Self::Update, Self::Start, Self::Plan];

    pub fn name(self) -> &'static str {
        match self {
            Self::Gpu => "the GPU took longer",
            Self::Cpu => "the CPU took longer",
            Self::Update => "late update",
            Self::Start => "late start",
            Self::Plan => "ready as planned",
        }
    }
}

/// What a thread did in the time which a step took longer than normal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    Worked,
    Waited,
    Collected,
    Slept,
}

/// Why a step of the game took longer than normal.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Held {
    pub why: Why,
    /// `UPDATES` for the update thread, or `DRAWS` for the draw thread.
    pub step: usize,
    /// How long the thread did that, in milliseconds.
    pub ms: f32,
}

impl Held {
    /// None if the thread worked, as the CPU can be slow then.
    fn cause(self) -> Option<Cause> {
        match self.why {
            Why::Worked => None,
            Why::Waited => Some(Cause::Waited),
            Why::Collected => Some(Cause::Collected),
            Why::Slept => Some(Cause::Blocked),
        }
    }

    pub fn thread(self) -> &'static str {
        if self.step == UPDATES {
            "update"
        } else {
            "draw"
        }
    }
}

/// What a thread did during a step, in milliseconds. It slept for the rest.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Usage {
    cpu: f32,
    waited: f32,
    collected: f32,
}

impl Usage {
    fn new(cpu: Option<u64>, waited: Option<u64>, collected: Option<u64>) -> Option<Self> {
        let ms = |ns: u64| ns as f32 / 1e6;
        Some(Self {
            cpu: ms(cpu?),
            waited: ms(waited?),
            collected: ms(collected?),
        })
    }

    /// `took` and `normal` are the time of the step now and normally, and `normal_cpu` is how long the
    /// thread runs in it normally.
    fn held(self, step: usize, took: f32, normal: f32, normal_cpu: f32) -> Option<Held> {
        let extra = took - normal;
        if extra <= 0. {
            return None;
        }
        // The thread which cleans up runs meanwhile, and the others sleep.
        let (why, ms) = if self.collected >= extra / 2. {
            (Why::Collected, self.collected)
        } else if self.waited >= extra / 2. {
            (Why::Waited, self.waited)
        } else {
            let slept = (took - self.cpu - self.waited).max(0.);
            if slept - (normal - normal_cpu) > self.cpu - normal_cpu {
                (Why::Slept, slept)
            } else {
                (Why::Worked, self.cpu)
            }
        };
        Some(Held { why, step, ms })
    }
}

/// The frame which missed its refresh, so that the frame before stayed.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Late {
    pub reason: LateReason,
    /// How much later than planned it was finished, in microseconds.
    pub by: u32,
    /// Why its slow step was slow, if osu! tells.
    held: Option<Held>,
}

/// In microseconds. VRR hides less than this well.
pub const STRETCHED: u32 = 500;

/// A refresh which VRR made longer, as the frame came late.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stretched {
    /// In microseconds.
    pub by: u32,
    /// See `Frame::late_step`.
    pub step: usize,
}

/// A frame of the game which was shown.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Frame {
    /// When it was shown, in microseconds of the monotonic clock.
    pub shown: u64,
    /// The refresh of the output which showed it, in microseconds, and whether it has VRR.
    pub refresh_us: u32,
    vrr: bool,
    /// Since the frame of the game shown before it, in microseconds. 0 after a break.
    pub gap: u32,
    /// How many refreshes the frame before stayed longer than usual.
    pub lost: u16,
    /// For how many refreshes the frame before stayed.
    pub stay: u16,
    /// Why this frame came late, if the frame before stayed too long.
    pub cause: Option<Cause>,
    /// Whether the game got the focus just before.
    pub after_break: bool,
    pub direct_scanout: bool,
    /// Whether it was shown at once, in the middle of a refresh, if niri tells.
    pub torn: Option<bool>,
    /// Whether osu!'s steps are known.
    pub full: bool,
    /// Whether osu! made a frame around this one for a refresh which did not show it.
    missed: bool,
    /// That frame, if osu! tells about it.
    pub late: Option<Late>,
    /// What its update thread and its draw thread did.
    usage: [Option<Usage>; 2],
    /// Why its slowest step was slow, or the one of the frame which missed its refresh.
    pub held: Option<Held>,
    /// Whether the game was in a map and had the focus. Always true if it does not tell.
    pub in_map: bool,
    /// How much later than possible VRR showed it, if at least `STRETCHED`.
    pub stretched: Option<Stretched>,
    /// Whether it was shown about a refresh later than the frames around it.
    pub is_old: bool,
    /// The part of `WAITS_FOR_SCREEN` after the refresh could have started, in microseconds.
    over: u32,
    /// How long before `shown` niri was done, in microseconds. The GPU can finish after that.
    left: u32,
    /// How long before `shown` each step started, in microseconds.
    starts: [u32; STEPS],
    pub apart: Option<Apart>,
}

/// How far a second measurement of the same time is away, in microseconds. lazer and niri both tell when
/// the GPU was done and when the frame was shown, but have the last one from the same source.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Apart {
    pub total: u32,
    pub osu: u32,
    pub niri: u32,
}

impl Apart {
    fn new(waiting: &Waiting, osu: &OsuFrame, starts: &[u32; STEPS]) -> Option<Self> {
        let ready = waiting.niri.ready_us.filter(|_| waiting.by_niri)? * 1000;
        let (update, gpu, shown) = (osu.update?, osu.gpu?, osu.shown?);
        let apart = |from: u64, to: u64, us: u32| {
            let took = to as i64 - from as i64;
            ((took - i64::from(us) * 1000).unsigned_abs() + 500) / 1000
        };
        let lazer = starts[UPDATES] - starts[TO_NIRI];
        Some(Self {
            total: apart(update, shown, starts[UPDATES]) as u32,
            osu: apart(update, ready, lazer) as u32,
            niri: apart(gpu, shown, starts[NIRI]) as u32,
        })
    }
}

impl Frame {
    /// Whether it tore because it was late, and not because each frame tears: the one before it was
    /// on the screen for about a refresh or longer.
    pub fn tore_late(&self) -> bool {
        self.torn == Some(true) && self.gap >= self.refresh_us / 10 * 9
    }

    fn new(waiting: &Waiting, osu: Option<&OsuFrame>) -> Self {
        let Waiting { niri, ready, .. } = waiting;
        let us = |ns: Option<u64>| ns.map(|ns| ns / 1000);
        let known = osu.and_then(|osu| {
            let (update, swap) = (us(osu.update)?, us(osu.swap)?);
            let update_end = us(osu.update_end).unwrap_or(update);
            // The draw thread can start before the update frame which it draws is done.
            let draw = us(osu.draw).unwrap_or(swap).max(update_end);
            Some([
                update,
                update_end,
                draw,
                swap,
                us(osu.gpu).unwrap_or(*ready),
            ])
        });
        let first = known.unwrap_or([*ready; TO_NIRI]);

        let mut starts = [0; STEPS];
        let mut last = 0;
        let times = first
            .into_iter()
            .chain([*ready, niri.started_us, niri.queued_us]);
        for (start, time) in starts[UPDATES..].iter_mut().zip(times) {
            // niri plans the start of a redraw before it knows how late a frame comes.
            last = time.max(last).min(niri.shown_us);
            *start = (niri.shown_us - last) as u32;
        }
        starts[BLANKING] = waiting.blank_us.min(starts[WAITS_FOR_SCREEN]);
        // Only the frame before tells how long an input waits, see `set_wait`.
        starts[WAITS_FOR_UPDATE] = starts[UPDATES];
        let apart = known.and(osu);
        let apart = apart.and_then(|osu| Apart::new(waiting, osu, &starts));
        Self {
            shown: niri.shown_us,
            refresh_us: waiting.refresh_us,
            vrr: waiting.vrr,
            gap: 0,
            lost: 0,
            stay: 1,
            cause: None,
            after_break: false,
            direct_scanout: niri.direct_scanout,
            torn: niri.torn,
            full: known.is_some(),
            missed: false,
            late: None,
            usage: osu.map_or([None; 2], |osu| {
                [
                    Usage::new(osu.update_cpu, osu.update_wait, osu.update_gc),
                    Usage::new(osu.draw_cpu, osu.draw_wait, osu.draw_gc),
                ]
            }),
            held: None,
            in_map: true,
            stretched: None,
            is_old: false,
            over: 0,
            left: niri.shown_us.saturating_sub(niri.queued_us) as u32,
            starts,
            apart,
        }
    }

    /// With tearing, two frames can be shown at the same time.
    pub fn is(&self, other: &Self) -> bool {
        self.shown == other.shown && self.starts == other.starts
    }

    /// How long each step took, in milliseconds.
    pub fn steps(&self) -> [f32; STEPS] {
        std::array::from_fn(|i| {
            let end = self.starts.get(i + 1).copied().unwrap_or(0);
            (self.starts[i] - end) as f32 / 1000.
        })
    }

    /// How long before the planned refresh niri was done, in milliseconds.
    pub fn margin(&self) -> f32 {
        (self.starts[WAITS_FOR_SCREEN] - self.starts[BLANKING] - self.over) as f32 / 1000.
    }

    /// With VRR, a refresh can be longer than `unit`, but not shorter.
    fn set_stretched(&mut self, unit: u32, normal: &[f32; STEPS]) {
        if !self.vrr || self.gap <= unit || self.torn == Some(true) {
            return;
        }
        let by = self.gap - unit;
        self.over = by.min(self.starts[WAITS_FOR_SCREEN] - self.starts[BLANKING]);
        if by < STRETCHED || self.lost > 0 || self.after_break {
            return;
        }
        let step = self.late_step(by, normal);
        self.stretched = Some(Stretched { by, step });
    }

    /// A new picture came for each refresh, but this one waited for one refresh more than the others,
    /// so the latency jumped. `usual` is the time from ready to shown, in milliseconds.
    fn set_old(&mut self, usual: f32) {
        let waits = !self.vrr && self.torn != Some(true) && !self.after_break;
        self.is_old = waits && self.latency(false) > usual + self.refresh() * 0.75;
    }

    /// The step which made the frame so late, in microseconds. The first one if it came late to niri, but
    /// no step was slow.
    pub fn late_step(&self, by: u32, normal: &[f32; STEPS]) -> usize {
        let steps = self.steps();
        let slowest = |range: std::ops::Range<usize>| {
            let extra = |step: usize| steps[step] - normal[step];
            let step = range.max_by(|a, b| extra(*a).total_cmp(&extra(*b)));
            step.filter(|step| extra(*step) > by as f32 / 2000.)
        };
        // What niri had in time cannot be late because of the steps before.
        let before = || slowest(UPDATES..NIRI).filter(|_| self.full);
        let step = slowest(NIRI..STEPS).or_else(before);
        step.unwrap_or(WAITS_FOR_UPDATE)
    }

    /// When its update started, in microseconds of the monotonic clock.
    fn updated(&self) -> u64 {
        self.shown.saturating_sub(self.starts[UPDATES].into())
    }

    /// An input can come at any time since the update of the frame shown before, so it waits for half
    /// of that on average. After a break, it is the same as before the break.
    fn set_wait(&mut self, before: Option<&Self>) {
        let wait = match before {
            // Its update is not known, but the updates are about as far apart as the frames.
            Some(before) if !before.full && self.gap > 0 => self.gap / 2,
            Some(before) if before.full && (self.gap > 0 || self.shown == before.shown) => {
                (self.updated().saturating_sub(before.updated()) / 2) as u32
            }
            Some(before) if before.full => before.starts[WAITS_FOR_UPDATE] - before.starts[UPDATES],
            _ => self.refresh_us / 2,
        };
        if self.full {
            self.starts[WAITS_FOR_UPDATE] = self.starts[UPDATES] + wait;
        }
    }

    /// From an input (or, if not `full`, from when the frame was ready) to the screen, in
    /// microseconds.
    pub fn latency_us(&self, full: bool) -> u32 {
        self.starts[if full { 0 } else { NIRI }]
    }

    pub fn latency(&self, full: bool) -> f32 {
        self.latency_us(full) as f32 / 1000.
    }

    /// In milliseconds.
    pub fn refresh(&self) -> f32 {
        self.refresh_us as f32 / 1000.
    }
}

/// A frame of the game from niri, which waits for its osu! frame.
#[derive(Debug, Clone, Copy)]
struct Waiting {
    niri: NiriFrame,
    /// Whether niri told about it, and not osu!'s log.
    by_niri: bool,
    ready: u64,
    refresh_us: u32,
    vrr: bool,
    /// 0 if unknown.
    blank_us: u32,
}

/// How often each latency came, in bins of `BIN_US`.
#[derive(Debug, Clone, Default)]
pub struct Histogram {
    bins: BTreeMap<u32, u32>,
    max: u32,
}

/// Whether it took longer than a limit, both in milliseconds. What is in the same bin is not above it.
pub fn is_above(ms: f32, limit: f32) -> bool {
    let bin = |ms: f32| (ms * 1000. / BIN_US as f32) as u32;
    bin(ms) > bin(limit)
}

impl Histogram {
    fn add(&mut self, us: u32) {
        *self.bins.entry(us / BIN_US).or_default() += 1;
        self.max = self.max.max(us);
    }

    pub fn merge(&mut self, other: &Self) {
        for (bin, count) in &other.bins {
            *self.bins.entry(*bin).or_default() += count;
        }
        self.max = self.max.max(other.max);
    }

    /// In milliseconds.
    pub fn max(&self) -> f32 {
        self.max as f32 / 1000.
    }

    pub fn count(&self) -> u32 {
        self.bins.values().sum()
    }

    /// How much could go off all frames, in milliseconds, with at most `outliers` of them below the
    /// lowest one now.
    fn spare(&self, outliers: u32) -> f32 {
        let Some(lowest) = self.bins.keys().next() else {
            return 0.;
        };
        let mut seen = 0;
        let end = self.bins.iter().find_map(|(bin, count)| {
            seen += count;
            (seen > outliers).then_some(*bin)
        });
        (end.unwrap_or(*lowest) - lowest) as f32 * BIN_US as f32 / 1000.
    }

    /// The usual limit for outliers: far above the middle half, compared with how wide that is. One freeze
    /// does not move it, unlike a standard deviation, and in an even session nothing is above it, unlike
    /// the slowest 1 %.
    pub fn fence(&self) -> f32 {
        let [low, high] = [0.25, 0.75].map(|share| self.quantile(share).unwrap_or(0.));
        high + 3. * (high - low)
    }

    /// How many took longer than this limit in milliseconds.
    pub fn above(&self, limit: f32) -> u32 {
        let above = self.bins.iter();
        let above =
            above.filter(|(bin, _)| is_above(**bin as f32 * BIN_US as f32 / 1000. + 0.001, limit));
        above.map(|(_, count)| count).sum()
    }

    /// The latency which this share of the frames does not exceed, in milliseconds.
    pub fn quantile(&self, share: f32) -> Option<f32> {
        let target = (self.count() as f32 * share).ceil().max(1.) as u32;
        let mut seen = 0;
        self.bins.iter().find_map(|(bin, count)| {
            seen += count;
            (seen >= target).then(|| ((*bin as f32 + 0.5) * BIN_US as f32 / 1000.).min(self.max()))
        })
    }
}

impl FromIterator<u32> for Histogram {
    fn from_iter<T: IntoIterator<Item = u32>>(all: T) -> Self {
        let mut histogram = Self::default();
        all.into_iter().for_each(|us| histogram.add(us));
        histogram
    }
}

/// A key or button press on its way to the sound card, in microseconds.
#[derive(Debug, Clone, Copy)]
pub struct KeyPress {
    /// When osu! got it.
    pub arrived: u64,
    /// How long it took from the kernel until niri sent it, and then until osu! got it.
    pub through_niri: Option<(u32, u32)>,
    pub to_update: u32,
    /// From the start of the update until osu! judged the hit and played its sound, and then until the
    /// audio thread started it. None if no sound was played.
    pub sound: Option<(u32, u32)>,
}

impl KeyPress {
    /// Until the audio thread started its sound, in microseconds.
    pub fn took(&self) -> u32 {
        let (judge, start) = self.sound.unwrap_or_default();
        self.through_niri.map_or(0, |(niri, osu)| niri + osu) + self.to_update + judge + start
    }
}

/// How long the steps of the presses took.
#[derive(Debug, Default)]
pub struct PressTimes {
    /// From the kernel until osu! got it, and the two parts of that.
    pub through_niri: Histogram,
    pub in_niri: Histogram,
    pub to_osu: Histogram,
    pub to_update: Histogram,
    pub judges: Histogram,
    pub starts_sound: Histogram,
    /// The steps from `to_update` on together.
    pub to_sound: Histogram,
}

impl PressTimes {
    fn add_sound(&mut self, press: &KeyPress) {
        if let Some((judge, start)) = press.sound {
            self.judges.add(judge);
            self.starts_sound.add(start);
            self.to_sound.add(press.to_update + judge + start);
        }
    }
}

/// How often each step took how long, and the steps of osu!, of niri and of both together.
#[derive(Debug, Default)]
pub struct Spread {
    pub steps: [Histogram; STEPS],
    /// Without the wait for the update, which is not its work.
    pub osu: Histogram,
    pub niri: Histogram,
    /// The same without the blanking, which is not its fault.
    pub compositor: Histogram,
    pub total: Histogram,
    /// From the frame before.
    pub gaps: Histogram,
    /// How long before the VBlank niri was done.
    left: Histogram,
    /// How far a second measurement of `total`, `osu` and `niri` is away.
    /// The furthest of `Apart`: the total, lazer and niri.
    pub apart: [Option<u32>; 3],
}

impl Spread {
    pub fn of(frames: &[Frame]) -> Self {
        let mut spread = Self::default();
        frames.iter().for_each(|frame| spread.add(frame));
        spread
    }

    fn add(&mut self, frame: &Frame) {
        let ends = frame.starts.iter().skip(1).chain([&0]);
        for (i, (start, end)) in frame.starts.iter().zip(ends).enumerate() {
            if frame.full || i >= NIRI {
                let over = if i == WAITS_FOR_SCREEN { frame.over } else { 0 };
                self.steps[i].add(start - end - over);
            }
        }
        self.left.add(frame.left);
        if frame.gap > 0 {
            self.gaps.add(frame.gap);
        }
        self.niri.add(frame.starts[NIRI]);
        self.compositor
            .add(frame.starts[NIRI] - frame.starts[BLANKING]);
        if frame.full {
            self.osu.add(frame.starts[UPDATES] - frame.starts[TO_NIRI]);
            self.total.add(frame.starts[0]);
        }
        if let Some(apart) = frame.apart {
            let apart = [apart.total, apart.osu, apart.niri];
            for (furthest, us) in self.apart.iter_mut().zip(apart) {
                *furthest = (*furthest).max(Some(us));
            }
        }
    }
}

impl Spread {
    /// Each step has its own median, so they do not add up to the one of the latency exactly.
    fn medians(&self, full: bool) -> Option<[f32; STEPS]> {
        self.latency(full)?;
        let steps = self.steps.each_ref();
        Some(steps.map(|step| step.quantile(0.5).unwrap_or(0.)))
    }

    /// The median latency, in milliseconds.
    pub fn latency(&self, full: bool) -> Option<f32> {
        if full { &self.total } else { &self.niri }.quantile(0.5)
    }
}

/// The average steps of the frames which are neither fast nor slow, to find the cause of a stutter.
#[derive(Debug, Clone, Copy, Default)]
pub struct Typical {
    sums: [f64; STEPS],
    count: u32,
}

impl Typical {
    fn of(frames: &[Frame], full: bool) -> Self {
        let mut frames: Vec<&Frame> = frames.iter().filter(|f| f.full || !full).collect();
        frames.sort_by_key(|frame| frame.latency_us(full));
        let quarter = frames.len() / 4;
        let mut typical = Self::default();
        for frame in &frames[quarter..frames.len() - quarter] {
            for (sum, step) in typical.sums.iter_mut().zip(frame.steps()) {
                *sum += f64::from(step);
            }
            typical.count += 1;
        }
        typical
    }

    fn merge(&mut self, other: &Self) {
        for (sum, other) in self.sums.iter_mut().zip(other.sums) {
            *sum += other;
        }
        self.count += other.count;
    }

    pub fn steps(&self) -> Option<[f32; STEPS]> {
        (self.count > 0).then(|| self.sums.map(|sum| (sum / f64::from(self.count)) as f32))
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct CauseSummary {
    pub count: u32,
    pub lost: u32,
    /// The frame which came after the longest stutter.
    pub longest: Option<Frame>,
    /// The frame whose slowest step of this cause took the longest.
    pub slowest: Option<(f32, Frame)>,
    /// The sum of these steps, to get their average.
    pub sum: f32,
    /// How many of the frames which missed their refresh were late for each reason.
    pub late: [u32; LateReason::ALL.len()],
    /// The most that one of them was later than planned, in microseconds.
    pub latest: u32,
}

/// The stutter in some frames.
#[derive(Debug, Clone, Default)]
pub struct Summary {
    pub frames: u32,
    /// By time, as many frames with tearing can share one.
    pub refreshes: f64,
    /// How long these refreshes took, in microseconds.
    time: u64,
    /// The frames which the compositor drew itself, instead of direct scanout.
    pub composited: u32,
    /// The frames which were shown at once, with tearing. None if niri does not tell.
    pub torn: Option<u32>,
    tore_late: u32,
    /// The frames shown about a refresh later than the others.
    pub old: u32,
    pub count: u32,
    pub lost: u32,
    pub causes: [CauseSummary; Cause::ALL.len()],
    /// Refreshes lost right after a break, which are not in the numbers above.
    pub lost_after_break: u32,
    /// How many refreshes VRR made longer because of each step, and the longest, in microseconds.
    pub stretched: [u32; STEPS],
    pub most_stretched: u32,
}

impl Summary {
    /// The average refresh of its frames, in milliseconds.
    pub fn refresh(&self) -> Option<f32> {
        (self.refreshes > 0.).then(|| self.time as f32 / self.refreshes as f32 / 1000.)
    }

    /// How many late frames tore instead of waiting for the next refresh, as Adaptive VSync does.
    /// With tearing all the time, this says nothing.
    pub fn tore_late(&self) -> u32 {
        if self.is_tearing() { 0 } else { self.tore_late }
    }

    /// Whether most of the frames did not wait for a refresh.
    pub fn is_tearing(&self) -> bool {
        self.torn.is_some_and(|torn| torn * 2 > self.frames)
    }

    pub fn add(&mut self, frame: &Frame) {
        self.frames += 1;
        let refresh = frame.refresh_us.max(1);
        let shares_refresh = frame.gap > 0 && frame.gap < refresh / 2;
        let time = if frame.torn == Some(true) || shares_refresh {
            u64::from(frame.gap)
        } else {
            u64::from(frame.stay) * u64::from(refresh)
        };
        self.refreshes += time as f64 / f64::from(refresh);
        self.time += time;
        self.composited += u32::from(!frame.direct_scanout);
        if let Some(torn) = frame.torn {
            *self.torn.get_or_insert(0) += u32::from(torn);
        }
        self.tore_late += u32::from(frame.tore_late());
        self.old += u32::from(frame.is_old);
        if let Some(stretched) = frame.stretched {
            self.stretched[stretched.step] += 1;
            self.most_stretched = self.most_stretched.max(stretched.by);
        }
        let Some(cause) = frame.cause else { return };
        if frame.after_break {
            self.lost_after_break += u32::from(frame.lost);
            return;
        }
        self.count += 1;
        self.lost += u32::from(frame.lost);

        let steps = frame.steps();
        let slow = match cause {
            Cause::Gpu => steps[GPU],
            Cause::Cpu => steps[UPDATES].max(steps[DRAWS]),
            Cause::Niri => steps[RENDERS],
            Cause::Handover => steps[TO_NIRI],
            Cause::Waited | Cause::Collected | Cause::Blocked => {
                frame.held.map_or(0., |held| held.ms)
            }
            _ => frame.gap as f32 / 1000.,
        };
        let summary = &mut self.causes[cause as usize];
        summary.count += 1;
        summary.lost += u32::from(frame.lost);
        summary.sum += slow;
        if let Some(late) = frame.late {
            summary.late[late.reason as usize] += 1;
            summary.latest = summary.latest.max(late.by);
        }
        if summary
            .longest
            .is_none_or(|longest| longest.gap < frame.gap)
        {
            summary.longest = Some(*frame);
        }
        if summary.slowest.is_none_or(|(slowest, _)| slowest < slow) {
            summary.slowest = Some((slow, *frame));
        }
    }

    /// The causes, the one with the most lost refreshes first.
    pub fn sorted(&self) -> Vec<(Cause, CauseSummary)> {
        let mut causes: Vec<_> = Cause::ALL
            .into_iter()
            .map(|cause| (cause, self.causes[cause as usize]))
            .filter(|(_, summary)| summary.count > 0)
            .collect();
        causes.sort_by_key(|(_, summary)| std::cmp::Reverse(summary.lost));
        causes
    }
}

/// One second of play. The panel makes its candles of these.
#[derive(Debug, Clone)]
pub struct Second {
    /// The second of the monotonic clock.
    pub time: u64,
    pub latency: Histogram,
    /// From when the frame was ready, for apps without a log.
    pub ready_latency: Histogram,
    /// The slowest frame, and the first frames after a stutter.
    pub slowest: Option<Frame>,
    pub notable: Vec<Frame>,
    /// For how many refreshes its frames stay when nothing is late.
    pub usual: u16,
    /// The refresh of its last frame, in microseconds.
    pub refresh_us: u32,
    /// The frames without direct scanout.
    pub composited: u32,
    /// The frames which were shown at once, with tearing.
    pub torn: u32,
    pub tore_late: u32,
    pub old: u32,
    pub stutters: u32,
    /// The longest stay of a frame which stayed too long, in refreshes.
    pub longest_stay: u16,
    /// Whether all of its stutter came right after a break.
    pub only_after_break: bool,
    /// Lost refreshes by cause.
    pub lost: [u32; Cause::ALL.len()],
    pub clocks: Option<Clocks>,
}

/// Wall clock of the monotonic clock.
#[derive(Debug, Clone, Copy, Default)]
pub struct WallClock {
    monotonic_us: u64,
    unix_us: u64,
}

impl WallClock {
    pub fn unix_us(&self, monotonic_us: u64) -> u64 {
        (self.unix_us + monotonic_us).saturating_sub(self.monotonic_us)
    }
}

/// Before the number of times the sound cut out: when it does all the time, some are missed.
pub fn at_least(cuts: u32) -> &'static str {
    if cuts < 10 { "" } else { "at least " }
}

/// The sound buffer in all samples.
#[derive(Debug, Clone, Default)]
pub struct SoundSummary {
    /// The newest sample.
    pub buffer: SoundBuffer,
    /// The least that was left, in milliseconds.
    pub left: f32,
    /// How often it ran out, at least.
    pub ran_out: u32,
    /// How many samples there are, about one per second, and in how many of them it ran out. Many cuts in
    /// a second are heard as one crackle.
    pub seconds: u32,
    pub crackles: u32,
    /// All samples, and when each one ended in microseconds.
    samples: Vec<(u64, SoundBuffer)>,
}

/// How full the sound buffer was, in milliseconds.
#[derive(Debug, Clone, PartialEq)]
pub struct SoundLevels {
    /// How many samples there are, about one per second.
    pub seconds: u32,
    /// None in recordings from before it was measured.
    pub average: Option<f32>,
    /// The lowest of each second: the typical one, and the lowest of all.
    pub usual_low: f32,
    pub lowest: f32,
    /// On its way to a USB card, on average.
    pub over_usb: Option<f32>,
    pub cut_outs: u32,
    /// Until the card plays a sound, measured: the median of the seconds.
    /// The shortest and the longest `to_card` of BASS.
    pub to_card: Option<(f32, f32)>,
    /// The worst write, with the average of all.
    pub bass: Option<BassWrites>,
}

impl SoundLevels {
    fn of<'a>(samples: impl Iterator<Item = &'a SoundBuffer>) -> Option<Self> {
        let samples: Vec<_> = samples.collect();
        let mut lows: Vec<f32> = samples
            .iter()
            .map(|sound| sound.ms(sound.left).max(0.))
            .collect();
        lows.sort_by(f32::total_cmp);
        let bass = samples.iter().filter_map(|sound| sound.bass.as_ref());
        let to_card = bass.filter_map(|bass| bass.to_card);
        let to_card = to_card.map(|ms| (ms, ms));
        let to_card = to_card.reduce(|(low, high), (ms, _)| (low.min(ms), high.max(ms)));
        let average = |part: fn(&SoundBuffer) -> Option<f32>| {
            let ms = |sound: &&SoundBuffer| Some(part(sound)? * 1000. / sound.rate.max(1) as f32);
            let all: Vec<f32> = samples.iter().filter_map(ms).collect();
            (!all.is_empty()).then(|| all.iter().sum::<f32>() / all.len() as f32)
        };
        Some(Self {
            seconds: samples.len() as u32,
            average: average(|sound| sound.average),
            over_usb: average(|sound| sound.over_usb),
            to_card,
            lowest: *lows.first()?,
            // Of an even number, the lower one, so that it was really measured.
            usual_low: lows[(lows.len() - 1) / 2],
            cut_outs: samples.iter().map(|sound| sound.cut_outs()).sum(),
            bass: {
                let writes = || samples.iter().filter_map(|sound| sound.bass.as_ref());
                let took = |write: &&BassWrites| write.late + write.mixed;
                let worst = writes().max_by(|a, b| took(a).total_cmp(&took(b)));
                worst.map(|worst| BassWrites {
                    usual: writes().map(|write| write.usual).sum::<f32>() / writes().count() as f32,
                    ..worst.clone()
                })
            },
        })
    }
}

impl SoundSummary {
    pub fn samples(&self) -> impl Iterator<Item = (u64, &SoundBuffer)> {
        self.samples.iter().map(|(time, sound)| (*time, sound))
    }

    /// Of the samples with the newest settings, as others can not be compared.
    pub fn levels(&self) -> Option<SoundLevels> {
        let samples = self.samples().map(|(_, sound)| sound);
        SoundLevels::of(samples.filter(|sound| sound.is_like(&self.buffer)))
    }

    /// The first sample from this time on, in microseconds, if it tells about the time before it.
    pub fn next_sample(&self, time: u64) -> Option<&SoundBuffer> {
        let next = self.samples.partition_point(|(at, _)| *at < time);
        let (at, sound) = self.samples.get(next)?;
        (*at < time + Self::LONGEST).then_some(sound)
    }

    /// How long a sample can be. It tells about the second before it.
    const LONGEST: u64 = 1_100_000;

    /// The same for a time in microseconds. If no sample is in this time, the next one counts.
    pub fn levels_in(&self, range: Range<u64>) -> Option<SoundLevels> {
        let from = self
            .samples
            .partition_point(|(time, _)| *time < range.start);
        let to = self.samples.partition_point(|(time, _)| *time < range.end);
        let next = self.samples.get(from);
        let to = match next {
            Some((time, _)) if to <= from && *time < range.end + Self::LONGEST => from + 1,
            _ => to.max(from),
        };
        let samples = self.samples[from..to].iter().map(|(_, sound)| sound);
        SoundLevels::of(samples.filter(|sound| sound.is_like(&self.buffer)))
    }

    pub fn crackles_text(&self) -> String {
        crackles_in(self.crackles, self.seconds)
    }
}

/// Fewer than one crackle in so many seconds are not worth more delay for each hit sound. The launcher
/// has the same (RARE in crackles.py).
const RARE_CRACKLES: u32 = 600;

/// The seconds with sound in maps, and in how many of them it cut out.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MapSound {
    pub crackles: u32,
    pub seconds: u32,
}

impl MapSound {
    pub fn is_rare(self) -> bool {
        self.crackles * RARE_CRACKLES < self.seconds || self.crackles == 0
    }

    pub fn text(self) -> String {
        match (self.crackles, self.seconds) {
            (0, seconds) => format!("no crackles in {} of maps", length_of(seconds)),
            (crackles, seconds) => crackles_in(crackles, seconds) + " of maps",
        }
    }
}

fn length_of(seconds: u32) -> String {
    match seconds {
        ..90 => format!("{seconds} s"),
        90..5400 => format!("{} min", (seconds + 30) / 60),
        _ => format!("{} h", (seconds + 1800) / 3600),
    }
}

fn crackles_in(crackles: u32, seconds: u32) -> String {
    let length = length_of(seconds);
    if crackles * 2 > seconds {
        format!("crackled all the time, in {length}")
    } else {
        format!("{} in {length}", plural(crackles, "crackle"))
    }
}

/// How the sound of a play was, for the launcher.
#[derive(Debug, serde::Serialize)]
pub struct SoundReport {
    pub device: u32,
    pub rate: u32,
    pub period: u32,
    pub buffer: u32,
    pub seconds: u32,
    pub crackles: u32,
    /// None if the game did not tell what is a map.
    pub in_maps: Option<u32>,
    /// How long that was.
    pub map_seconds: Option<u32>,
    /// The period and the number of periods to try.
    pub next: Option<(u32, u32)>,
    /// The warnings of the doctor which can be the reason, with the first line of their text.
    pub fix_first: Vec<(String, String)>,
}

/// The output which showed the newest frame of the game.
#[derive(Debug, Clone, Default)]
pub struct Output {
    pub name: String,
    pub refresh_us: u32,
    /// Whether the refresh is only a guess from the times of the frames.
    pub guessed: bool,
    pub vrr: bool,
    pub adaptive: bool,
    pub budget_us: Option<u64>,
    pub headroom_us: u64,
    pub blank_us: Option<u64>,
}

impl Output {
    fn new(name: &str, niri: &NiriOutput) -> Self {
        Self {
            name: name.to_owned(),
            refresh_us: niri.refresh_interval_us.unwrap_or(16_667) as u32,
            guessed: false,
            vrr: niri.vrr && !niri.vrr_fixed,
            adaptive: niri.adaptive,
            budget_us: niri.budget_us,
            headroom_us: niri.headroom_us,
            blank_us: niri.blank_us,
        }
    }

    pub fn refresh(&self) -> f32 {
        self.refresh_us as f32 / 1000.
    }
}

/// How many samples of the GPU's sleep to look at, and how many of them have to find it asleep. With
/// 60 frames per second or less, more than a third of them do. A few can also come from a pause.
const SLEEP_SAMPLES: usize = 30;
/// How many samples of the sound in the background count, about one per second.
const BACKGROUND_SAMPLES: usize = 60;
const MIN_ASLEEP: usize = 4;

/// How much more time to suggest for niri after misses, in milliseconds.
const MORE_TIME: f32 = 0.5;
/// Less than this is not worth a suggestion.
const LESS_TIME: f32 = 0.2;

/// Their warnings have nothing to do with frames.
const SOUND_CHECKS: [&str; 2] = ["Audio", "USB audio"];

/// The doctor's tips to run the live view, which measures them.
const MEASURED: [&str; 2] = ["Compositor", "Hit sounds"];

/// What can keep a thread of the game from running in time.
const LATE_SOUND_CHECKS: [&str; 8] = [
    "Wi-Fi",
    "Preemption",
    "CPU clocks",
    "Power",
    "Temperatures",
    "Gamemode",
    "Game threads",
    "CPU cores",
];

const HIT_SOUNDS: [&str; 4] = ["hitnormal", "hitclap", "hitwhistle", "hitfinish"];
/// In milliseconds. The ones of osu! are silent for up to 1.7 ms, and its hitnormals loud after 1.6 ms.
const SILENT_SOUND: f32 = 3.;
const SLOW_SOUND: f32 = 4.;

#[derive(Debug, Default)]
pub struct Session {
    /// The app to follow instead of osu!.
    only_app: Option<String>,
    /// Apps which had the focus and are not the game.
    pub other_apps: BTreeSet<String>,

    pub app: Option<String>,
    window: Option<u64>,
    /// Whether the game has the focus now.
    pub focused: bool,
    pub output: Output,
    pub wall: WallClock,

    /// Frames of niri which wait for their osu! frame.
    waiting: VecDeque<Waiting>,
    /// By when they were shown, and when they were drawn.
    osu_frames: BTreeMap<(u64, u64), OsuFrame>,
    /// When the newest frame was shown which had one.
    last_logged: u64,
    /// The lines of osu! with frames which missed their refresh: when they start and end.
    misses: VecDeque<(u64, u64)>,
    /// The frames which missed their refresh, if osu! tells which.
    late_frames: VecDeque<LateFrame>,
    /// Whether the game was in a map, since a time.
    in_map: VecDeque<(u64, bool)>,
    /// Only the changes of it, of which none is dropped.
    map_changes: Vec<(u64, bool)>,
    osu_until: u64,
    niri_until: u64,
    /// When another window had the focus, or frames are missing in the data.
    interruptions: VecDeque<u64>,
    commits: Option<(u64, u64)>,
    commit_rate: f32,
    /// How many frames per second the game gave to niri, in each second with the focus.
    commit_rates: Vec<u32>,
    /// The number of the last frame of each output.
    last_numbers: HashMap<String, u64>,

    last: Option<Frame>,
    break_ended: u64,
    clocks: VecDeque<Clocks>,
    /// The highest temperatures of the CPU and the GPU while the game had the focus, in °C.
    pub hottest: (Option<u32>, Option<u32>),
    pub video_memory: Option<VideoMemory>,
    /// When the game had the focus and the most of it was used.
    pub most_video_memory: Option<(u64, VideoMemory)>,
    /// Whether the GPU slept in the latest samples while the game had the focus.
    gpu_sleep: VecDeque<bool>,
    /// Whether the computer ran from its battery while the game had the focus.
    pub on_battery: bool,
    sound: Option<SoundSummary>,
    /// The newest samples while another window has the focus.
    background_sound: VecDeque<SoundBuffer>,

    pub frames: VecDeque<Frame>,
    /// The seconds with frames in maps. They have only these frames.
    pub seconds: Vec<Second>,
    pub summary: Summary,
    /// The frames in menus, while a map loads or is paused, and without the focus. No other number
    /// counts them.
    pub outside: Summary,
    pub outside_seconds: Vec<Second>,
    pub typical: Typical,
    /// The same and `spread` for the frames without tearing, and for those with it. An average of both
    /// would be true for neither.
    by_mode: [Spread; 2],
    /// How long the update and the draw thread ran in the frames which were not late: the sum in
    /// milliseconds, and the number of frames.
    ran: [(f64, u32); 2],
    full_frames: u32,
    outside_full_frames: u32,
    /// How many of the frames in maps each refresh rate showed, by the refresh in microseconds.
    pub rates: BTreeMap<u32, u32>,
    /// Without the frames right after a break or a start.
    pub spread: Spread,
    /// The frames in which each step took clearly longer, after the first ones of a map.
    peaks: [Peaks; STEPS],
    settled_frames: u64,
    pub slowest_press: Option<f32>,
    /// The first press of each update, by the start of the update in nanoseconds.
    key_presses: BTreeMap<u64, KeyPress>,
    pub press_times: PressTimes,
    /// The presses which niri sent to the game, and those which arrived there: when, in microseconds,
    /// and their update. They wait for each other.
    sent_presses: VecDeque<NiriPress>,
    arrived_presses: VecDeque<(u64, u64)>,
    made: (u64, u64),
    /// The refreshes which niri missed in maps, and its count of them so far for each output.
    niri_missed: u64,
    last_niri_missed: HashMap<String, u64>,
    /// Frames which niri showed, but which are not in its output.
    pub missing: u64,
    /// The hit sounds which osu! played, and in ms how long each is silent and until it is loud.
    pub hit_sounds: BTreeMap<String, (f32, f32)>,
    pub offsets: Offsets,
    /// When the newest frame was shown which was late because a thread waited for a CPU.
    pub newest_wait: u64,
    /// What had long turns on a CPU when the game waited for one, the longest first.
    pub suspects: Vec<Suspect>,
    /// What the doctor found. `results` also has what the panel measured.
    pub checks: Vec<Check>,
    /// Whether niri sends the frames at all.
    pub niri_too_old: bool,
    /// Where the game runs, if no niri tells about its frames. They then come from osu!'s log.
    pub without_niri: Option<Game>,
    /// The session before the game was started again.
    pub ended: Option<Box<Session>>,
}

impl Session {
    pub fn new(only_app: Option<String>) -> Self {
        Self {
            only_app,
            ..Self::default()
        }
    }

    /// Whether osu! writes its log, and whether that has times of frames.
    pub fn log(&self) -> (bool, bool) {
        (self.osu_until > 0, self.osu_until > 1)
    }

    pub fn is_osu(&self) -> bool {
        self.app.as_deref().is_some_and(is_osu)
    }

    pub fn is_stable(&self) -> bool {
        self.app
            .as_deref()
            .is_some_and(|app| app.eq_ignore_ascii_case(STABLE))
    }

    /// The first and the last second with frames.
    pub fn span(&self) -> Option<(u64, u64)> {
        let first = [self.seconds.first(), self.outside_seconds.first()];
        let last = [self.seconds.last(), self.outside_seconds.last()];
        let first = first
            .into_iter()
            .flatten()
            .map(|second| second.time)
            .min()?;
        let last = last.into_iter().flatten().map(|second| second.time).max()?;
        Some((first, last))
    }

    /// Whether the latency starts at the input, instead of when the frame was ready.
    pub fn full(&self) -> bool {
        // Before the first map, the frames of the menus tell it.
        match self.summary.frames {
            0 => self.outside_full_frames * 2 > self.outside.frames,
            frames => self.full_frames * 2 > frames,
        }
    }

    /// Whether the CPU became much slower during the maps and stayed so, as laptops do at their power
    /// limit: the clock before, the lowest one after it, and the second when it began.
    ///
    /// Only with the performance governor on mains power. Otherwise a slow clock can be on purpose. With
    /// little to do, a CPU can clock down to 55 % too, or lower for a moment.
    pub fn cpu_slowed_down(&self) -> Option<(u32, u32, u64)> {
        const SECONDS: usize = 10;
        const SLOW_WINDOWS: u32 = 20; // 30 seconds, as they overlap
        let clocks = self.seconds.iter().filter_map(|second| {
            let clocks = second.clocks.as_ref()?;
            let is_fast = clocks.governor.as_deref() == Some("performance");
            let counts = is_fast && clocks.on_battery != Some(true);
            Some((second.time, clocks.cpu_mhz.filter(|_| counts)?))
        });
        let clocks: Vec<(u64, u32)> = clocks.collect();
        let (mut before, mut slow, mut count) = (0, None, 0);
        for window in clocks.windows(SECONDS) {
            let mut mhz: Vec<u32> = window.iter().map(|(_, mhz)| *mhz).collect();
            mhz.sort_unstable();
            let median = mhz[SECONDS / 2];
            before = before.max(median);
            if median * 2 < before {
                count += 1;
                let (lowest, since) = slow.unwrap_or((median, window[0].0));
                slow = Some((median.min(lowest), since));
            }
        }
        slow.filter(|_| count >= SLOW_WINDOWS)
            .map(|(lowest, since)| (before, lowest, since))
    }

    /// Whether tearing was on for a part of the maps, so that the numbers of all frames say little.
    pub fn is_mixed(&self) -> bool {
        let torn = u64::from(self.summary.torn.unwrap_or(0)) * 100;
        let frames = u64::from(self.summary.frames);
        (frames * 2..=frames * 98).contains(&torn)
            && [false, true]
                .iter()
                .all(|torn| self.spread_with(*torn).latency(self.full()).is_some())
    }

    #[cfg(test)]
    pub fn set_gaps(&mut self, us: u32) {
        self.spread.gaps = std::iter::once(us).collect();
    }

    /// Of the frames with tearing, or of those without it.
    pub fn spread_with(&self, tearing: bool) -> &Spread {
        &self.by_mode[usize::from(tearing)]
    }

    /// Of all frames, or only of those with or without tearing, whichever were more, if both were on.
    pub fn main_spread(&self) -> &Spread {
        if self.is_mixed() {
            self.spread_with(self.summary.is_tearing())
        } else {
            &self.spread
        }
    }

    /// To compare this frame with.
    pub fn spread_for(&self, frame: &Frame) -> &Spread {
        if self.is_mixed() {
            self.spread_with(frame.torn == Some(true))
        } else {
            &self.spread
        }
    }

    pub fn medians_of(&self, spread: &Spread) -> Option<[f32; STEPS]> {
        spread.medians(self.full())
    }

    /// For the frames of `main_spread`.
    pub fn median_steps(&self) -> Option<[f32; STEPS]> {
        self.medians_of(self.main_spread())
    }

    pub fn median_latency(&self) -> Option<f32> {
        self.main_spread().latency(self.full())
    }

    /// The step which loses the most time in regular peaks.
    pub fn regular_peaks(&self) -> Option<(usize, Rhythm)> {
        let rhythms = self.peaks.iter().enumerate();
        rhythms
            .filter_map(|(step, peaks)| Some((step, peaks.rhythm()?)))
            .max_by(|(_, a), (_, b)| {
                let lost = |rhythm: &Rhythm| rhythm.share * f64::from(rhythm.extra);
                lost(a).total_cmp(&lost(b))
            })
    }

    /// How many frames osu! made per second, shown or not.
    pub fn made_per_second(&self) -> Option<f32> {
        let (frames, time) = self.made;
        (time > 0).then(|| frames as f32 * 1e6 / time as f32)
    }

    /// How many frames per second the game typically gave to niri. Each game has them, not only the
    /// patched osu!.
    pub fn frame_rate(&self) -> Option<f32> {
        let mut rates = self.commit_rates.clone();
        rates.sort_unstable();
        rates.get(rates.len() / 2).map(|rate| *rate as f32)
    }

    /// Whether nothing tells when the game is in a map, so that menus and loading count too.
    pub fn counts_menus(&self) -> bool {
        self.is_osu() && self.in_map.is_empty()
    }

    /// How long a finished frame typically waits for the screen because niri does not draw late, in
    /// milliseconds. None if it does, or if that costs little.
    pub fn drawn_too_early(&self) -> Option<f32> {
        let output = &self.output;
        if self.without_niri.is_some() {
            return None;
        }
        // With VRR, the screen waits for the frame instead.
        if output.adaptive || output.budget_us.is_some() || output.vrr {
            return None;
        }
        let steps = self.median_steps()?;
        let waits = steps[WAITS_FOR_SCREEN] + steps[BLANKING];
        (waits > output.refresh() / 2.).then_some(waits)
    }

    pub fn check(&self, name: &str) -> Option<&Check> {
        self.checks.iter().find(|check| check.name == name)
    }

    /// The checks of the doctor. What the panel measures is on the panel itself.
    pub fn doctor_checks(&self) -> Vec<Check> {
        let checks = self.checks.iter();
        let checks = checks.filter(|check| !MEASURED.contains(&&check.name[..]));
        checks.cloned().collect()
    }

    /// Whether most of the frames were composited, and osu! runs on another GPU than the monitor, which
    /// is the likely reason then.
    pub fn is_on_other_gpu(&self, summary: &Summary) -> bool {
        let clocks = self.latest_clocks();
        let other = clocks.is_some_and(|clocks| clocks.monitor_gpu.is_some());
        other && summary.composited * 2 > summary.frames
    }

    /// The frames which niri told about, and where they were: those in maps, if there are any.
    fn frames_of_niri(&self) -> Option<(&Summary, &'static str)> {
        if self.without_niri.is_some() {
            return None;
        }
        match (self.summary.frames, self.outside.frames) {
            (0, 0) => None,
            (0, _) => Some((&self.outside, " outside of maps")),
            (_, 0) => Some((&self.summary, "")),
            _ => Some((&self.summary, " in maps")),
        }
    }

    /// How many frames did not tear although others did.
    pub fn tearing_stopped(&self) -> Option<u32> {
        let (summary, _) = self.frames_of_niri()?;
        // Composited frames cannot tear, and have their own line. The others could have.
        let (frames, torn) = (summary.frames, summary.torn? - summary.tore_late());
        let waited = frames.saturating_sub(torn + summary.composited);
        (torn * 50 > frames && waited * 50 > frames).then_some(waited)
    }

    /// Only in maps. A few are normal while the window opens or the focus changes.
    pub fn is_composited(&self) -> bool {
        self.without_niri.is_none() && self.summary.composited * 100 > self.summary.frames
    }

    /// The warnings about what can make frames late. With them, the time which niri needs says little
    /// about the time it needs once they are fixed.
    fn slow_settings(&self) -> Vec<String> {
        let checks = self.checks.iter();
        let mut names: Vec<String> = checks
            .filter(|check| check.status == "warn" && !SOUND_CHECKS.contains(&&check.name[..]))
            .map(|check| check.name.clone())
            .collect();
        if self.is_composited() {
            names.push("composited frames".to_owned());
        }
        if self.on_battery && !names.iter().any(|name| name == "Power") {
            names.push("Power".to_owned());
        }
        if self.gpu_sleeps() {
            names.push("GPU sleep".to_owned());
        }
        names
    }

    /// Whether niri starts early enough before the VBlank, and if that is a problem.
    pub fn niri_timing(&self) -> Option<(String, bool)> {
        let budget = self.output.budget_us?;
        // A torn frame has no VBlank to be in time for.
        if self.summary.is_tearing() {
            return None;
        }
        if self.summary.frames == 0 || !self.last_niri_missed.contains_key(&self.output.name) {
            return None;
        }
        let place = match self.outside.frames {
            0 => "",
            _ => " in maps",
        };
        let of = format!(
            "{} refreshes{place}",
            thousands(self.summary.refreshes.round() as u64)
        );
        let mut text = match self.niri_missed {
            0 => format!("niri missed none of {of}"),
            missed => format!("niri missed {missed} of {of}, although it had a frame"),
        };
        // More time costs latency in each frame, so a few misses are not worth it.
        let minutes = self.summary.time as f32 / 60e6;
        let bad = self.niri_missed >= 3 && self.niri_missed as f32 > minutes;
        let (option, now) = match (self.output.adaptive, self.output.vrr) {
            (true, false) => ("max-render-time-headroom", self.output.headroom_us),
            (true, true) => ("max-render-time-headroom-vrr", self.output.headroom_us),
            (false, _) => ("max-render-time", budget),
        };
        let now = now as f32 / 1000.;
        let more = now + MORE_TIME;
        let first = self.slow_settings();
        if bad && first.is_empty() {
            text += &format!(
                "\nto start {MORE_TIME} ms earlier, at the cost of as much latency, set {option} {more:.1} in the debug section of the niri config"
            );
        } else if bad {
            text += &format!(
                "\nthis can come from other problems, so fix them first: {}",
                first.join(", ")
            );
        }

        // Without a miss, the least time that was ever left is known to be enough. With VRR, a late
        // frame delays the refresh, which is no miss.
        let less = (self.spread.left.spare(minutes as u32) * 10. + 0.01).floor() / 10.;
        let less = less.min(now);
        let known = self.niri_missed == 0 && !self.output.vrr && minutes >= 2.;
        if known && first.is_empty() && less >= LESS_TIME {
            text += &format!(
                ", so {less:.1} ms less time could be enough\nfor that much less latency, try {option} {:.1} in the debug section of the niri config; this line warns if it is too low",
                now - less
            );
        }
        Some((text, bad))
    }

    /// Whether the game showed any, in a map or outside of them.
    pub fn has_frames(&self) -> bool {
        self.summary.frames + self.outside.frames > 0
    }

    /// Whether the game ran, also if nothing tells about its frames.
    pub fn has_played(&self) -> bool {
        self.has_frames() || self.without_niri.is_some() && self.app.is_some()
    }

    /// How the sound card played, in maps and outside of them.
    pub fn sound(&self) -> Option<&SoundSummary> {
        self.sound.as_ref()
    }

    /// How far the buffer drained in the last seconds, while another window has the focus. It does not
    /// count for the session.
    pub fn background_sound(&self) -> Option<(&SoundBuffer, SoundLevels)> {
        let newest = self.background_sound.back()?;
        let samples = self.background_sound.iter();
        let levels = SoundLevels::of(samples.filter(|sound| sound.is_like(newest)))?;
        Some((newest, levels))
    }

    fn add_sound(&mut self, time: u64, sound: &SoundBuffer) {
        let left = sound.ms(sound.left).max(0.);
        let summary = self.sound.get_or_insert_with(|| SoundSummary {
            left,
            ..SoundSummary::default()
        });
        if !summary.samples.is_empty() && !summary.buffer.is_like(sound) {
            summary.left = left;
        }
        summary.left = summary.left.min(left);
        summary.ran_out += sound.cut_outs();
        summary.seconds += 1;
        summary.crackles += u32::from(sound.ran_out());
        summary.buffer = sound.clone();
        summary.samples.push((time, sound.clone()));
    }

    /// The warnings about what can keep the game from writing its sound in time.
    pub fn delays_sound(&self) -> Vec<(String, String)> {
        let warnings = self
            .checks
            .iter()
            .filter(|check| check.status == "warn" && LATE_SOUND_CHECKS.contains(&&check.name[..]));
        let mut causes: Vec<(String, String)> = warnings
            .map(|check| {
                let detail = check.detail.lines().next().unwrap_or_default();
                (check.name.clone(), detail.to_owned())
            })
            .collect();
        if self.on_battery && !causes.iter().any(|(name, _)| name == "Power") {
            causes.push(("Power".to_owned(), "the computer ran on battery".to_owned()));
        }
        causes
    }

    /// How the sound was in maps, with the newest settings. The first two seconds after a start or a pause do
    /// not count, as lazer still loads then. None if the game does not tell what is a map.
    pub fn sound_in_maps(&self) -> Option<MapSound> {
        let summary = self.sound().filter(|_| !self.map_changes.is_empty())?;
        let mut all = MapSound {
            crackles: 0,
            seconds: 0,
        };
        for (time, sound) in summary.samples() {
            let next = self
                .map_changes
                .partition_point(|(since, _)| *since <= time);
            let last = next.checked_sub(1).map(|i| self.map_changes[i]);
            if sound.is_like(&summary.buffer)
                && last.is_some_and(|(since, in_map)| in_map && time - since >= 2 * SECOND)
            {
                all.seconds += 1;
                all.crackles += u32::from(sound.ran_out());
            }
        }
        Some(all)
    }

    /// None if the game did not have the card for itself.
    pub fn sound_report(&self) -> Option<SoundReport> {
        let sound = self.sound().filter(|sound| !sound.buffer.shared)?;
        let in_maps = self.sound_in_maps();
        Some(SoundReport {
            device: sound.buffer.device,
            rate: sound.buffer.rate,
            period: sound.buffer.period,
            buffer: sound.buffer.buffer,
            seconds: sound.seconds,
            crackles: sound.crackles,
            in_maps: in_maps.map(|sound| sound.crackles),
            map_seconds: in_maps.map(|sound| sound.seconds),
            next: sound.buffer.next_step(),
            fix_first: self.delays_sound(),
        })
    }

    /// Whether the files play without a delay, and if that is a problem. Names at most this many.
    pub fn hit_sound_files(&self, most: usize) -> Option<(String, bool)> {
        if self.hit_sounds.is_empty() {
            return None;
        }
        // Whistles and finishes get loud slowly on purpose. They come on top of a hitnormal.
        let late: Vec<String> = self
            .hit_sounds
            .iter()
            .filter(|(name, (silence, start))| {
                *silence >= SILENT_SOUND || name.contains("hitnormal") && *start >= SLOW_SOUND
            })
            .map(|(name, (silence, start))| {
                format!("{name}: {silence:.1} ms of silence, loud after {start:.1} ms")
            })
            .collect();
        let count = plural(self.hit_sounds.len() as u32, "sound file");
        if late.is_empty() {
            let text =
                format!("no noticeable silence before the hit in {count} of your skin or map");
            return Some((text, false));
        }
        let mut text = format!(
            "clicks can sound late: {} of {count} from your skin or map start with silence or too quietly",
            late.len()
        );
        for file in late.iter().take(most) {
            text += &format!("\n{file}");
        }
        if late.len() > most {
            text += &format!("\nand {} more", late.len() - most);
        }
        text += "\nuse another skin, or cut the quiet start in an audio editor; if only one map has it, the files are from the map";
        Some((text, true))
    }

    pub fn latest_clocks(&self) -> Option<&Clocks> {
        self.clocks.back()
    }

    /// Whether the GPU sleeps between the frames now, so that each one has to wake it.
    pub fn gpu_sleeps(&self) -> bool {
        self.gpu_sleep.iter().filter(|asleep| **asleep).count() >= MIN_ASLEEP
    }

    pub fn add(&mut self, input: Input) {
        match input {
            Input::Niri(outputs) => self.add_niri(&outputs),
            // So there will be frames, for which the first seconds have to wait.
            Input::OsuHeader => {
                self.osu_until = self.osu_until.max(1);
                self.hit_sounds.clear();
            }
            Input::Osu(line) => self.add_osu(line),
            Input::Game(game) => self.add_game(game),
            Input::Clocks(clocks) if clocks.background => {
                self.video_memory = clocks.video_memory.or(self.video_memory);
                self.background_sound.extend(clocks.sound);
                if self.background_sound.len() > BACKGROUND_SAMPLES {
                    self.background_sound.pop_front();
                }
            }
            Input::Clocks(clocks) => {
                self.background_sound.clear();
                self.video_memory = clocks.video_memory.or(self.video_memory);
                if let Some(sound) = &clocks.sound {
                    self.add_sound(clocks.monotonic_us, sound);
                }
                if self.focused {
                    if let Some(asleep) = clocks.gpu_asleep {
                        self.gpu_sleep.push_back(asleep);
                        if self.gpu_sleep.len() > SLEEP_SAMPLES {
                            self.gpu_sleep.pop_front();
                        }
                    }
                    self.on_battery |= clocks.on_battery == Some(true);
                    self.hottest.0 = self.hottest.0.max(clocks.cpu_temperature);
                    self.hottest.1 = self.hottest.1.max(clocks.gpu_temperature);
                    let most = self.most_video_memory.map_or(0, |(_, most)| most.used);
                    if let Some(now) = clocks.video_memory.filter(|now| now.used > most) {
                        self.most_video_memory = Some((clocks.monotonic_us, now));
                    }
                }
                self.clocks.push_back(clocks);
                if self.clocks.len() > 16 {
                    self.clocks.pop_front();
                }
            }
            // Only for who reads the recording.
            Input::System(_) => {}
            Input::Doctor(checks) => self.checks = checks,
            Input::Suspects(suspects) => self.suspects = suspects,
        }
        self.finish_seconds(false);
    }

    /// Uses also what still waits for more input.
    pub fn finish(&mut self) {
        self.offsets.finish_second();
        self.finish_seconds(true);
    }

    fn add_game(&mut self, game: Game) {
        // osu! writes a line each second, also without the focus.
        const SILENT: u64 = 5 * SECOND;
        self.wall = WallClock {
            monotonic_us: game.monotonic_us,
            unix_us: game.unix_us,
        };
        if let Some(pid) = game.pid {
            self.pick_window(pid.into(), if game.stable { STABLE } else { "osu!" });
        }
        // The log tells more about the focus. Without it, nothing does.
        let logs = self.log().1 && game.monotonic_us < self.osu_until + SILENT;
        self.focused = game.pid.is_some() && (self.focused || !logs);
        self.without_niri = Some(game);
    }

    /// Takes the frames from osu!'s log. What the compositor did with them is not known, so all their
    /// time after the GPU is one step.
    fn add_frames_of_log(&mut self, line: &OsuLine) {
        let time = line.time / 1000;
        // osu! does not log frames without the focus.
        self.focused = line.made > 0;
        if !self.focused {
            self.interruptions.push_back(time);
        }
        self.commit_rate = match time.saturating_sub(self.osu_until) {
            0 => 0.,
            length => line.made as f32 * 1e6 / length as f32,
        };

        let shown: Vec<u64> = line.frames.iter().filter_map(|frame| frame.shown).collect();
        let mut gaps: Vec<u64> = shown
            .windows(2)
            .map(|pair| pair[1].saturating_sub(pair[0]) / 1000)
            .collect();
        gaps.sort_unstable();
        let before = u64::from(self.output.refresh_us);
        let was_guessed = self.output.guessed;
        self.output.guessed = match line.refresh {
            Some(refresh) => refresh == 0,
            // Also when no frame was shown.
            None => before == 0 || self.output.guessed,
        };
        self.output.vrr = line.refresh == Some(0) || line.refresh.is_none() && self.output.vrr;
        let refresh = match line.refresh {
            Some(refresh @ 1..) => refresh / 1000,
            // Slow frames stay for more than one refresh, so a longer gap is no longer refresh.
            _ if gaps.len() >= 10 => match gaps[gaps.len() / 2] {
                gap if before > 0 => gap.min(before),
                gap => gap,
            },
            _ if before > 0 => before,
            _ => gaps.first().copied().unwrap_or(16_667),
        };
        // The times are not exact, but it is still the same rate.
        let changed = refresh.abs_diff(before) * 50 > before;
        if changed {
            self.output.refresh_us = refresh.max(1) as u32;
        }
        // A better guess is no new mode.
        let new_mode = changed && before > 0 && !was_guessed && !self.output.guessed;

        for frame in &line.frames {
            let (Some(shown), Some(swap)) = (frame.shown, frame.swap) else {
                continue;
            };
            let shown = shown / 1000;
            if shown <= self.niri_until.saturating_sub(5 * SECOND) {
                continue;
            }
            let ready = (frame.gpu.unwrap_or(swap) / 1000).min(shown);
            // No desktop keeps a finished frame that long, unless the window is hidden.
            // With a new mode, the line does not tell which frames came before it.
            if shown - ready > HIDDEN || new_mode {
                self.interruptions.push_back(shown - 1);
            }
            self.waiting.push_back(Waiting {
                niri: NiriFrame {
                    number: 0,
                    window_id: self.window,
                    ready_us: Some(ready),
                    started_us: ready,
                    queued_us: ready,
                    shown_us: shown,
                    direct_scanout: true,
                    torn: None,
                },
                ready,
                refresh_us: self.output.refresh_us,
                vrr: self.output.vrr,
                by_niri: false,
                blank_us: 0,
            });
        }
        self.niri_until = time;
        self.interruptions.make_contiguous().sort_unstable();
        while self.interruptions.len() > 8192 {
            self.interruptions.pop_front();
        }
    }

    fn add_niri(&mut self, outputs: &BTreeMap<String, NiriOutput>) {
        let Some(any) = outputs.values().next() else {
            return;
        };
        if any.monotonic_us == 0 {
            self.niri_too_old = true;
            return;
        }
        self.wall = WallClock {
            monotonic_us: any.monotonic_us,
            unix_us: any.unix_us,
        };
        if let Some(window) = &any.focused_window {
            let app = window.app_id.as_deref().unwrap_or_default();
            self.pick_window(window.id, app);
        }
        let focused = any.focused_window.as_ref().map(|window| window.id);
        self.focused = self.window.is_some() && focused == self.window;
        if !self.focused {
            self.interruptions.push_back(any.monotonic_us);
        }

        if let Some((time, commits)) = self.commits
            && any.monotonic_us > time
        {
            let new = any.content_commits.saturating_sub(commits);
            let length = any.monotonic_us - time;
            self.commit_rate = new as f32 * 1e6 / length as f32;
            let whole = self.focused && !self.was_interrupted(time, any.monotonic_us);
            if whole && length < 2 * SECOND && self.is_in_map(any.monotonic_us) {
                self.commit_rates.push(self.commit_rate.round() as u32);
            }
        }
        self.commits = Some((any.monotonic_us, any.content_commits));
        // Each line has those of the last 1.5 seconds again.
        let last = self.sent_presses.back().map_or(0, |press| press.sent_us);
        let of_game = |press: &&NiriPress| Some(press.window_id) == self.window;
        let new = any.recent_presses.iter().filter(of_game);
        let new = new.filter(|press| press.sent_us > last);
        self.sent_presses.extend(new.copied());
        self.match_presses(any.monotonic_us);

        // After a move, the frames of two outputs can be in one line.
        let mut shown = Vec::new();
        for (name, niri) in outputs {
            let output = Output::new(name, niri);
            let mut has_game = false;
            for frame in &niri.recent_frames {
                let last = self.last_numbers.get(name).copied();
                if self.window.is_none() || frame.window_id != self.window {
                    self.last_numbers.insert(name.clone(), frame.number);
                    if frame.window_id.is_some() {
                        self.interruptions.push_back(frame.shown_us);
                    }
                    continue;
                }
                has_game = true;
                let is_old = frame.shown_us == self.niri_until
                    && last.is_none_or(|last| frame.number <= last);
                if frame.shown_us < self.niri_until || is_old {
                    continue;
                }
                if let Some(last) = last {
                    // It starts again at 1 when the output reconnects.
                    let missing = frame.number.saturating_sub(last + 1);
                    self.missing += missing;
                    if missing > 0 {
                        self.interruptions.push_back(frame.shown_us - 1);
                    }
                }
                self.last_numbers.insert(name.clone(), frame.number);
                shown.push((*frame, output.clone()));
            }
            if let Some(missed) = niri.missed {
                let before = self.last_niri_missed.insert(name.clone(), missed);
                if has_game && self.focused && self.is_in_map(any.monotonic_us) {
                    self.niri_missed += missed.saturating_sub(before.unwrap_or(missed));
                }
            }
        }
        shown.sort_by_key(|(frame, _)| frame.shown_us);
        let before = (self.output.name.clone(), self.output.refresh_us);
        for (frame, output) in shown {
            self.niri_until = frame.shown_us;
            // Their refreshes come at other times, so this gap says nothing.
            let moved = !self.output.name.is_empty() && self.output.name != output.name;
            // The line does not tell which of its frames came before the new mode.
            let new_mode = before.0 == output.name && before.1 != output.refresh_us;
            if moved || new_mode {
                self.interruptions.push_back(frame.shown_us - 1);
            }
            // Without it, the frame shows nothing new of the game.
            if let Some(ready) = frame.ready_us {
                self.waiting.push_back(Waiting {
                    niri: frame,
                    by_niri: true,
                    ready,
                    refresh_us: output.refresh_us,
                    vrr: output.vrr,
                    blank_us: match frame.torn {
                        Some(true) => 0,
                        _ => output.blank_us.unwrap_or(0) as u32,
                    },
                });
            }
            self.output = output;
        }
        self.niri_until = self.niri_until.max(if self.focused {
            0
        } else {
            // Nothing more comes of the game.
            any.monotonic_us
        });
        self.interruptions.make_contiguous().sort_unstable();
        while self.interruptions.len() > 8192 {
            self.interruptions.pop_front();
        }
    }

    /// Follows the window if it is the game.
    fn pick_window(&mut self, id: u64, app: &str) {
        if self.window == Some(id) {
            return;
        }
        let wanted = match &self.only_app {
            Some(only) => app.eq_ignore_ascii_case(only),
            None => is_osu(app),
        };
        if !wanted {
            if !self.other_apps.contains(app) {
                self.other_apps.insert(app.to_owned());
            }
            return;
        }
        if self.has_frames() || !self.waiting.is_empty() {
            self.finish_seconds(true);
            let mut old = std::mem::take(self);
            // The new game may not tell what it does.
            let ended = old.last.map_or(0, |last| last.shown);
            old.in_map.retain(|(since, _)| *since > ended);
            *self = Self {
                only_app: old.only_app.take(),
                wall: old.wall,
                osu_frames: std::mem::take(&mut old.osu_frames),
                osu_until: old.osu_until,
                misses: std::mem::take(&mut old.misses),
                late_frames: std::mem::take(&mut old.late_frames),
                map_changes: old.in_map.iter().copied().collect(),
                in_map: std::mem::take(&mut old.in_map),
                niri_until: old.niri_until,
                interruptions: std::mem::take(&mut old.interruptions),
                last_numbers: std::mem::take(&mut old.last_numbers),
                commits: old.commits,
                clocks: std::mem::take(&mut old.clocks),
                hit_sounds: std::mem::take(&mut old.hit_sounds),
                checks: std::mem::take(&mut old.checks),
                without_niri: old.without_niri.clone(),
                ended: Some(Box::new(old)),
                ..Self::default()
            };
        }
        self.window = Some(id);
        self.app = Some(app.to_owned());
    }

    fn add_osu(&mut self, line: OsuLine) {
        let time = line.time / 1000;
        if time < self.osu_until {
            // The lines before are from before a reboot, which starts the clock again.
            self.osu_until = 1;
            self.osu_frames.clear();
            self.misses.clear();
            self.late_frames.clear();
            self.in_map.clear();
            self.map_changes.clear();
        }
        for state in &line.states {
            let since = state.since / 1000;
            if self.in_map.back().is_none_or(|(last, _)| *last < since) {
                let in_map = matches!(state.state.as_str(), "playing" | "replay");
                if self.in_map.is_empty() && !in_map {
                    self.start_was_outside();
                }
                self.in_map.push_back((since, in_map));
                if self
                    .map_changes
                    .last()
                    .is_none_or(|(_, last)| *last != in_map)
                {
                    self.map_changes.push((since, in_map));
                }
            }
        }
        if self.without_niri.is_some() && self.window.is_some() {
            self.add_frames_of_log(&line);
        }
        if self.osu_until > 1 && time > self.osu_until && self.focused && self.is_in_map(time) {
            self.made.0 += u64::from(line.made);
            self.made.1 += (time - self.osu_until).min(2 * SECOND);
        }
        // With backup frames, there are always some which are not shown.
        let refresh = u64::from(self.output.refresh_us);
        let length = time.saturating_sub(self.osu_until);
        let one_per_refresh = u64::from(line.made) * refresh <= length + length / 10 + refresh;
        if let Some(late) = line.late {
            self.late_frames.extend(late);
        } else if line.discarded > 0 && refresh > 0 && one_per_refresh {
            self.misses.push_back((self.osu_until, time));
        }
        self.osu_until = time;
        self.missing += u64::from(line.dropped);
        for frame in &line.frames {
            if let (Some(update), Some(song), Some(shown)) =
                (frame.update, frame.game_time, frame.shown)
                && self.is_in_map(update / 1000)
            {
                self.offsets.add(update, song, shown);
            }
        }
        for frame in line.frames {
            if let Some(shown) = frame.shown {
                // With tearing, two can be shown at the same time.
                let key = (shown / 1000, frame.swap.unwrap_or(0));
                self.osu_frames.insert(key, frame);
            }
        }
        for sound in line.sounds {
            let name = sound.name.rsplit('/').next().unwrap_or_default();
            if HIT_SOUNDS.iter().any(|hit| name.contains(hit)) {
                let ms = |ns: u64| ns as f32 / 1e6;
                let onset = (ms(sound.silence), ms(sound.start));
                self.hit_sounds.insert(name.to_owned(), onset);
            }
        }
        for press in line.presses {
            if let (Some(arrived), Some(update)) = (press.arrived, press.update)
                && self.is_in_map(update / 1000)
            {
                let wait = (update.saturating_sub(arrived) / 1000) as u32;
                self.press_times.to_update.add(wait);
                self.arrived_presses.push_back((arrived / 1000, update));
                let press = KeyPress {
                    arrived: arrived / 1000,
                    through_niri: None,
                    to_update: wait,
                    sound: None,
                };
                let first = self.key_presses.entry(update).or_insert(press);
                if press.arrived < first.arrived {
                    *first = press;
                }
                let wait = wait as f32 / 1000.;
                self.slowest_press = Some(self.slowest_press.unwrap_or(0.).max(wait));
            }
        }
        for played in line.played {
            if let (Some(update), Some(called), Some(started)) =
                (played.update, played.called, played.started)
                && let Some(press) = self.key_presses.get_mut(&update)
                && press.sound.is_none()
            {
                let us = |from: u64, to: u64| (to.saturating_sub(from) / 1000) as u32;
                press.sound = Some((us(update, called), us(called, started)));
                self.press_times.add_sound(press);
            }
        }
        if let Some((niri, _)) = self.commits {
            self.match_presses(niri);
        }
        // They can only wait for frames of niri from the last seconds.
        let old = time.saturating_sub(20 * SECOND);
        self.arrived_presses.retain(|(arrived, _)| *arrived >= old);
        self.osu_frames = self.osu_frames.split_off(&(old, 0));
        while self.key_presses.len() > MAX_PRESSES {
            self.key_presses.pop_first();
        }
        while self.misses.front().is_some_and(|(_, end)| *end < old) {
            self.misses.pop_front();
        }
        let is_old = |late: &LateFrame| late.vblank.is_none_or(|vblank| vblank / 1000 < old);
        while self.late_frames.front().is_some_and(is_old) {
            self.late_frames.pop_front();
        }
        // The last one before then still tells about the time after it.
        while self.in_map.get(1).is_some_and(|(since, _)| *since < old) {
            self.in_map.pop_front();
        }
    }

    /// The presses whose updates started in this time, in microseconds.
    pub fn presses_in(&self, updates: Range<u64>) -> Vec<KeyPress> {
        let range = updates.start * 1000..updates.end * 1000;
        self.key_presses
            .range(range)
            .map(|(_, press)| *press)
            .collect()
    }

    /// None if it is too old, so that the session does not have it anymore.
    pub fn index_of(&self, frame: &Frame) -> Option<usize> {
        let start = self
            .frames
            .partition_point(|other| other.shown < frame.shown);
        let same = self.frames.range(start..);
        let mut same = same.take_while(|other| other.shown == frame.shown);
        same.position(|other| other.is(frame)).map(|i| start + i)
    }

    /// The presses which this frame was the first one to show. Most updates have no frame.
    pub fn presses_of(&self, frame: &Frame) -> Vec<KeyPress> {
        let start = || {
            self.frames
                .partition_point(|other| other.shown < frame.shown)
        };
        let i = self.index_of(frame).unwrap_or_else(start);
        let before = i.checked_sub(1).map(|i| &self.frames[i]);
        let is_next = |before: &&Frame| frame.gap > 0 || before.shown == frame.shown;
        let before = before.filter(|before| is_next(before) && before.full);
        match before {
            _ if !frame.full => Vec::new(),
            Some(before) => self.presses_in(before.updated() + 1..frame.updated() + 1),
            None => self.presses_in(frame.updated()..frame.updated() + 1),
        }
    }

    /// The one whose sound took the longest to reach the card.
    pub fn slowest_sound(&self) -> Option<&KeyPress> {
        let presses = self.key_presses.values();
        presses
            .filter(|press| press.sound.is_some())
            .max_by_key(|press| press.took())
    }

    /// The ones of these presses which played a sound, with the times of it. The others hit nothing.
    pub fn hits_of(&self, frame: &Frame) -> Vec<(KeyPress, (u32, u32))> {
        let presses = self.presses_of(frame).into_iter();
        presses
            .filter_map(|press| Some((press, press.sound?)))
            .collect()
    }

    /// The next frame, or the one before, which was the first to show a press with a sound.
    pub fn next_sound(&self, from: Option<&Frame>, forward: bool) -> Option<Frame> {
        let with_sound = |frame: &&Frame| !self.hits_of(frame).is_empty();
        let shown = from.map_or(0, |from| from.shown);
        let index = from.and_then(|from| self.index_of(from));
        let start = || self.frames.partition_point(|frame| frame.shown < shown);
        let index = index.unwrap_or_else(start);
        if forward {
            let mut after = self.frames.range(index..);
            after
                .find(|frame| from.is_none_or(|from| !frame.is(from)) && with_sound(frame))
                .copied()
        } else {
            self.frames.range(..index).rev().find(with_sound).copied()
        }
    }

    /// Finds the presses of niri which arrived in osu! until `until`, the time of the last line of niri.
    fn match_presses(&mut self, until: u64) {
        // The game can be busy when a press comes, but a longer way is another press.
        const LONGEST: u64 = 100_000;
        let ready = |(arrived, _): &&(u64, u64)| *arrived <= until;
        let count = self.arrived_presses.iter().take_while(ready).count();
        // Two keys can be sent before osu! reads the first one, so begin with the last.
        let mut end = self.sent_presses.len();
        for (arrived, update) in self.arrived_presses.drain(..count).rev() {
            let sent = self.sent_presses.iter().take(end);
            let Some(i) = sent.rev().position(|press| press.sent_us <= arrived) else {
                break;
            };
            let press = self.sent_presses[end - 1 - i];
            if arrived - press.sent_us > LONGEST {
                continue;
            }
            end -= i + 1;
            let in_niri = press.sent_us.saturating_sub(press.pressed_us) as u32;
            let to_osu = (arrived - press.sent_us) as u32;
            self.press_times.through_niri.add(in_niri + to_osu);
            self.press_times.in_niri.add(in_niri);
            self.press_times.to_osu.add(to_osu);
            let press = self.key_presses.get_mut(&update);
            if let Some(press) = press.filter(|press| press.arrived == arrived) {
                press.through_niri = Some((in_niri, to_osu));
            }
        }
        // Keeps the last one, which tells which presses of the next line are new.
        let old = until.saturating_sub(20 * SECOND);
        while self.sent_presses.len() > 1 && self.sent_presses[0].sent_us < old {
            self.sent_presses.pop_front();
        }
    }

    /// Whether the game was in a map at this time, or does not tell.
    /// Until osu! tells what it does, all frames count as in a map. They were not if it is in a menu then.
    fn start_was_outside(&mut self) {
        self.outside = std::mem::take(&mut self.summary);
        self.outside_seconds = std::mem::take(&mut self.seconds);
        self.outside_full_frames = std::mem::take(&mut self.full_frames);
        self.typical = Typical::default();
        self.spread = Spread::default();
        self.by_mode = Default::default();
        self.rates.clear();
        for frame in &mut self.frames {
            frame.in_map = false;
        }
    }

    fn is_in_map(&self, time: u64) -> bool {
        let next = self.in_map.partition_point(|(since, _)| *since <= time);
        match next.checked_sub(1) {
            Some(i) => self.in_map[i].1,
            None => self.in_map.is_empty(),
        }
    }

    /// The osu! frame shown at the time, which both know in the same clock.
    fn take_osu_frame(&mut self, shown: u64) -> Option<OsuFrame> {
        let near = (shown.saturating_sub(1), 0)..=(shown + 1, u64::MAX);
        let key = *self.osu_frames.range(near).next()?.0;
        self.osu_frames.remove(&key)
    }

    /// Whether the log only lacks this frame, and has others shortly before and after it.
    fn logs_around(&self, shown: u64) -> bool {
        const NEAR: u64 = SECOND / 10;
        let mut after = self.osu_frames.range((shown, 0)..(shown + NEAR, 0));
        shown < self.last_logged + NEAR && after.next().is_some()
    }

    /// Whether osu! made a frame around this time which missed its refresh.
    fn has_miss(&self, shown: u64) -> bool {
        // osu! learns of it a bit later, so it can be in the next line.
        let mut misses = self.misses.iter();
        misses.any(|(start, end)| (start.saturating_sub(SECOND / 10)..=*end).contains(&shown))
    }

    /// The frame which was planned for a refresh between these two shown frames.
    fn find_late(&self, before: u64, frame: &Frame, normal: &[f32; STEPS]) -> Option<Late> {
        let half = u64::from(frame.refresh_us / 2);
        let missed = before + half..frame.shown.saturating_sub(half);
        let us = |ns: Option<u64>| ns.map(|ns| ns / 1000);
        let late = self
            .late_frames
            .iter()
            .find(|late| us(late.vblank).is_some_and(|vblank| missed.contains(&vblank)))?;

        let (draw, swap) = (us(late.draw)?, us(late.swap)?);
        let (planned, target) = (us(late.planned)?, us(late.target)?);
        let began = draw.max(us(late.update_end).unwrap_or(draw));
        let took = |from: u64, to: u64| to.saturating_sub(from) as f32;
        let ready = us(late.gpu);
        let by = ready.unwrap_or(swap).saturating_sub(target) as u32;
        if by == 0 && ready.is_some() {
            return Some(Late {
                reason: LateReason::Plan,
                by,
                held: None,
            });
        }
        let (reason, _) = [
            (LateReason::Start, took(planned, draw)),
            (LateReason::Update, took(draw, began)),
            (LateReason::Cpu, took(began, swap) - normal[DRAWS] * 1000.),
            (
                LateReason::Gpu,
                ready.map_or(0., |ready| took(swap, ready) - normal[GPU] * 1000.),
            ),
        ]
        .into_iter()
        .max_by(|(_, a), (_, b)| a.total_cmp(b))?;
        let held = match reason {
            LateReason::Start => late.start_wait.and_then(|waited| {
                let ms = waited as f32 / 1e6;
                (ms * 1000. >= took(planned, draw) / 2.).then_some(Held {
                    why: Why::Waited,
                    step: DRAWS,
                    ms,
                })
            }),
            LateReason::Update => {
                let update = us(late.update).zip(us(late.update_end));
                let took = update.map(|(start, end)| took(start, end) / 1000.);
                let usage = Usage::new(late.update_cpu, late.update_wait, late.update_gc);
                self.held(UPDATES, usage, took.unwrap_or(0.), normal)
            }
            LateReason::Cpu => {
                let usage = Usage::new(late.draw_cpu, late.draw_wait, late.draw_gc);
                self.held(DRAWS, usage, took(began, swap) / 1000., normal)
            }
            LateReason::Gpu | LateReason::Plan => None,
        };
        Some(Late { reason, by, held })
    }

    /// Why a step of the update or the draw thread took so long, if it took longer than normal.
    fn held(
        &self,
        step: usize,
        usage: Option<Usage>,
        took: f32,
        normal: &[f32; STEPS],
    ) -> Option<Held> {
        let (sum, count) = self.ran[usize::from(step == DRAWS)];
        let normal = normal[step];
        let ran = match count {
            0 => normal,
            count => ((sum / f64::from(count)) as f32).min(normal),
        };
        usage?.held(step, took, normal, ran)
    }

    /// The same for a frame which was shown.
    pub fn held_in(&self, frame: &Frame, step: usize, normal: &[f32; STEPS]) -> Option<Held> {
        let usage = frame.usage[usize::from(step == DRAWS)];
        self.held(step, usage, frame.steps()[step], normal)
    }

    fn was_interrupted(&self, from: u64, to: u64) -> bool {
        let i = self.interruptions.partition_point(|time| *time <= from);
        self.interruptions.get(i).is_some_and(|time| *time < to)
    }

    /// Whether frames shown until `time` can still get their osu! frame.
    fn osu_can_come(&self, time: u64) -> bool {
        // osu! writes a line each second, and keeps a frame back for a second at most.
        self.osu_until > 0
            && self.osu_until < time + 2 * SECOND
            && self.niri_until < time + 5 * SECOND
    }

    fn finish_seconds(&mut self, all: bool) {
        while let Some(first) = self.waiting.front() {
            let second = first.niri.shown_us / SECOND;
            let end = (second + 1) * SECOND;
            if !all && (self.niri_until < end || self.osu_can_come(end)) {
                return;
            }
            let count = self
                .waiting
                .iter()
                .take_while(|waiting| waiting.niri.shown_us < end)
                .count();
            let frames: Vec<_> = self.waiting.drain(..count).collect();
            let frames = frames
                .into_iter()
                .map(|waiting| {
                    let shown = waiting.niri.shown_us;
                    let osu = self.take_osu_frame(shown);
                    let missed = self.has_miss(shown);
                    // A new state starts in the update which reports it.
                    let update = osu.and_then(|osu| osu.update).map(|update| update / 1000);
                    // Without the focus, a map can go on, but osu! neither paces nor logs its frames.
                    let paced = self.in_map.is_empty() || osu.is_some() || self.logs_around(shown);
                    if osu.is_some() {
                        self.last_logged = shown;
                    }
                    let in_map = paced && self.is_in_map(update.unwrap_or(shown));
                    Frame {
                        missed,
                        in_map,
                        ..Frame::new(&waiting, osu.as_ref())
                    }
                })
                .collect();
            self.finish_second(second, frames);
        }
    }

    fn finish_second(&mut self, time: u64, mut frames: Vec<Frame>) {
        let longest_freeze = if self.is_osu() {
            LONGEST_FREEZE
        } else {
            LONGEST_FREEZE_OF_APPS
        };

        let mut last = self.last;
        frames.retain_mut(|frame| {
            let gap = last.map(|last| frame.shown - last.shown);
            match (gap, last) {
                (Some(gap), Some(last))
                    if gap < longest_freeze && !self.was_interrupted(last.shown, frame.shown) =>
                {
                    frame.gap = gap as u32;
                }
                _ => {
                    self.break_ended = frame.shown;
                    // Back in the game, its old picture shows first, and is no latency.
                    if last.is_some() && u64::from(frame.starts[UPDATES]) > SECOND {
                        return false;
                    }
                }
            }
            if frame.in_map && last.is_some_and(|last| !last.in_map) {
                self.break_ended = frame.shown;
            }
            frame.after_break = frame.shown < self.break_ended + SETTLE;
            frame.set_wait(last.as_ref());
            last = Some(*frame);
            true
        });
        if frames.is_empty() {
            return;
        }

        // With VRR, the display follows the game, so its own rhythm is the refresh.
        let with_vrr = frames.iter().filter(|frame| frame.vrr && frame.gap > 0);
        let mut gaps: Vec<u32> = with_vrr.map(|frame| frame.gap).collect();
        gaps.sort_unstable();
        let rhythm = gaps.get(gaps.len() / 2).copied().unwrap_or(0);
        for frame in &mut frames {
            let mut unit = frame.refresh_us.max(1);
            if frame.vrr {
                unit = unit.max(rhythm);
            }
            frame.stay = ((frame.gap + unit / 2) / unit).clamp(1, u32::from(u16::MAX)) as u16;
        }
        // osu! wants a new frame for each refresh, so it is never at half the rate on purpose.
        let usual = if self.is_osu() {
            1
        } else {
            usual_stay(&frames, self.commit_rate)
        };

        let of_all = Typical::of(&frames, true);
        let ready_of_all = Typical::of(&frames, false);
        let normal = self
            .typical
            .steps()
            .or(of_all.steps())
            .or(ready_of_all.steps())
            .unwrap_or_default();

        let mut before = self.last;
        for frame in &mut frames {
            if frame.gap > 0 && frame.stay > usual {
                frame.lost = frame.stay - usual;
                let shown_before = before.map_or(0, |before| before.shown);
                frame.late = self.find_late(shown_before, frame, &normal);
                let steps = frame.steps();
                let extra = |step: usize| steps[step] - normal[step];
                let slower = if extra(UPDATES) > extra(DRAWS) {
                    UPDATES
                } else {
                    DRAWS
                };
                frame.held = self.held_in(frame, slower, &normal);
                let cause = self.find_cause(frame, &normal);
                frame.cause = Some(match cause {
                    Cause::Cpu => frame.held.and_then(Held::cause).unwrap_or(cause),
                    Cause::Missed => {
                        let held = frame.late.and_then(|late| late.held);
                        let better = held.and_then(Held::cause);
                        if better.is_some() {
                            frame.held = held;
                        }
                        better.unwrap_or(cause)
                    }
                    _ => cause,
                });
                if frame.held.is_some_and(|held| held.why == Why::Waited) {
                    self.newest_wait = frame.shown;
                }
            }
            if self.without_niri.is_none() {
                frame.set_stretched(frame.refresh_us.max(rhythm), &normal);
            }
            if let Some(usual) = ready_of_all.steps() {
                frame.set_old(usual[NIRI..].iter().sum());
            }
            before = Some(*frame);
        }
        self.last = before;
        for frame in frames.iter().filter(|frame| frame.cause.is_none()) {
            for (ran, usage) in self.ran.iter_mut().zip(frame.usage) {
                if let Some(usage) = usage {
                    ran.0 += f64::from(usage.cpu);
                    ran.1 += 1;
                }
            }
        }

        for frame in frames.iter_mut().filter(|frame| !frame.in_map) {
            frame.after_break = false;
        }
        self.frames.extend(&frames);
        let old = self.frames.len().saturating_sub(MAX_FRAMES);
        self.frames.drain(..old);

        let (frames, outside): (Vec<_>, Vec<_>) =
            frames.into_iter().partition(|frame| frame.in_map);
        if !outside.is_empty() {
            for frame in &outside {
                self.outside_full_frames += u32::from(frame.full);
                self.outside.add(frame);
            }
            let second = self.second_of(time, &outside, usual);
            self.outside_seconds.push(second);
        }
        if frames.is_empty() {
            return;
        }
        for frame in &frames {
            if !frame.after_break {
                self.spread.add(frame);
                self.by_mode[usize::from(frame.torn == Some(true))].add(frame);
            }
            self.full_frames += u32::from(frame.full);
            *self.rates.entry(frame.refresh_us).or_default() += 1;
            self.summary.add(frame);
        }
        for frame in frames.iter().filter(|frame| !frame.after_break) {
            self.settled_frames += 1;
            let steps = frame.steps();
            for step in [UPDATES, DRAWS, GPU, TO_NIRI, WAITS_FOR_NIRI, RENDERS] {
                let extra = steps[step] - normal[step];
                self.peaks[step].add(self.settled_frames, frame.shown, extra);
            }
        }
        let second = self.second_of(time, &frames, usual);
        // The first frames of a map are slower, and no other number of the session counts them.
        let settled: Vec<Frame> = frames.iter().filter(|f| !f.after_break).copied().collect();
        self.typical.merge(&Typical::of(&settled, true));
        self.seconds.push(second);
    }

    /// Sums up the frames of a second.
    fn second_of(&self, time: u64, frames: &[Frame], usual: u16) -> Second {
        let mut second = Second {
            time,
            latency: Histogram::default(),
            ready_latency: Histogram::default(),
            slowest: None,
            notable: Vec::new(),
            usual,
            refresh_us: frames.last().map_or(0, |frame| frame.refresh_us),
            composited: frames.iter().filter(|f| !f.direct_scanout).count() as u32,
            torn: frames.iter().filter(|f| f.torn == Some(true)).count() as u32,
            tore_late: frames.iter().filter(|f| f.tore_late()).count() as u32,
            old: frames.iter().filter(|f| f.is_old).count() as u32,
            stutters: 0,
            longest_stay: 0,
            only_after_break: true,
            lost: Default::default(),
            clocks: self
                .clocks
                .iter()
                .find(|clocks| clocks.monotonic_us / SECOND == time)
                .cloned(),
        };
        for frame in frames {
            if let Some(cause) = frame.cause {
                second.stutters += 1;
                second.longest_stay = second.longest_stay.max(frame.stay);
                second.only_after_break &= frame.after_break;
                second.lost[cause as usize] += u32::from(frame.lost);
                if second.notable.len() < MAX_NOTABLE {
                    second.notable.push(*frame);
                }
            }
            second.ready_latency.add(frame.latency_us(false));
            if frame.full {
                second.latency.add(frame.latency_us(true));
            }
            let slower = second.slowest.is_none_or(|slowest| {
                let latency = |frame: &Frame| (frame.full, frame.latency_us(frame.full));
                latency(&slowest) < latency(frame)
            });
            if slower {
                second.slowest = Some(*frame);
            }
        }
        second
    }

    /// Why the frame did not come in time for the VBlank before it.
    fn find_cause(&self, frame: &Frame, normal: &[f32; STEPS]) -> Cause {
        let refresh = frame.refresh_us;
        let steps = frame.steps();
        let long = u64::from(frame.gap) >= FREEZE && frame.stay >= 4;

        // niri takes what is ready when it starts, so many ms before the VBlank.
        let lead = (normal[RENDERS..].iter().sum::<f32>() * 1000.) as u32;
        let ready = frame.starts[NIRI];
        // Without niri, the normal time contains all that the frame waits, so it was as early as always.
        let as_always = refresh + lead - (refresh / 50).min(lead);
        if self.without_niri.is_some() && !frame.vrr && ready >= as_always {
            return Cause::Display;
        }
        if !frame.vrr && ready >= refresh + lead + refresh / 50 {
            let started = frame.starts[RENDERS];
            let queued = frame.starts[WAITS_FOR_SCREEN];
            return if started > refresh && queued > refresh {
                Cause::Display
            } else {
                Cause::Niri
            };
        }
        if long {
            return Cause::Freeze;
        }
        if !frame.full {
            return Cause::Game;
        }

        // What took nearly a refresh is too slow. Otherwise it is what took longer than normal.
        let refresh = refresh as f32 / 1000.;
        let cpu = steps[UPDATES].max(steps[DRAWS]);
        let cpu_extra = (steps[UPDATES] - normal[UPDATES]).max(steps[DRAWS] - normal[DRAWS]);
        let gpu_extra = steps[GPU] - normal[GPU];
        let handover_extra = steps[TO_NIRI] - normal[TO_NIRI];
        if handover_extra > (refresh * 0.1).max(cpu_extra).max(gpu_extra) {
            return Cause::Handover;
        }
        if cpu.max(steps[GPU]) > refresh * 0.9 {
            return if steps[GPU] >= cpu {
                Cause::Gpu
            } else {
                Cause::Cpu
            };
        }
        if cpu_extra.max(gpu_extra) > refresh * 0.1 {
            return if gpu_extra >= cpu_extra {
                Cause::Gpu
            } else {
                Cause::Cpu
            };
        }
        if frame.missed || frame.late.is_some() {
            return Cause::Missed;
        }
        Cause::Unknown
    }
}

/// Its window in Wine.
const STABLE: &str = "osu!.exe";

fn is_osu(app: &str) -> bool {
    let app = app.to_ascii_lowercase();
    app.starts_with("osu!") || app == "osu" || app.starts_with("sh.ppy.osu")
}

/// For how many refreshes the frames stay when nothing is late.
///
/// A game at half the refresh rate is even when each frame stays for two refreshes. But if it
/// makes more frames than that, each of these refreshes shows an old frame although it should not.
fn usual_stay(frames: &[Frame], commit_rate: f32) -> u16 {
    let stays: Vec<(u16, u32)> = frames
        .iter()
        .filter(|frame| frame.gap > 0)
        .map(|frame| (frame.stay, frame.gap))
        .collect();
    let time: f32 = stays.iter().map(|(_, gap)| *gap as f32 / 1e6).sum();
    if stays.is_empty() || time <= 0. {
        return 1;
    }
    if commit_rate > stays.len() as f32 / time * 1.2 {
        return 1;
    }
    let share = |stay: u16| {
        let same = stays.iter().filter(|(other, _)| *other == stay).count();
        same as f32 / stays.len() as f32
    };
    let mode = (1..=8).max_by(|a, b| share(*a).total_cmp(&share(*b)));
    let mode = mode.unwrap_or(1);
    // Such as 24 fps at 60 Hz, which stays for 2 and 3 refreshes in turn.
    if mode > 1 && share(mode) + share(mode + 1) > 0.95 && share(mode + 1) > 0.35 {
        mode + 1
    } else if share(mode) > 0.5
        || mode > 1 && share(mode - 1) > 0.35 && share(mode) + share(mode - 1) > 0.95
    {
        mode
    } else {
        1
    }
}

#[cfg(test)]
#[path = "../examples/simulate.rs"]
pub mod simulate;

#[cfg(test)]
mod tests {
    use super::simulate::{Second as Story, Simulation, story};
    use super::*;
    use crate::{input, text, view};

    fn play(lines: &str) -> Session {
        let mut session = Session::default();
        for line in lines.lines() {
            session.add(input::parse(line).unwrap().unwrap());
        }
        session.finish();
        session
    }

    fn causes(session: &Session) -> Vec<(Cause, u32, u32)> {
        let causes = session.summary.sorted();
        causes
            .into_iter()
            .map(|(cause, summary)| (cause, summary.count, summary.lost))
            .collect()
    }

    #[test]
    fn tells_how_far_a_second_measurement_is_away() {
        let story = Simulation::default().run(&[Story::Good; 12]);
        // lazer sees the end of the GPU 7 µs earlier than niri, and once 30 µs. The largest one counts.
        let mut parts = story.split("\"gpu\":");
        let mut lines = parts.next().unwrap().to_owned();
        for (i, part) in parts.enumerate() {
            let (gpu, rest) = part.split_once(',').unwrap();
            let early = if i == 1000 { 30_000 } else { 7000 };
            lines += &format!("\"gpu\":{},{rest}", gpu.parse::<u64>().unwrap() - early);
        }
        let lines = lines.replace("\"average\":", "\"bass\":{\"to_card\":2.25},\"average\":");
        let session = play(&lines);
        assert_eq!(session.main_spread().apart, [Some(0), Some(30), Some(30)]);
        let sound = session.sound().unwrap().levels().unwrap();
        assert_eq!(sound.to_card, Some((2.25, 2.25)));

        let without = play(&story);
        assert_eq!(without.sound().unwrap().levels().unwrap().to_card, None);
    }

    #[test]
    fn finds_each_cause() {
        for refresh_us in [2778, 5556] {
            // The slow steps in the story are longer than each of these refreshes.
            let simulation = Simulation {
                refresh_us,
                ..Simulation::default()
            };
            for (second, cause) in [
                (Story::Freeze, Cause::Freeze),
                (Story::SlowGpu, Cause::Gpu),
                (Story::SlowCpu, Cause::Cpu),
                (Story::Niri, Cause::Niri),
                (Story::Handover, Cause::Handover),
                (Story::Display, Cause::Display),
                (Story::Missed, Cause::Missed),
                (Story::Waited, Cause::Waited),
                (Story::Collected, Cause::Collected),
                (Story::Blocked, Cause::Blocked),
                (Story::LateStart, Cause::Waited),
            ] {
                let mut seconds = vec![Story::Good; 12];
                seconds[6] = second;
                let session = play(&simulation.run(&seconds));
                let found = causes(&session);
                assert_eq!(found.len(), 1, "{refresh_us} {cause:?}: {found:?}");
                assert_eq!(found[0].0, cause, "{refresh_us}");
                assert!(session.seconds[6].stutters > 0);
                // The last one can end in the next second.
                assert!(session.seconds[6].stutters + 1 >= session.summary.count);
                assert_eq!(session.missing, 0);
                assert!(session.full());
            }
        }
    }

    #[test]
    fn does_not_blame_niri_for_a_frame_which_it_did_not_have() {
        let mut seconds = vec![Story::Good; 12];
        seconds[6] = Story::Handover;
        let session = play(&Simulation::default().run(&seconds));
        let late = session.frames.iter().find(|frame| frame.lost > 0).unwrap();
        let steps = late.steps();
        assert!((steps[TO_NIRI] - 1.6).abs() < 0.01, "{steps:?}");
        let text = panel(&session);
        assert!(text.contains("Handed over late"), "{text}");
        assert!(!text.contains("Niri too slow"), "{text}");
        let row = |name: &str| text.find(name).unwrap_or_else(|| panic!("{name}:\n{text}"));
        // Below neither lazer nor niri.
        assert!(
            row("│  └─ GPU draws") < row("├─ on the way to niri"),
            "{text}"
        );
        assert!(
            row("├─ on the way to niri") < row("├─ niri (compositor)"),
            "{text}"
        );
    }

    #[test]
    fn blames_the_settings_of_the_game_not_of_now() {
        let mut seconds = vec![Story::Good; 12];
        seconds[6] = Story::SlowCpu;
        let slow = "\"governor\":\"powersave\",\"energy_preference\":\"balance_power\"";
        let fast = "\"governor\":\"performance\",\"energy_preference\":\"performance\"";
        let recording = Simulation::default().run(&seconds);
        assert!(recording.contains(slow));
        let shown = |recording: &str, later: &str| {
            let mut session = play(recording);
            let clocks = recording
                .lines()
                .rfind(|line| line.contains(slow) || line.contains(fast));
            let clocks = clocks.unwrap().replace(slow, later).replace(fast, later);
            session.add(input::parse(&clocks).unwrap().unwrap());
            let view = view::View {
                session: &session,
                selection: None,
                zoomed: false,
                scroll: 0,
                zoom: view::Zoom::default(),
                fitted: false,
                help: None,
                details: true,
                doctor: None,
                live: false,
                interactive: false,
                last_latency: None,
                width: 200,
                height: 100,
            };
            let lines = view.draw();
            let lines: Vec<_> = lines.iter().map(|line| line.render(200, false)).collect();
            lines.join("\n")
        };
        // gamemode sets the governor back when the game closes.
        let good = shown(&recording.replace(slow, fast), slow);
        assert!(!good.contains("clocks up slowly") && !good.contains("scaling_governor"));
        let bad = shown(&recording, fast);
        assert!(bad.contains("clocks up slowly") && bad.contains("scaling_governor"));

        // The clock can also drop with good settings, for example from heat. But half the clock does not
        // make an update take 35 times as long.
        let mut second = 0;
        let mut dropped = String::new();
        for line in recording.replace(slow, fast).lines() {
            let clocks = line.starts_with("{\"clocks\"");
            second += u32::from(clocks);
            let slower = clocks && second == 7;
            let line = if slower {
                line.replace("5200", "2500")
            } else {
                line.to_owned()
            };
            dropped += &(line + "\n");
        }
        let dropped = shown(&dropped, slow);
        assert!(!dropped.contains("2,500 MHz"), "{dropped}");
        assert!(
            dropped.contains("usually 0.12: just a heavy frame"),
            "{dropped}"
        );
        assert!(!dropped.contains("scaling_governor"));
    }

    #[test]
    fn tells_when_the_cpu_slowed_down() {
        let recording = Simulation::default().run(&story("smooth"));
        let governor = |name: &str| {
            let (_, rest) = recording.split_once("\"governor\":\"").unwrap();
            let (now, _) = rest.split_once('"').unwrap();
            recording.replace(
                &format!("\"governor\":\"{now}\""),
                &format!("\"governor\":\"{name}\""),
            )
        };
        // In these seconds, the CPU runs at 1500 MHz.
        let with_slow = |recording: &str, slow: std::ops::Range<u32>| {
            let mut second = 0;
            let lines = recording.lines().map(|line| {
                if !line.starts_with("{\"clocks\"") {
                    return format!("{line}\n");
                }
                second += 1;
                let mhz = if slow.contains(&second) {
                    "1500"
                } else {
                    "5200"
                };
                line.replace("\"cpu_mhz\":5200", &format!("\"cpu_mhz\":{mhz}")) + "\n"
            });
            play(&lines.collect::<String>())
        };
        let performance = governor("performance");
        let slow = with_slow(&performance, 30..100);
        let (before, lowest, _) = slow.cpu_slowed_down().unwrap();
        assert_eq!((before, lowest), (5200, 1500));
        let text = panel(&slow);
        assert!(
            text.contains("slowed down from 5,200 to 1,500 MHz at"),
            "{text}"
        );
        // Only with many more frames than the advice.
        let advice = |fps: u64, refresh_us: u32| {
            let mut session = with_slow(&performance, 30..100);
            session.made = (fps, 1_000_000);
            session.output.refresh_us = refresh_us;
            let text = panel(&session);
            let (_, rest) = text.split_once("set the frame limiter of lazer to ")?;
            rest.split(", so").next().map(str::to_owned)
        };
        let limit = |fps, refresh_us| advice(fps, refresh_us).unwrap_or_default();
        assert_eq!(limit(1000, 22_222), "\"8x refresh rate\" (360 fps)");
        assert_eq!(limit(1000, 5_556), "\"2x refresh rate\" (360 fps)");
        assert_eq!(limit(1000, 2_778), "\"2x refresh rate\" (720 fps)");
        assert_eq!(limit(45, 22_222), "");
        // Not for a moment, and not if the governor may do that.
        for session in [
            with_slow(&performance, 30..45),
            with_slow(&performance, 0..0),
            with_slow(&governor("powersave"), 30..100),
        ] {
            assert_eq!(session.cpu_slowed_down(), None);
            assert!(!panel(&session).contains("slowed down"));
        }
    }

    #[test]
    fn names_who_had_the_cpu() {
        let panel = |second: Story, more: &str| {
            let mut seconds = vec![Story::Good; 12];
            seconds[6] = second;
            let mut session = play(&Simulation::default().run(&seconds));
            if !more.is_empty() {
                session.add(input::parse(more).unwrap().unwrap());
            }
            assert_eq!(
                session.newest_wait > 0,
                matches!(second, Story::Waited | Story::LateStart)
            );
            let view = view::View {
                session: &session,
                selection: None,
                zoomed: false,
                scroll: 0,
                zoom: view::Zoom::default(),
                fitted: false,
                help: None,
                details: true,
                doctor: None,
                live: false,
                interactive: false,
                last_latency: None,
                width: 200,
                height: 100,
            };
            let lines = view.draw();
            let lines: Vec<_> = lines.iter().map(|line| line.render(200, false)).collect();
            lines.join("\n")
        };
        let expect = |text: &str, part: &str| assert!(text.contains(part), "{part}\n{text}");
        let waited = "the update thread waited up to 4.08 ms for a CPU: ";
        let text = panel(Story::Waited, "");
        expect(&text, "Waited for CPU");
        expect(
            &text,
            &format!("{waited}the kernel or another program had it"),
        );
        let suspects = r#"{"suspects":[{"name":"rtw_tx_wq","kernel":true,"turn_us":3300},{"name":"foot","kernel":false,"turn_us":410}]}"#;
        expect(
            &panel(Story::Waited, suspects),
            &format!(
                "{waited}maybe rtw_tx_wq in the kernel (3.3 ms at a time) or foot (0.4 ms at a time) had it"
            ),
        );
        let wifi = r#"[{"section":"System","status":"warn","name":"Wi-Fi","detail":"x","hint":"turn it off, until the next reboot or reconnect: sudo iw dev wlan0 set power_save off\ny"}]"#;
        let text = panel(Story::Waited, wifi);
        expect(&text, &format!("{waited}probably the Wi-Fi driver had it"));
        expect(
            &text,
            "💡 turn off Wi-Fi power saving: sudo iw dev wlan0 set power_save off",
        );
        expect(
            &panel(Story::LateStart, ""),
            "the draw thread waited up to 0.99 ms for a CPU",
        );
        expect(
            &panel(Story::Collected, ""),
            ".NET paused lazer for up to 4.08 ms",
        );
        expect(
            &panel(Story::Blocked, ""),
            "the update thread slept up to 4.08 ms, probably for a lock or a driver",
        );
    }

    /// The recording as an osu! writes it which tells neither late frames nor what it does.
    fn without_late_and_states(recording: &str) -> String {
        let mut old = String::new();
        for line in recording.lines() {
            let mut line = line.to_owned();
            if let Some(states) = line.find(",\"states\":") {
                line.replace_range(states.., "}");
                let late = line.find(",\"late\":").unwrap();
                line.replace_range(late..line.find(",\"presses\":").unwrap(), "");
            }
            old.push_str(&line);
            old.push('\n');
        }
        old
    }

    #[test]
    fn frames_before_the_log_of_a_menu_are_outside_of_maps() {
        let recording = Simulation::default().run(&[Story::Good; 12]);
        let mut from_osu = 0;
        let late: Vec<_> = recording
            .lines()
            .filter(|line| {
                from_osu += u32::from(line.starts_with("{\"time\":"));
                !line.starts_with("{\"version\":")
                    && (from_osu > 3 || !line.starts_with("{\"time\":"))
            })
            .map(|line| {
                let menu = r#""states":[{"since":1000,"state":"menu"}]"#;
                match line.split_once("\"states\":[") {
                    Some((before, after)) => {
                        let after = after.split_once(']').unwrap().1;
                        format!("{before}{menu}{after}")
                    }
                    None => line.to_owned(),
                }
            })
            .collect();
        let session = play(&late.join("\n"));
        assert_eq!(session.summary.frames, 0);
        assert!(session.outside.frames > 0 && session.full());
        assert!(session.frames.iter().all(|frame| !frame.in_map));
    }

    #[test]
    fn unshown_backup_frames_are_no_misses() {
        let mut seconds = vec![Story::Good; 12];
        seconds[6] = Story::Missed;
        let recording = without_late_and_states(&Simulation::default().run(&seconds));
        assert_eq!(causes(&play(&recording)), [(Cause::Missed, 1, 1)]);
        let session = play(&recording.replace("\"made\":1", "\"made\":2"));
        assert_eq!(causes(&session), [(Cause::Unknown, 1, 1)]);
    }

    #[test]
    fn tells_why_a_frame_missed_its_refresh() {
        let mut seconds = vec![Story::Good; 12];
        seconds[6] = Story::Missed;
        let recording = Simulation::default().run(&seconds);
        let missed = |recording: &str| {
            let session = play(recording);
            assert_eq!(causes(&session), [(Cause::Missed, 1, 1)]);
            let mut late = session.frames.iter().filter_map(|frame| frame.late);
            (late.next().unwrap(), late.next())
        };
        let (reason, by) = (LateReason::Gpu, 1000);
        assert_eq!(
            missed(&recording),
            (
                Late {
                    reason,
                    by,
                    held: None
                },
                None
            )
        );

        // The same frame, but it started late, or was finished in time.
        let start = recording.find("\"late\":[{").unwrap();
        let field = |name: &str| {
            let start = start + recording[start..].find(name).unwrap() + name.len();
            let end = start + recording[start..].find([',', '}']).unwrap();
            let value: u64 = recording[start..end].parse().unwrap();
            (start..end, value)
        };
        let with = |name: &str, value: u64| {
            let mut changed = recording.clone();
            changed.replace_range(field(name).0, &value.to_string());
            changed
        };
        let planned = field("\"planned\":").1;
        let (late, _) = missed(&with("\"planned\":", planned - 3_000_000));
        assert_eq!(late.reason, LateReason::Start);
        let target = field("\"target\":").1;
        let (late, _) = missed(&with("\"target\":", target + 1_500_000));
        assert_eq!((late.reason, late.by), (LateReason::Plan, 0));
    }

    #[test]
    fn menus_count_apart() {
        let session = play(&Simulation::default().run(&story("menus")));
        // The last frame of the map is shown in the next second.
        assert_eq!(session.seconds.len(), 28);
        assert_eq!(session.seconds[27].ready_latency.count(), 1);
        assert_eq!(causes(&session), [(Cause::Missed, 2, 2)]);
        // Eight seconds with a freeze each.
        let freezes = session.outside.causes[Cause::Freeze as usize];
        assert_eq!((freezes.count, session.outside.count), (8, 8));
        assert!(session.typical.steps().is_some());

        // The chart has them in columns of their own. In a column with both, only the map counts.
        let candles = view::Candles::new(&session, 100);
        let outside = |candles: &view::Candles| {
            let outside = candles.list.iter().filter(|candle| candle.outside);
            outside.count()
        };
        assert_eq!((candles.list.len(), outside(&candles)), (35, 7));
        assert!(candles.frames(&session, 0, None).iter().all(|f| !f.in_map));
        let candles = view::Candles::new(&session, 20);
        assert_eq!((candles.seconds, outside(&candles)), (2, 3));
        assert!(candles.frames(&session, 2, None).iter().all(|f| f.in_map));
        assert_eq!(
            session.frames.iter().filter(|f| !f.in_map).count() as u32,
            session.outside.frames
        );

        // Autoplay goes on in the background.
        let mut played = vec![Story::Good; 10];
        played.extend([Story::Unfocused; 8]);
        played.extend([Story::Good; 10]);
        let session = play(&Simulation::default().run(&played));
        assert_eq!(session.summary.count, 0);
        assert!(session.seconds.len() <= 21);
        assert!(session.outside_seconds.len() >= 8 && session.outside.count > 0);

        assert_eq!(session.summary.composited, 0);
        let session = play(&Simulation::default().run(&[Story::Good, Story::Niri, Story::Menu]));
        assert_eq!(
            (session.summary.composited, session.outside.composited),
            (1, 0)
        );
        assert_eq!(session.seconds[1].composited, 1);

        let session = play(&Simulation::default().run(&[Story::Menu; 6]));
        assert_eq!((session.summary.frames, session.seconds.len()), (0, 0));
        assert_eq!(session.outside_seconds.len(), 6);
        assert!(session.outside.frames > 900);
        assert_eq!(session.press_times.to_update.count(), 0);
    }

    #[test]
    fn finds_the_time_which_was_never_needed() {
        let mut left = Histogram::default();
        assert_eq!(left.spare(2), 0.);
        for (us, count) in [(700, 1), (900, 1), (1200, 1), (1650, 5000)] {
            for _ in 0..count {
                left.add(us);
            }
        }
        let spare = |outliers| (left.spare(outliers) * 100.).round();
        assert_eq!(
            (spare(0), spare(1), spare(2), spare(3)),
            (0., 20., 50., 95.)
        );
        // All frames are the same, so nothing is known about less time.
        let mut same = Histogram::default();
        (0..5000).for_each(|_| same.add(1650));
        assert_eq!(same.spare(3), 0.);
    }

    #[test]
    fn tells_what_it_measured_on_the_panel() {
        let recording = Simulation::default().run(&story("smooth"));
        // Of the settings, without the mark of a tip.
        let good = play(&recording);
        for name in ["niri", "sound", "hit sounds"] {
            assert!(!is_tip(&good, name), "{name}:\n{}", panel(&good));
        }
        let checks = good.doctor_checks();
        assert!(!checks.is_empty());
        assert!(
            checks
                .iter()
                .all(|check| check.section != "Measured while you played")
        );
        assert!(
            checks
                .iter()
                .all(|check| !MEASURED.contains(&&check.name[..]))
        );

        // niri's count goes up by one in each of its lines.
        let missing = |every: usize| {
            let mut count = 0;
            let lines = recording.lines().map(|line| {
                count += usize::from(line.contains("\"headroom_us\""));
                let missed = format!("\"missed\":{},\"headroom_us\"", 7 + count / every);
                line.replace("\"headroom_us\"", &missed) + "\n"
            });
            play(&lines.collect::<String>())
        };
        // The chart has a row for tearing, also if all frames are the same.
        let chart = |recording: &str| {
            let text = panel(&play(recording));
            let row = text.lines().find(|line| line.trim().starts_with("scanout"));
            row.map(str::to_owned)
        };
        let told = |torn: &str| {
            let told = format!("\"direct_scanout\":true,\"torn\":{torn}");
            recording.replace("\"direct_scanout\":true", &told)
        };
        let row = chart(&told("false")).unwrap();
        assert!(row.contains("▪▪") && row.contains("╱ tearing"), "{row}");
        assert!(!chart(&recording).unwrap().contains("tearing"));
        assert_eq!(chart(&without_niri(&recording, None)), None);
        let row = chart(&told("true")).unwrap();
        let cells = row.split('│').nth(1).unwrap().trim_start();
        assert!(cells.starts_with("╱╱"), "{row}");

        // Composited frames stand out, but not outside of maps, where all is gray.
        let mut played = vec![Story::Menu; 6];
        played.extend([Story::Good; 6]);
        let composited = Simulation::default().run(&played);
        let composited = composited.replace("\"direct_scanout\":true", "\"direct_scanout\":false");
        let lines = panel_lines(&play(&composited));
        let mut rows = lines.iter().map(|line| line.cells());
        let row = rows.find(|row| {
            row.iter()
                .map(|(c, _)| c)
                .collect::<String>()
                .contains("scanout │")
        });
        let row = row.unwrap();
        let text: String = row.iter().map(|(c, _)| c).collect();
        let legend = text.split("  ▪ direct (good)").next().unwrap();
        let marks = &row[14..legend.chars().count()];
        let marks: Vec<_> = marks.iter().filter(|(c, _)| *c != ' ').collect();
        assert!(marks.len() > 6 && marks[0].0 == '■', "{text}");
        let yellow = text::color(text::Color::Warn);
        assert!(marks.iter().all(|(c, _)| *c == '■'));
        assert!(marks[0].1 != yellow && marks[marks.len() - 1].1 == yellow);

        let none = setting(&missing(usize::MAX), "timing").unwrap();
        assert!(none.starts_with("niri missed none"), "{none}");
        assert!(is_tip(&missing(1), "timing"));

        // The simulated doctor warns about the CPU clocks, which has to be fixed first.
        let mut session = play(&recording);
        session.niri_missed = 100;
        let timing = |session: &Session| session.niri_timing().unwrap().0;
        session
            .last_niri_missed
            .insert(session.output.name.clone(), 100);
        assert!(timing(&session).ends_with("first: CPU clocks"));
        session.checks[0].name = "USB audio".to_owned();
        assert!(timing(&session).contains("max-render-time-headroom 1.3"));

        // Two minutes with one frame which had less time left than the others.
        session.niri_missed = 0;
        session.summary.time = 121_000_000;
        session.spread.left = Histogram::default();
        session.spread.left.add(700);
        (0..5000).for_each(|_| session.spread.left.add(1200));
        assert!(timing(&session).contains("max-render-time-headroom 0.3"));
        assert!(!session.niri_timing().unwrap().1);
        session.on_battery = true;
        assert!(!timing(&session).contains('\n'));

        let late = play(&recording.replace("\"start\":180000", "\"start\":12000000"));
        assert!(is_tip(&late, "hit sounds"));
        let (all, _) = late.hit_sound_files(9).unwrap();
        assert!(all.contains("soft-hitnormal") && !all.contains("soft-hitwhistle"));
        let (short, _) = late.hit_sound_files(0).unwrap();
        assert!(short.contains("more") && !short.contains("soft-hitnormal"));

        let composited = recording.replace("\"direct_scanout\":true", "\"direct_scanout\":false");
        let composited = play(&composited);
        assert!(is_tip(&composited, "niri"));
        assert!(panel(&composited).contains("something was over lazer"));

        let menus = Simulation::default().run(&[Story::Menu; 6]);
        let menus = menus.replace("\"direct_scanout\":true", "\"direct_scanout\":false");
        let menus = play(&menus);
        assert!(!is_tip(&menus, "niri"));
        assert!(panel(&menus).contains("composited outside of maps"));
        assert!(!panel(&menus).contains("something was over lazer"));

        let session = play(&recording);
        let sound = session.sound().unwrap();
        assert_eq!(((sound.left * 100.).round(), sound.ran_out), (85., 0));
        // It ran out two times.
        let crackles = recording.replacen("\"restarted\":false", "\"restarted\":true", 3);
        let crackles = crackles.replacen("\"restarted\":true", "\"restarted\":false", 1);
        assert_eq!(play(&crackles).sound().unwrap().ran_out, 2);
        let crackles = recording.replace("\"restarted\":false", "\"cuts\":15");
        let crackles = play(&crackles);
        assert!(is_tip(&crackles, "sound"));
        assert!(
            setting(&crackles, "sound")
                .unwrap()
                .contains("crackled all the time")
        );

        // osu! does not measure them without its log.
        let simulation = Simulation {
            log: false,
            ..Simulation::default()
        };
        let session = play(&simulation.run(&story("smooth")));
        assert_eq!(setting(&session, "hit sounds"), None);
    }

    #[test]
    fn a_smooth_session_has_no_stutter() {
        for refresh_us in [2778, 4167, 5556, 6944, 16667] {
            let simulation = Simulation {
                refresh_us,
                ..Simulation::default()
            };
            let session = play(&simulation.run(&story("smooth")));
            assert_eq!(session.summary.lost, 0);
            assert_eq!(session.seconds.len(), 60);
            // As simulated: 1.95 ms of osu!, and 0.7 + 1.12 ms until the VBlank. An input waits for
            // half a refresh before that.
            let latency = session.median_latency().unwrap() - refresh_us as f32 / 2000.;
            assert!((3.7..3.9).contains(&latency), "{latency}");
        }
    }

    #[test]
    fn a_frame_a_refresh_older_than_the_others_is_old() {
        let session = play(&Simulation::default().run(&story("smooth")));
        assert_eq!(session.summary.old, 0);
        let mut frame = *session.frames.back().unwrap();
        frame.vrr = false;
        let usual = frame.latency(false);
        for start in &mut frame.starts[..=NIRI] {
            *start += frame.refresh_us;
        }
        frame.set_old(usual);
        assert!(frame.is_old);
        // All frames are as late, so the latency is higher, but it does not jump.
        frame.set_old(frame.latency(false));
        assert!(!frame.is_old);
        frame.torn = Some(true);
        frame.set_old(usual);
        assert!(!frame.is_old);
    }

    #[test]
    fn tells_that_only_late_frames_tear() {
        let simulation = Simulation {
            refresh_us: 22_222,
            ..Simulation::default()
        };
        let recording = simulation.run(&story("smooth"));
        // Adaptive VSync only tears the late frames.
        let mut count = 0;
        let never = recording.replace(
            "\"direct_scanout\":true",
            "\"direct_scanout\":true,\"torn\":false",
        );
        let one_late = never.lines().map(|line| {
            count += usize::from(line.contains("\"torn\":"));
            let is_late = count == 20 && line.contains("\"torn\":");
            line.replacen("\"torn\":false", &format!("\"torn\":{is_late}"), 1) + "\n"
        });
        let text = main_screen(&play(&one_late.collect::<String>()));
        assert!(text.contains(": good with Adaptive VSync at"), "{text}");
        let text = main_screen(&play(&never));
        assert!(text.contains(": good without tearing at"), "{text}");
    }

    #[test]
    fn tells_the_latency_with_and_without_tearing() {
        let recording = Simulation::default().run(&story("smooth"));
        let half = recording.lines().count() / 2;
        // From the middle on, or always, or never.
        let session = |from: usize| {
            let lines = recording.lines().enumerate().map(|(i, line)| {
                let told = format!("\"direct_scanout\":true,\"torn\":{}", i >= from);
                line.replace("\"direct_scanout\":true", &told) + "\n"
            });
            play(&lines.collect::<String>())
        };
        let mixed = session(half);
        assert!(mixed.is_mixed());
        assert!(mixed.tearing_stopped().is_some());
        assert!(panel(&mixed).contains("driver probably refused it"));
        // Full video memory alone is no problem, only together with lost tearing.
        let with_memory = |from: usize, most: u32, now: u32| {
            let mut session = session(from);
            for (background, used) in [(false, most), (true, now)] {
                session.add(Input::Clocks(Clocks {
                    background,
                    video_memory: Some(VideoMemory { used, total: 512 }),
                    ..Clocks::default()
                }));
            }
            session
        };
        // The text in the live view and in a recording.
        let texts = |session: &Session| {
            [true, false].map(|live| {
                let view = view::View {
                    live,
                    ..view(session)
                };
                let lines = view.draw();
                let lines = lines.iter().map(|line| line.render(200, false));
                lines.collect::<Vec<_>>().join("\n")
            })
        };
        let [live, recorded] = texts(&with_memory(half, 470, 440));
        assert!(
            live.contains("did not tear: the video memory is nearly full"),
            "{live}"
        );
        assert!(
            live.contains("(now 440 of 512 MiB, peaked 470 at "),
            "{live}"
        );
        assert!(
            recorded.contains("was nearly full (at the end 440 of 512 MiB, peaked 470 at "),
            "{recorded}"
        );
        assert!(live.contains("Close other programs"), "{live}");
        let [live, _] = texts(&with_memory(half, 470, 300));
        assert!(
            live.contains("was nearly full (now 300 of 512 MiB, peaked 470 at "),
            "{live}"
        );
        assert!(
            live.contains("Now there is room, so restart the game"),
            "{live}"
        );
        assert!(panel(&with_memory(half, 300, 300)).contains("driver probably refused it"));
        assert!(!panel(&with_memory(0, 510, 510)).contains("nearly full"));
        let text = panel(&mixed);
        assert!(
            text.contains("tearing, 3") || text.contains("tearing, 6"),
            "{text}"
        );
        assert!(text.contains("Steps of the frames with"), "{text}");
        assert!(!text.contains("frames per second"), "{text}");
        for from in [0, usize::MAX] {
            let session = session(from);
            assert!(!session.is_mixed());
            assert_eq!(session.tearing_stopped(), None);
            let text = panel(&session);
            assert!(text.contains("Steps of all frames"), "{text}");
            // The simulated monitor also draws from top to bottom with tearing. Nothing is drawn in the
            // blanking of 0.1 ms, and tearing can start at any spot.
            let blank = if from == 0 { 0. } else { 0.1 };
            let draws = (session.output.refresh() - blank) / 2.;
            let seen = session.median_latency().unwrap() + draws;
            assert!(text.contains(&format!("≈{seen:.2}")), "{text}");
            assert!(
                text.contains(&format!("visible after about {seen:.1} ms")),
                "{text}"
            );
            assert!(
                !text.contains("without it") && !text.contains("with it"),
                "{text}"
            );
        }
    }

    #[test]
    fn explains_the_wait_for_the_frame() {
        let text = |name: &str| {
            let text = panel(&play(&Simulation::default().run(&story(name))));
            text.split_whitespace().collect::<Vec<_>>().join(" ")
        };
        let smooth = text("smooth");
        assert!(smooth.contains("├─ compositor VSync "), "{smooth}");
        let slow = panel(&play(&Simulation::default().run(&[Story::Overloaded; 12])));
        // The wait is not the work of lazer. The settings have a line "lazer" too.
        let tree = &slow[slow.find("  picture latency").unwrap()..];
        let row = |name: &str| tree.find(name).unwrap_or_else(|| panic!("{name}:\n{tree}"));
        assert!(row("├─ waits for next frame") < row("├─ lazer"), "{tree}");
        assert!(row("├─ lazer") < row("│  ├─ updates"), "{tree}");
    }

    #[test]
    fn adds_the_way_over_usb_to_the_sound() {
        let story = Simulation::default().run(&story("smooth"));
        let total = |text: &str| {
            let row = text.lines().find(|line| line.contains("  sound latency"));
            let row = row.unwrap_or_else(|| panic!("{text}")).to_owned();
            let number = row
                .split('≈')
                .nth(1)
                .and_then(|rest| rest.split_whitespace().next());
            number.unwrap().parse::<f32>().unwrap()
        };
        let without = panel(&play(&story));
        assert!(!without.contains("USB"), "{without}");
        // At 48,000 Hz, 24 samples are 0.5 ms.
        let lines = story.replace("\"average\":", "\"over_usb\":24.0,\"average\":");
        let text = panel(&play(&lines));
        let row = text
            .lines()
            .find(|line| line.contains("on its way over USB"));
        assert!(row.is_some_and(|row| row.contains("≈0.50")), "{text}");
        assert!(
            (total(&text) - total(&without) - 0.5).abs() < 0.02,
            "{text}"
        );
        let short = main_screen(&play(&lines));
        assert!(short.contains(", USB 0.50"), "{short}");
    }

    #[test]
    fn leaves_out_silence_which_is_too_short_to_show() {
        let mut session = play(&Simulation::default().run(&story("smooth")));
        assert!(panel(&session).contains(" and up to 0.9 ms of silence"));
        for (silence, _) in session.hit_sounds.values_mut() {
            *silence = 0.02;
        }
        let text = panel(&session);
        assert!(
            text.contains("the DAC and its own buffer and the headphones"),
            "{text}"
        );
        assert!(!text.contains("of silence"), "{text}");
    }

    #[test]
    fn counts_the_wait_for_the_next_update() {
        let frame = |update: u64, full: bool, gap: u32, before: Option<&Frame>| {
            let simulated = play(&Simulation::default().run(&story("smooth")));
            let mut frame = *simulated.frames.back().unwrap();
            frame.shown = update + 3000;
            frame.starts = [3000, 3000, 2900, 2800, 2600, 1000, 1000, 900, 800, 0];
            (frame.full, frame.gap) = (full, gap);
            frame.set_wait(before);
            frame
        };
        let wait = |frame: &Frame| (frame.steps()[WAITS_FOR_UPDATE] * 1000.).round();
        let first = frame(100_000, true, 0, None);
        assert_eq!(wait(&first), (first.refresh_us / 2) as f32);
        let paced = frame(105_600, true, 5600, Some(&first));
        assert_eq!((wait(&paced), paced.latency_us(true)), (2800., 5800));
        assert_eq!(paced.updated(), 105_600);
        // Many more frames, so less of a wait.
        let torn = frame(107_000, true, 1400, Some(&paced));
        assert_eq!(wait(&torn), 700.);
        // The time of a break is no wait.
        let after_break = frame(9_000_000, true, 0, Some(&torn));
        assert_eq!(wait(&after_break), 700.);
        let unknown = frame(9_001_400, false, 1400, Some(&after_break));
        assert_eq!(wait(&unknown), 0.);
        // Not half a refresh, which is only right without tearing.
        let after_unknown = frame(9_002_800, true, 1400, Some(&unknown));
        assert_eq!(wait(&after_unknown), 700.);
    }

    #[test]
    fn leaves_out_the_old_picture_after_a_break() {
        let mut session = play(&Simulation::default().run(&story("smooth")));
        let end = session.frames.back().unwrap().shown;
        let before = session.frames.len();
        let back = end + 100 * SECOND;
        session.interruptions.push_back(end + SECOND);
        // The first frame was made before the break.
        for (i, update) in [end + 1000, back + 3000, back + 8000]
            .into_iter()
            .enumerate()
        {
            let shown = back + 5556 * (i as u64 + 1);
            let ready = shown - 900;
            let niri = format!(
                r#"{{"number":{i},"window_id":5,"ready_us":{ready},"started_us":{ready},"queued_us":{ready},"shown_us":{shown},"direct_scanout":true}}"#
            );
            let osu = format!(
                r#"{{"update":{},"swap":{}}}"#,
                update * 1000,
                (update + 500) * 1000
            );
            let osu = serde_json::from_str(&osu).unwrap();
            session.osu_frames.insert((shown, 0), osu);
            session.waiting.push_back(Waiting {
                niri: serde_json::from_str(&niri).unwrap(),
                by_niri: true,
                ready,
                refresh_us: 5556,
                vrr: false,
                blank_us: 0,
            });
        }
        session.finish_seconds(true);
        assert_eq!(session.frames.len(), before + 2);
        let new = session.frames.range(before..);
        assert!(new.clone().all(|frame| frame.full));
        let slowest = new.map(|frame| frame.latency_us(true)).max().unwrap();
        assert!(slowest < 20_000, "{slowest}");
    }

    #[test]
    fn counts_refreshes_by_time_with_tearing() {
        let simulated = play(&Simulation::default().run(&story("smooth")));
        let mut frame = *simulated.frames.back().unwrap();
        let mut summary = Summary::default();
        (frame.torn, frame.gap, frame.stay) = (Some(true), frame.refresh_us / 20, 1);
        (0..200).for_each(|_| summary.add(&frame));
        assert!(
            (9.8..10.2).contains(&summary.refreshes),
            "{}",
            summary.refreshes
        );
        assert!((summary.refresh().unwrap() - frame.refresh()).abs() < 0.01);
    }

    #[test]
    fn a_frame_which_the_log_lacks_does_not_leave_the_map() {
        let recording = Simulation::default().run(&story("menus"));
        let before = play(&recording);
        // The first frame of a line in the middle of the map.
        let mut lines: Vec<String> = recording.lines().map(str::to_owned).collect();
        let logs: Vec<usize> = (0..lines.len())
            .filter(|i| lines[*i].contains("\"presses\"") && !lines[*i].contains("\"version\""))
            .collect();
        let line = &mut lines[logs[15]];
        let start = line.find("\"frames\":[").unwrap() + 10;
        let end = start + line[start..].find('}').unwrap() + 2;
        line.replace_range(start..end, "");
        let after = play(&lines.join("\n"));
        assert_eq!(after.full_frames + 1, before.full_frames);
        assert_eq!(after.summary.frames, before.summary.frames);
        assert_eq!(after.settled_frames, before.settled_frames);
    }

    #[test]
    fn two_frames_can_be_shown_at_the_same_time() {
        let mut session = Session::default();
        let frame = |update: u64, shown: u64| {
            let (update, swap, shown) = (update * 1000, (update + 500) * 1000, shown * 1000);
            format!(r#"{{"update":{update},"swap":{swap},"gpu":{swap},"shown":{shown}}}"#)
        };
        let frames = [frame(1000, 3000), frame(2000, 3000), frame(3000, 4000)].join(",");
        let line = format!(r#"{{"time":5000000,"made":3,"frames":[{frames}],"presses":[]}}"#);
        session.add(input::parse(&line).unwrap().unwrap());
        let mut update_of = |shown| session.take_osu_frame(shown).and_then(|frame| frame.update);
        let updates = [3000, 3000, 4000, 4000].map(&mut update_of);
        assert_eq!(
            updates,
            [Some(1_000_000), Some(2_000_000), Some(3_000_000), None]
        );
    }

    #[test]
    fn tells_if_frames_are_composited_because_of_two_gpus() {
        let recording = Simulation::default().run(&story("smooth"));
        let gpu = "\"monitor_gpu\":{\"device\":\"0000:05:00.0\"},\"gpu_level\"";
        let other = recording.replace("\"gpu_level\"", gpu);
        let reason = "probably because lazer runs on another GPU than the monitor";
        // Direct scanout can still work.
        assert!(!panel(&play(&other)).contains("another GPU"));
        let drawn =
            |text: &str| text.replace("\"direct_scanout\":true", "\"direct_scanout\":false");
        assert!(!panel(&play(&drawn(&recording))).contains("another GPU"));
        let session = play(&drawn(&other));
        assert!(panel(&session).contains(reason), "{}", panel(&session));
        assert!(!panel(&session).contains("something was over lazer"));

        // Another compositor does not tell, so it is a guess.
        let guess = "maybe no direct scanout, as lazer runs on another GPU";
        assert!(panel(&play(&without_niri(&other, None))).contains(guess));
        assert!(!panel(&play(&without_niri(&recording, None))).contains(guess));
    }

    #[test]
    fn tells_when_the_gpu_sleeps_between_frames() {
        let mut session = play(&Simulation::default().run(&story("smooth")));
        let mut sample = |asleep: Option<bool>, times: usize| {
            for _ in 0..times {
                session.add(Input::Clocks(Clocks {
                    gpu_asleep: asleep,
                    ..Clocks::default()
                }));
            }
            session.gpu_sleeps()
        };
        assert!(!sample(None, 40));
        assert!(!sample(Some(false), 40));
        // Such as while a map loads.
        assert!(!sample(Some(true), 2));
        assert!(!sample(Some(false), 10));
        assert!(sample(Some(true), 3));
        // After the user turned it off.
        assert!(!sample(Some(false), 30));
    }

    #[test]
    fn counts_the_cuts_of_the_sound_everywhere() {
        // Also in samples without frames, for example while a map loads.
        let mut session = play(&Simulation::default().run(&story("menus")));
        let before = session.sound().map_or(0, |sound| sound.ran_out);
        for cuts in [3, 0, 28] {
            let sound = SoundBuffer {
                rate: 44_100,
                buffer: 64,
                left: 5,
                cuts,
                ..SoundBuffer::default()
            };
            session.add(Input::Clocks(Clocks {
                sound: Some(sound),
                ..Clocks::default()
            }));
        }
        assert_eq!(session.sound().unwrap().ran_out, before + 31);
    }

    #[test]
    fn shows_what_was_used_of_the_sound_buffer() {
        let recording = Simulation::default().run(&story("menus"));
        let mut samples = 0;
        let lines = recording.lines().map(|line| {
            samples += u32::from(line.starts_with("{\"clocks\""));
            match samples {
                // In a menu.
                2 => line.replace("\"restarted\":false", "\"cuts\":28"),
                10 => line.replace("\"left\":41", "\"left\":8"),
                _ => line.replace("\"left\":41", "\"left\":63"),
            }
        });
        let session = play(&lines.collect::<Vec<_>>().join("\n"));
        let view = view::View {
            session: &session,
            selection: None,
            zoomed: false,
            scroll: 0,
            zoom: view::Zoom::default(),
            fitted: false,
            help: None,
            details: true,
            doctor: None,
            live: false,
            interactive: false,
            last_latency: None,
            width: 200,
            height: 100,
        };
        let lines = view.draw().into_iter().map(|line| line.render(200, false));
        let row = lines.into_iter().find(|line| line.contains("xrun risk │"));
        let row = row.unwrap();
        let (_, cells) = row.split_once('│').unwrap();
        assert!(cells.starts_with("▁x▁▁▁▁▁▁▁▇▁▁▁▁"), "{cells}");
        assert!(cells.contains("x xrun (cut out)"), "{cells}");
    }

    #[test]
    fn shows_the_way_of_the_sound() {
        let recording = Simulation::default().run(&story("smooth"));
        let block = |recording: &str| {
            let text = panel(&play(recording));
            let blocks = text.split("\n\n").filter(|block| {
                let starts = ["  Sound", "  Audio buffer", "  Key presses"];
                starts.iter().any(|name| block.starts_with(name))
                    || block.contains(" key presses, ms")
            });
            blocks.collect::<Vec<_>>().join("\n\n")
        };
        let sound = |text: &str| recording.replace("\"period\":64,\"buffer\":128", text);

        // 1.33 ms in the buffer after each write, and the card needs 0.67 of it.
        let text = block(&sound("\"period\":64,\"buffer\":128,\"reads_ahead\":32"));
        let row = |text: &str, name: &str| {
            let row = text.lines().find(|line| line.contains(name));
            row.unwrap_or_else(|| panic!("no {name}:\n{text}"))
                .to_owned()
        };
        let numbers = |text: &str, name: &str| {
            let row = row(text, name);
            row.split_whitespace().collect::<Vec<_>>().join(" ")
        };
        assert!(text.contains(" key presses, ms"), "{text}");
        assert!(row(&text, "  sound latency").contains('█'), "{text}");
        assert!(row(&text, "Key delay").contains("1.00"), "{text}");
        assert!(
            row(&text, "waits for update thread").contains('░'),
            "{text}"
        );
        assert!(
            numbers(&text, "waits for next write").contains("≈0.67 ≈1.33"),
            "{text}"
        );
        assert!(row(&text, "lazer judges the hit").contains('█'), "{text}");
        assert!(row(&text, "waits for audio thread").contains('░'), "{text}");
        let buffer = numbers(&text, "waits in the buffer");
        assert!(buffer.contains("≈1.33 ≈1.33"), "{text}");
        assert!(text.contains("up to 0.9 ms of silence"), "{text}");
        // Each press counts once, although two sounds start.
        let session = play(&recording);
        assert_eq!(
            session.press_times.judges.count(),
            session.press_times.to_update.count()
        );

        // Two sounds of one update are one press, and each press came through niri.
        assert_eq!(
            session.press_times.through_niri.count(),
            session.press_times.to_update.count()
        );
        assert!(row(&text, "waits for niri").contains("░"), "{text}");
        assert!(row(&text, "waits for input thread").contains("░"), "{text}");
        // A niri which does not tell the presses.
        let old = recording.replace("\"recent_presses\"", "\"other\"");
        let text = block(&old);
        assert!(text.contains("  sound latency"), "{text}");
        assert!(!text.contains("waits for niri"), "{text}");

        // As much as the card needs, but nothing to spare.
        let tight = "\"period\":32,\"buffer\":64,\"reads_ahead\":32";
        let text = block(&sound(tight).replace("\"left\":41", "\"left\":20"));
        assert!(text.contains(" too late  "), "{text}");
        assert!(
            text.contains("→ in the launcher, set Period size"),
            "{text}"
        );

        // A card which does not tell what it needs, and which ran out.
        let text = block(&recording.replace("\"restarted\":false", "\"cuts\":1"));
        assert!(
            !text.contains("deadline") && !text.contains("can crackle"),
            "{text}"
        );
        assert!(text.contains("the sound cut out"), "{text}");

        // An osu! which does not log when sounds start: the presses, and the way through the card.
        let old = recording.replace("\"played\":[{", "\"other\":[{");
        let text = panel(&play(&old));
        assert!(text.contains("  Key presses, "), "{text}");
        assert!(text.contains("  played to sound card"), "{text}");
        assert!(!text.contains("lazer judges the hit"), "{text}");

        // The official osu!, without any frames.
        let stock = without_niri(&without_late_and_states(&recording), None);
        let stock: Vec<&str> = stock
            .lines()
            .filter(|line| !line.contains("\"presses\"") && !line.contains("\"version\""))
            .collect();
        let text = panel(&play(&stock.join("\n")));
        assert!(text.contains("  played to sound card"), "{text}");
        assert!(
            text.contains("and silence at the start of the hit sounds"),
            "{text}"
        );

        // Through the sound server.
        let text = panel(&play(
            &sound("\"period\":64,\"buffer\":128").replace("\"shared\":false", "\"shared\":true"),
        ));
        assert!(text.contains("goes through the sound server"), "{text}");
        assert!(!text.contains("sound card  "), "{text}");
    }

    #[test]
    fn crackles_outside_of_maps_give_no_tip() {
        let recording = Simulation::default().run(&story("menus"));
        let changes = play(&recording).map_changes;
        assert!(!changes.is_empty());
        // Cuts in the seconds which the function picks.
        let with_cuts = |pick: &dyn Fn(bool) -> bool| {
            let lines = recording.lines().map(|line| {
                let Ok(Some(Input::Clocks(clocks))) = input::parse(line) else {
                    return line.to_owned() + "\n";
                };
                let time = clocks.monotonic_us;
                let last = changes.iter().rev().find(|(since, _)| *since <= time);
                let in_map =
                    last.is_some_and(|(since, in_map)| *in_map && time - since >= 2 * SECOND);
                if pick(in_map) {
                    line.replace("\"restarted\":false", "\"cuts\":1") + "\n"
                } else {
                    line.to_owned() + "\n"
                }
            });
            play(&lines.collect::<String>())
        };
        let outside = with_cuts(&|in_map| !in_map);
        assert!(outside.sound().unwrap().ran_out > 0);
        assert_eq!(outside.sound_in_maps().unwrap().crackles, 0);
        assert!(!is_tip(&outside, "sound"));
        assert!(panel(&outside).contains(", but not in maps"));
        let text = setting(&outside, "sound").unwrap();
        assert!(
            text.contains("no crackles in ") && text.contains(" in menus or right after a start"),
            "{text}"
        );
        let inside = with_cuts(&|in_map| in_map);
        let sound = inside.sound_in_maps().unwrap();
        assert!(sound.crackles > 0 && sound.crackles == sound.seconds);
        assert!(is_tip(&inside, "sound"));
    }

    #[test]
    fn reports_the_sound_to_the_launcher() {
        let recording = Simulation::default().run(&story("menus"));
        let session = play(&recording);
        let report = session.sound_report().unwrap();
        assert_eq!((report.period, report.buffer), (64, 128));
        assert_eq!((report.crackles, report.in_maps), (0, Some(0)));
        let session = play(&recording.replace("\"restarted\":false", "\"cuts\":28"));
        let report = session.sound_report().unwrap();
        assert!(report.crackles == report.seconds && report.seconds > 20);
        assert!((1..report.crackles).contains(&report.in_maps.unwrap()));
        assert_eq!(report.next, Some((32, 4)));
        // Only what can delay the sound.
        let mut session = session;
        let check = |name: &str, detail: &str| Check {
            name: name.to_owned(),
            status: "warn".to_owned(),
            detail: detail.to_owned(),
            section: String::new(),
            hint: String::new(),
        };
        session.checks = vec![
            check("USB input", "x"),
            check("Preemption", "voluntary\nmore"),
        ];
        let causes = session.sound_report().unwrap().fix_first;
        assert_eq!(causes, [("Preemption".to_owned(), "voluntary".to_owned())]);
        let text = panel(&session);
        assert!(
            text.contains("fix these warnings of the doctor first: Preemption"),
            "{text}"
        );
        let shared = |recording: &str| recording.replace("\"shared\":false", "\"shared\":true");
        assert!(play(&shared(&recording)).sound_report().is_none());
        let mut session = play(&shared(
            &recording.replace("\"restarted\":false", "\"cuts\":28"),
        ));
        session.checks.clear();
        let text = panel(&session);
        assert!(
            text.contains("pick your sound card as ALSA device"),
            "{text}"
        );
    }

    #[test]
    fn recommends_the_next_buffer() {
        let step = |period, periods, reads_ahead| {
            let sound = SoundBuffer {
                period,
                buffer: period * periods,
                reads_ahead,
                ..SoundBuffer::default()
            };
            sound.next_step()
        };
        assert_eq!(step(16, 4, 32), Some((16, 5)));
        assert_eq!(step(32, 2, 32), Some((16, 4)));
        assert_eq!(step(64, 3, 0), Some((64, 4)));
        assert_eq!(step(128, 2, 0), Some((64, 4)));
        assert_eq!(step(1024, 6, 0), None);
        // It always gives more time, and never lands on a buffer which is too tight.
        for period in [8, 16, 32, 45, 64, 128, 256] {
            for (periods, reads_ahead) in (2..=6).flat_map(|n| [(n, 0), (n, 32)]) {
                let (next, count) = step(period, periods, reads_ahead).unwrap();
                let room = next * (count - 1);
                assert!(room > period * (periods - 1) && room > reads_ahead);
            }
        }
    }

    #[test]
    fn tells_that_the_card_reads_ahead_of_the_game() {
        let mut session = Session::default();
        let mut check = |period, buffer, reads_ahead| {
            session.sound = None;
            session.add_sound(
                0,
                &SoundBuffer {
                    rate: 44_100,
                    period,
                    buffer,
                    reads_ahead,
                    left: 30,
                    ..SoundBuffer::default()
                },
            );
            session.sound().unwrap().buffer.clone()
        };
        let tight = check(32, 64, 32);
        assert!(tight.too_tight() && (0.72..0.73).contains(&tight.ms(32)));
        assert!(
            tight
                .next_step_text()
                .contains("16 frames and Buffer to 4 periods")
        );
        assert!(check(16, 48, 32).too_tight());
        for (period, buffer, reads_ahead) in [(16, 64, 32), (32, 96, 32), (32, 64, 0)] {
            assert!(!check(period, buffer, reads_ahead).too_tight());
        }
    }

    #[test]
    fn the_line_of_the_cursor_has_the_color_of_its_column() {
        let session = play(&Simulation::default().run(&story("menus")));
        let candles = view::Candles::new(&session, 100);
        let mut late = [0, 0];
        for column in 0..candles.list.len() {
            let second = candles.list[column].first;
            for frame in candles.frames(&session, column, None) {
                let is_late = frame.in_map && frame.lost > 0;
                let worst = view::worst(&session, &candles.frames(&session, column, None));
                if !is_late || worst.map(|worst| worst.shown) != Some(frame.shown) {
                    continue;
                }
                for zoomed in [false, true] {
                    let view = view::View {
                        selection: Some(view::Selection { second, frame }),
                        zoomed,
                        ..view(&session)
                    };
                    let cells: Vec<_> = view.draw().iter().flat_map(text::Line::cells).collect();
                    // A long bar leaves no room for it.
                    if let Some((_, line)) = cells.iter().find(|(c, _)| *c == '┊') {
                        assert!(line.bold && line.color.is_some(), "{column} {zoomed}");
                        late[usize::from(zoomed)] += 1;
                    }
                }
            }
        }
        assert!(late[0] > 0 && late[1] > 0, "{late:?}");
    }

    #[test]
    fn shows_the_sound_of_a_column_and_of_a_frame() {
        let session = play(&Simulation::default().run(&story("smooth")));
        let draw_in = |height, second, frame, zoomed| {
            let view = view::View {
                session: &session,
                selection: Some(view::Selection { second, frame }),
                zoomed,
                scroll: 0,
                zoom: view::Zoom::default(),
                fitted: false,
                help: None,
                details: true,
                doctor: None,
                live: false,
                interactive: true,
                last_latency: None,
                width: 200,
                height,
            };
            let lines = view.draw();
            let lines: Vec<_> = lines.iter().map(|line| line.render(200, false)).collect();
            lines.join("\n")
        };
        let draw = |second, frame, zoomed| draw_in(100, second, frame, zoomed);
        let candles = view::Candles::new(&session, 100);
        let second = candles.list[3].first;
        let frames = candles.frames(&session, 3, None);
        let column = draw(second, frames[0], false);
        // Every 45th of 180 frames has a press.
        assert!(
            column.contains("the slowest of 4 in this column"),
            "{column}"
        );
        assert!(column.contains("waits in the buffer"), "{column}");
        assert!(!column.contains("↑↓ scroll"), "{column}");
        let rows = column.lines().count();
        assert_eq!(draw_in(rows, second, frames[0], false), column);
        let small = draw_in(rows - 3, second, frames[0], false);
        assert!(small.contains("↑↓ scroll, 1-"), "{small}");
        assert_eq!(small.lines().count(), rows - 3);

        let with: Vec<_> = frames
            .iter()
            .filter(|frame| !session.presses_of(frame).is_empty())
            .collect();
        assert_eq!(with.len(), 4);
        let text = draw(second, *with[0], true);
        let press = session.presses_of(with[0])[0];
        assert!(text.contains("Steps of a key press, ms"), "{text}");
        let row = |name: &str| text.lines().find(|line| line.contains(name)).unwrap();
        let (judge, _) = press.sound.unwrap();
        let judge = format!("{:.2}", judge as f32 / 1000.);
        assert!(row("lazer judges the hit").contains(&judge), "{text}");
        let (niri, osu) = press.through_niri.unwrap();
        for (name, us) in [("waits for niri", niri), ("waits for input thread", osu)] {
            assert!(
                row(&format!("─ {name}")).contains(&format!("{:.2}", us as f32 / 1000.)),
                "{text}"
            );
        }
        let without = frames
            .iter()
            .find(|frame| session.presses_of(frame).is_empty());
        let text = draw(second, *without.unwrap(), true);
        assert!(text.contains("press s for the next one"), "{text}");
        let marks = text.lines().find(|line| line.contains("     hits │"));
        assert!(marks.unwrap().contains('●'), "{text}");

        let next = session.next_sound(Some(with[0]), true).unwrap();
        assert_eq!(next.shown, with[1].shown);
        let previous = session.next_sound(Some(&next), false).unwrap();
        assert_eq!(previous.shown, with[0].shown);
        let first = session.next_sound(None, true).unwrap();
        assert!(session.next_sound(Some(&first), false).is_none());
    }

    #[test]
    fn keeps_the_sound_buffer_in_its_place() {
        // The lowest level is another one each second, and once the sound cuts out.
        let mut samples = 0;
        let recording = Simulation::default().run(&story("mixed"));
        let lines = recording.lines().map(|line| {
            samples += u32::from(line.starts_with("{\"clocks\""));
            let left = match samples {
                9 => "\"cuts\":1,\"left\":0".to_owned(),
                _ => format!("\"left\":{}", 28 + samples * 7 % 35),
            };
            let line = line.replace("\"left\":41", &left);
            line.replace("\"buffer\":128", "\"buffer\":128,\"reads_ahead\":32")
        });
        let recording = lines.collect::<Vec<_>>().join("\n");
        let session = play(&recording);
        let draw = |session: &Session, selection, zoomed, width| {
            let view = view::View {
                session,
                selection,
                zoomed,
                scroll: 0,
                zoom: view::Zoom::default(),
                fitted: false,
                help: None,
                details: true,
                doctor: None,
                live: false,
                interactive: true,
                last_latency: None,
                width,
                height: 200,
            };
            let lines = view.draw().into_iter();
            lines
                .map(|line| line.render(width, false))
                .collect::<Vec<_>>()
        };
        // The line of the block, where its bars start, how long they are, and their mark.
        let place = |lines: &[String]| {
            let at = lines.iter().position(|line| line.starts_with("  worst "));
            let line = &lines[at.unwrap()];
            let bar = |c: &char| "░▇│┃x".contains(*c);
            // Not the x of "xrun".
            let from = line.chars().position(|c| c != 'x' && bar(&c)).unwrap();
            let cells: Vec<char> = line.chars().skip(from).take_while(bar).collect();
            let mark = cells.iter().position(|c| *c == '┃').unwrap();
            // After the deadline, nothing is free: the card has it, or it is missing.
            assert!(!cells[mark..].contains(&'░') && !cells[..mark].contains(&'x'));
            // Which way the sound goes, at both ends of the bars.
            let flow: Vec<char> = lines[at.unwrap() - 2].chars().collect();
            let flow: String = flow[from..].iter().collect();
            let source = ["lazer ", "sound server "];
            assert!(
                source.iter().any(|source| flow.starts_with(source)),
                "{flow}"
            );
            assert!(flow.ends_with("> sound card"), "{flow}");
            assert_eq!(flow.chars().count(), cells.len());
            let deadline = &lines[at.unwrap() + 1];
            let arrow = |text: &str| {
                let at = deadline.find(text).unwrap();
                deadline[..at].chars().count()
            };
            let right = if deadline.contains("▲ deadline") {
                arrow("▲ deadline")
            } else {
                arrow("deadline ▲") + 9
            };
            assert_eq!(right, from + mark);
            // The end of the first period, where osu! writes.
            if deadline.contains('└') {
                let first = cells.iter().position(|c| *c == '│').unwrap();
                assert_eq!((arrow("└"), arrow("┘")), (from, from + first - 1));
            }
            (at.unwrap(), from, cells.len(), mark)
        };
        let find = |lines: &[String], name: &str| {
            let line = lines.iter().find(|line| line.contains(name));
            line.unwrap_or_else(|| panic!("no {name}: {lines:#?}"))
                .clone()
        };
        for width in [80, 120, 200] {
            let whole = place(&draw(&session, None, false, width));
            let candles = view::Candles::new(&session, view::candle_columns(width));
            let mut scales = std::collections::BTreeSet::new();
            let mut verdicts = std::collections::BTreeSet::new();
            let mut columns_at = std::collections::BTreeSet::new();
            let mut frames_at = std::collections::BTreeSet::new();
            for (column, candle) in candles.list.iter().enumerate() {
                let Some(frame) = candles.frames(&session, column, None).first().copied() else {
                    continue;
                };
                let second = candle.first;
                let selection = view::Selection { second, frame };
                let lines = draw(&session, Some(selection), false, width);
                let at = place(&lines);
                assert_eq!((at.1, at.2, at.3), (whole.1, whole.2, whole.3));
                columns_at.insert(at.0);
                find(&lines, "Audio buffer in this column");
                let worst = find(&lines, "  worst ");
                let what = ["to spare", "too late", "xrun"];
                verdicts.extend(what.into_iter().filter(|what| worst.contains(what)));
                scales.extend(
                    lines
                        .iter()
                        // The names of the numbers are in the same line.
                        .filter(|line| line.contains("column max"))
                        .filter_map(|line| line.split("  0  ").nth(1).map(str::to_owned)),
                );
                let lines = draw(&session, Some(selection), true, width);
                let at = place(&lines);
                assert_eq!((at.1, at.2, at.3), (whole.1, whole.2, whole.3));
                frames_at.insert(at.0);
            }
            assert!(
                verdicts.len() >= 2 && verdicts.contains("xrun"),
                "{verdicts:?}"
            );
            assert_eq!(scales.len(), 1, "{scales:?}");
            assert_eq!((columns_at.len(), frames_at.len()), (1, 1));

            // In a small terminal, it is there for all columns or for none.
            for height in 10..70 {
                let shown = candles
                    .list
                    .iter()
                    .enumerate()
                    .filter_map(|(column, candle)| {
                        let frame = *candles.frames(&session, column, None).first()?;
                        let second = candle.first;
                        let view = view::View {
                            session: &session,
                            selection: Some(view::Selection { second, frame }),
                            zoomed: false,
                            scroll: 0,
                            zoom: view::Zoom::default(),
                            fitted: false,
                            help: None,
                            details: true,
                            doctor: None,
                            live: false,
                            interactive: true,
                            last_latency: None,
                            width,
                            height,
                        };
                        let mut lines = view.draw().into_iter();
                        Some(lines.any(|line| line.render(width, false).starts_with("  worst ")))
                    });
                let shown: std::collections::BTreeSet<bool> = shown.collect();
                assert_eq!(shown.len(), 1, "{width} x {height}");
            }
        }

        // The average, the worst, and the cut.
        let lines = draw(&session, None, false, 200);
        let sound = session.sound().unwrap();
        let levels = sound.levels().unwrap();
        assert!(levels.usual_low > 0.6 && levels.lowest == 0.);
        assert!((levels.average.unwrap() - 88.5 / 48.).abs() < 0.001);
        assert!(find(&lines, "  worst ").contains("xrun"));
        let worst = find(&lines, "  worst ");
        let missing = worst.rsplit('┃').next().unwrap().trim_end();
        assert!(
            missing.len() > 5 && missing.chars().all(|c| c == 'x'),
            "{worst}"
        );
        assert!(find(&lines, "  average ").contains("1.18 ms to spare"));
        assert!(find(&lines, "  Audio buffer").contains("cut out 1 time"));

        // Another size, as many as 8 periods, and the sound server. Without a measured average.
        for periods in 2..=8 {
            let other = recording
                .replace("\"buffer\":128", &format!("\"buffer\":{}", periods * 64))
                .replace(",\"average\":88.5", "")
                .replace("\"shared\":false", "\"shared\":true");
            let lines = draw(&play(&other), None, false, 80);
            let (_, _, _, mark) = place(&lines);
            assert_eq!(mark, (44. - 44. / (periods * 2) as f32).round() as usize);
            let worst = find(&lines, "  worst ");
            assert_eq!(worst.matches('│').count(), periods - 1, "{worst}");
            assert!(
                !lines
                    .iter()
                    .any(|line| line.contains('└') && line.contains("period"))
            );
            assert!(!lines.iter().any(|line| line.starts_with("  average ")));
            find(&lines, "  usual peak ");
            find(&lines, "Sound server buffer");
        }
    }

    #[test]
    fn shows_only_a_summary_without_the_details() {
        let recording = Simulation::default().run(&story("mixed"));
        let session = play(&recording);
        let draw = |details, column: Option<usize>| {
            let candles = view::Candles::new(&session, view::candle_columns(160));
            let selection = column.map(|column| view::Selection {
                second: candles.list[column].first,
                frame: candles.frames(&session, column, None)[0],
            });
            let view = view::View {
                session: &session,
                selection,
                zoomed: false,
                scroll: 0,
                zoom: view::Zoom::default(),
                fitted: false,
                help: None,
                details,
                doctor: None,
                live: false,
                interactive: true,
                last_latency: None,
                width: 160,
                height: 200,
            };
            let lines = view.draw().into_iter().map(|line| line.render(160, false));
            lines.collect::<Vec<_>>()
        };
        let at = |lines: &[String], start: &str| lines.iter().position(|l| l.starts_with(start));
        let (short, long) = (draw(false, None), draw(true, None));
        for name in ["  Picture ", "  Sound  ", "  Buffer "] {
            // The details come below, so that nothing moves.
            assert!(at(&short, name).is_some(), "{name}: {short:#?}");
            assert_eq!(at(&short, name), at(&long, name));
        }
        let short_text = short.join("\n");
        assert!(short_text.contains("until visible"), "{short_text}");
        let at = |lines: &[String], name: &str| lines.iter().position(|l| l.contains(name));
        for name in ["  Steps of all", " key presses, ms", "  Audio buffer"] {
            assert_eq!(at(&short, name), None);
            assert!(at(&long, name) > at(&long, "  Buffer "), "{name}");
        }
        let column = draw(false, Some(1));
        assert!(at(&column, "  Audio buffer in this column").is_some());
        assert_eq!(at(&column, "     stutter"), at(&short, "     stutter"));
        // Also if all is well: no row looks like not measured.
        let row = |session: &Session| panel(session).contains("  scanout │");
        assert!(row(&session));
        assert!(row(&play(&Simulation::default().run(&story("smooth")))));
    }

    #[test]
    fn shows_the_sound_in_the_background_apart() {
        let recording = Simulation::default().run(&story("mixed"));
        let recording = recording.replace("\"buffer\":128", "\"buffer\":128,\"reads_ahead\":32");
        let mut session = play(&recording);
        let clocks = session.latest_clocks().unwrap().clone();
        let before = session.sound().unwrap().levels();
        let mut sound = clocks.sound.clone().unwrap();
        let draw = |session: &Session| {
            let view = view::View {
                session,
                selection: None,
                zoomed: false,
                scroll: 0,
                zoom: view::Zoom::default(),
                fitted: false,
                help: None,
                details: true,
                doctor: None,
                live: false,
                interactive: true,
                last_latency: None,
                width: 160,
                height: 200,
            };
            let lines = view.draw().into_iter().map(|line| line.render(160, false));
            lines.collect::<Vec<_>>().join("\n")
        };
        assert!(!draw(&session).contains("in the background, last"));
        for second in 1..=70 {
            sound.left = if second == 65 { 10 } else { 60 };
            session.add(Input::Clocks(Clocks {
                monotonic_us: clocks.monotonic_us + second * 1_000_000,
                background: true,
                sound: Some(sound.clone()),
                ..Clocks::default()
            }));
        }
        let text = draw(&session);
        assert!(text.contains("in the background, last 60 s"), "{text}");
        assert!(text.contains(" too late  "), "{text}");
        // The session does not count it, and it goes away with the focus.
        assert_eq!(session.sound().unwrap().levels(), before);
        assert_eq!(session.latest_clocks(), Some(&clocks));
        session.add(Input::Clocks(clocks));
        assert!(!draw(&session).contains("in the background, last"));
    }

    #[test]
    fn the_sound_row_has_no_holes_between_the_samples() {
        let mut session = play(&Simulation::default().run(&[Story::Good; 30]));
        let (first, last) = session.span().unwrap();
        session.sound = None;
        let sound = SoundBuffer {
            rate: 48_000,
            period: 64,
            buffer: 192,
            reads_ahead: 32,
            left: 96,
            ..SoundBuffer::default()
        };
        let times = (first * 1_000_000 + 50_000..(last + 2) * 1_000_000).step_by(1_095_000);
        times.for_each(|time| session.add_sound(time, &sound));
        let samples = session.sound().unwrap().samples();
        let seconds = samples.map(|(time, _)| time / 1_000_000);
        let seconds: std::collections::BTreeSet<_> = seconds.collect();
        assert!((first..=last).any(|second| !seconds.contains(&second)));
        let candles = view::Candles::new(&session, 100);
        assert_eq!(candles.seconds, 1);
        assert!(candles.list.iter().all(view::Candle::has_sound));
    }

    #[test]
    fn tells_a_late_write_from_an_xrun() {
        let cells = [150, 96, 33, 32, 1, 0].map(|left| {
            let mut session = play(&Simulation::default().run(&[Story::Good; 12]));
            session.sound = None;
            let sound = SoundBuffer {
                rate: 48_000,
                period: 64,
                buffer: 192,
                reads_ahead: 32,
                left,
                ..SoundBuffer::default()
            };
            let (first, last) = session.span().unwrap();
            (first..=last).for_each(|second| session.add_sound(second * 1_000_000, &sound));
            let text = panel(&session);
            let row = text.lines().find(|line| line.contains("xrun risk │"));
            row.unwrap()
                .split_once('│')
                .unwrap()
                .1
                .chars()
                .nth(5)
                .unwrap()
        });
        assert_eq!(cells, ['▁', '▃', '▇', '!', '!', 'x']);
    }

    #[test]
    fn shows_the_sound_getting_tighter_until_it_breaks() {
        let session = play(&Simulation::default().run(&story("xruns")));
        let text = panel(&session);
        let row = text.lines().find(|line| line.contains("xrun risk │"));
        let cells = row.unwrap().split_once('│').unwrap().1;
        let cells: String = cells.split("  ").next().unwrap().to_owned();
        // Each sign once, however many seconds it stays.
        let mut signs: Vec<char> = cells.trim().chars().collect();
        signs.dedup();
        let signs: String = signs.into_iter().collect();
        assert_eq!(signs, "▁▂▃▄▅▆▇!▁▂▃▄▅▆▇!x▁", "{cells}");
        assert_eq!(cells.matches('x').count(), 3, "{cells}");
        assert!(text.contains("the sound cut out 3 times"), "{text}");
        let bass = "BASS at worst   woke up 0.00 ms late, mixed for 2.67 (on a CPU for 0.20 of it";
        assert!(text.contains(bass), "{text}");
    }

    #[test]
    fn a_step_which_takes_half_a_refresh_is_red() {
        for (second, wanted) in [(Story::Good, false), (Story::Overloaded, true)] {
            let lines = panel_lines(&play(&Simulation::default().run(&[second; 12])));
            let is_red = |name: &str| {
                let mut lines = lines.iter().map(text::Line::cells);
                let of_line = |cells: &Vec<(char, text::Style)>| -> String {
                    cells.iter().map(|(cell, _)| cell).collect()
                };
                let cells = lines.find(|cells| of_line(cells).contains(name)).unwrap();
                let digit = cells
                    .iter()
                    .find(|(cell, _)| cell.is_ascii_digit())
                    .unwrap();
                digit.1 == text::color(text::Color::Worst)
            };
            assert_eq!(is_red("GPU draws "), wanted);
            assert!(!is_red("CPU prepares "));
        }
    }

    #[test]
    fn a_menu_is_not_slow_compared_with_maps() {
        let session = play(&Simulation::default().run(&story("menus")));
        let candles = view::Candles::new(&session, view::candle_columns(120));
        let names = |outside: bool| {
            let column = candles.list.iter().position(|c| c.outside == outside);
            let frame = candles.frames(&session, column.unwrap(), None)[0];
            let second = candles.list[column.unwrap()].first;
            let view = view::View {
                session: &session,
                selection: Some(view::Selection { second, frame }),
                zoomed: false,
                scroll: 0,
                zoom: view::Zoom::default(),
                fitted: false,
                help: None,
                details: true,
                doctor: None,
                live: false,
                interactive: true,
                last_latency: None,
                width: 120,
                height: 100,
            };
            let lines = view.draw();
            let lines = lines.iter().map(|line| line.render(120, false));
            lines.collect::<Vec<_>>().join("\n")
        };
        assert!(names(false).contains("slow of "));
        assert!(!names(true).contains("slow of ") && names(true).contains("column max"));
    }

    #[test]
    fn a_candle_above_the_chart_is_still_there() {
        let cells = |ms: &[u32], rows: usize| -> String {
            let mut latency = Histogram::default();
            ms.iter().for_each(|ms| latency.add(ms * 1000));
            view::candle_cells(&latency, 20., view::Heights::to(40.), rows)
                .iter()
                .collect()
        };
        assert_eq!(cells(&[60], 8), "    ┃┃┃▲");
        assert_eq!(cells(&[60, 88], 8), "    ┃┃┃▲");
        assert_eq!(cells(&[60], 2), "┃▲");
        for rows in 1..=8 {
            for ms in 1..100 {
                let cells = cells(&[ms], rows);
                assert!(
                    cells.contains(['┃', '╻', '╹', '▮']),
                    "{ms} ms, {rows} rows: {cells}"
                );
            }
        }
    }

    #[test]
    fn shows_the_blanking_only_if_niri_tells_it() {
        let recording = Simulation::default().run(&story("smooth"));
        let text = panel(&play(&recording));
        assert!(
            text.contains("└─ monitor blanking           0.10"),
            "{text}"
        );
        let old = panel(&play(&recording.replace("\"blank_us\":100,", "")));
        assert!(
            old.contains("└─ safety margin ") && !old.contains("blanking"),
            "{old}"
        );
    }

    #[test]
    fn tells_who_made_a_refresh_longer() {
        let recording = Simulation::default().run(&story("smooth"));
        let recording = recording.replace("\"vrr\":false", "\"vrr\":true");
        let even = play(&recording);
        assert_eq!(even.summary.stretched, [0; STEPS]);
        assert!(!panel(&even).contains("  VRR  "));
        let frame = even.frames[2000];
        // How much later niri got it, started, was done and showed it.
        let late = |by: [u64; 4]| {
            let at = |step: usize| frame.shown - u64::from(frame.starts[step]);
            let times = [at(NIRI), at(RENDERS), at(WAITS_FOR_SCREEN), frame.shown];
            let line = |by: [u64; 4]| {
                let [ready, started, queued, shown] = std::array::from_fn(|i| times[i] + by[i]);
                format!(
                    "\"ready_us\":{ready},\"started_us\":{started},\"queued_us\":{queued},\"shown_us\":{shown},"
                )
            };
            assert_eq!(
                recording.matches(&line([0; 4])).count(),
                1,
                "{}",
                line([0; 4])
            );
            let osu = |by: u64| format!("\"shown\":{},", (frame.shown + by) * 1000);
            assert!(recording.contains(&osu(0)));
            let recording = recording.replace(&line([0; 4]), &line(by));
            let session = play(&recording.replace(&osu(0), &osu(by[3])));
            let shown = frame.shown + by[3];
            let frame = *session
                .frames
                .iter()
                .find(|frame| frame.shown == shown)
                .unwrap();
            (frame, session.summary.stretched, panel(&session))
        };
        let step = |frame: &Frame| frame.stretched.map(|stretched| stretched.step);
        // In the simulation, niri is done 1 ms before the refresh.
        let (before, count, text) = late([2000, 2000, 2000, 1000]);
        assert!(step(&before).unwrap() < NIRI, "{before:?}");
        assert_eq!(before.margin(), 0.);
        assert_eq!(count[NIRI..].iter().sum::<u32>(), 0);
        assert!(
            text.contains(
                "1 refresh stretched by 0.50 ms or more, up to 1.00 ms. Late: 1 before niri"
            ),
            "{text}"
        );
        let (started, _, text) = late([0, 2000, 2000, 1000]);
        assert_eq!((step(&started), started.margin()), (Some(NIRI), 0.));
        assert!(text.contains("Late: 1 in niri"), "{text}");
        let (rendered, _, _) = late([0, 0, 2000, 1000]);
        assert_eq!((step(&rendered), rendered.margin()), (Some(RENDERS), 0.));
        // niri was in time, so its margin is as long as always.
        let (after, _, text) = late([0, 0, 0, 1000]);
        assert_eq!(step(&after), Some(WAITS_FOR_SCREEN));
        assert!((after.margin() - frame.margin()).abs() < 0.01);
        assert!(text.contains("Late: 1 after niri"), "{text}");
    }

    #[test]
    fn an_even_session_has_no_outliers() {
        let of = |all: &[u32]| {
            let mut histogram = Histogram::default();
            all.iter().for_each(|us| histogram.add(*us));
            histogram.above(histogram.fence())
        };
        let even: Vec<u32> = (0..1000).map(|i| 2000 + i % 100 * 5).collect();
        assert_eq!(of(&even), 0);
        assert_eq!(of(&[5000; 1000]), 0);
        // A freeze does not hide the smaller ones.
        let slow = [3500, 3600, 88_000];
        assert_eq!(of(&[&even[..], &slow].concat()), 3);
    }

    #[test]
    fn compares_only_the_same_sound_buffer() {
        let mut session = Session::default();
        let mut add = |second: u64, buffer, left, average| {
            let sound = SoundBuffer {
                rate: 48_000,
                period: buffer / 2,
                buffer,
                reads_ahead: 32,
                left,
                average,
                ..SoundBuffer::default()
            };
            session.add_sound(second * 1_000_000, &sound);
        };
        add(1, 64, 10, None);
        add(2, 192, 96, Some(144.));
        add(3, 192, 48, Some(96.));
        add(4, 192, 24, None);
        let sound = session.sound().unwrap();
        let levels = sound.levels().unwrap();
        assert_eq!(levels.seconds, 3);
        assert_eq!((levels.average, levels.usual_low), (Some(2.5), 1.));
        assert_eq!((levels.lowest, sound.left), (0.5, 0.5));
        let lowest = |from, to| sound.levels_in(from..to).map(|levels| levels.lowest);
        assert_eq!(lowest(2_000_000, 4_000_000), Some(1.));
        // The next sample tells about the second before it, but not about more.
        assert_eq!(lowest(2_500_000, 2_500_000), Some(1.));
        assert_eq!(lowest(1_000_000, 2_000_000), None);
        assert_eq!(lowest(4_500_000, 4_500_000), None);
    }

    #[test]
    fn shows_the_menus_before_the_first_map() {
        let session = play(&Simulation::default().run(&[Story::Menu; 6]));
        assert_eq!(session.summary.frames, 0);
        assert!(session.has_frames() && session.full());
        let draw = |selection, zoomed| {
            let view = view::View {
                session: &session,
                selection,
                zoomed,
                scroll: 0,
                zoom: view::Zoom::default(),
                fitted: false,
                help: None,
                details: true,
                doctor: None,
                live: false,
                interactive: true,
                last_latency: None,
                width: 200,
                height: 100,
            };
            let lines = view.draw();
            let lines: Vec<_> = lines.iter().map(|line| line.render(200, false)).collect();
            lines.join("\n")
        };
        let whole = draw(None, false);
        for text in [
            "Waiting for a map",
            "xrun risk │",
            "Settings",
            "pick a column",
        ] {
            assert!(whole.contains(text), "{text}:\n{whole}");
        }
        assert!(!whole.contains("SMOOTH"), "{whole}");
        let candles = view::Candles::new(&session, 100);
        let frame = candles.frames(&session, 2, None)[0];
        let second = candles.list[2].first;
        let selection = Some(view::Selection { second, frame });
        assert!(draw(selection, false).contains("outside of maps: not counted"));
        assert!(draw(selection, true).contains("Esc back to the column"));
    }

    #[test]
    fn a_constant_problem_is_not_the_usual() {
        let session = play(&Simulation::default().run(&story("overloaded")));
        let found = causes(&session);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].0, Cause::Gpu);
        let share = session.summary.lost as f32 / session.summary.refreshes as f32;
        assert!(share > 0.45, "{share}");
    }

    #[test]
    fn half_the_rate_is_even_for_a_limited_game() {
        let simulation = Simulation {
            app: "game",
            half_rate: true,
            log: false,
            ..Simulation::default()
        };
        let mut session = Session::new(Some("game".to_owned()));
        for line in simulation.run(&story("smooth")).lines() {
            session.add(input::parse(line).unwrap().unwrap());
        }
        session.finish();
        assert_eq!(session.summary.lost, 0);
        assert_eq!(session.seconds[5].usual, 2);
    }

    #[test]
    fn without_the_log_the_game_is_slow() {
        let simulation = Simulation {
            log: false,
            ..Simulation::default()
        };
        let session =
            play(&simulation.run(&[Story::Good, Story::Good, Story::Good, Story::SlowGpu]));
        assert!(!session.full());
        assert_eq!(causes(&session)[0].0, Cause::Game);
    }

    fn panel(session: &Session) -> String {
        let lines = panel_lines(session);
        let lines: Vec<_> = lines.iter().map(|line| line.render(200, false)).collect();
        lines.join("\n")
    }

    /// Not the report, which has no line for the picture.
    fn main_screen(session: &Session) -> String {
        let view = view::View {
            details: false,
            ..view(session)
        };
        let lines = view.draw();
        let lines = lines.iter().map(|line| line.render(200, false));
        lines.collect::<Vec<_>>().join("\n")
    }

    /// The line of a setting.
    fn setting(session: &Session, name: &str) -> Option<String> {
        let start = format!("├─ {name:<11}");
        let text = panel(session);
        let mut lines = text.lines();
        lines.find_map(|line| Some(line.trim().strip_prefix(&start)?.to_owned()))
    }

    fn is_tip(session: &Session, name: &str) -> bool {
        setting(session, name).unwrap().starts_with("💡")
    }

    fn panel_lines(session: &Session) -> Vec<text::Line> {
        view(session).draw()
    }

    fn view(session: &Session) -> view::View<'_> {
        view::View {
            session,
            selection: None,
            zoomed: false,
            scroll: 0,
            zoom: view::Zoom::default(),
            fitted: false,
            help: None,
            details: true,
            doctor: None,
            live: false,
            interactive: false,
            last_latency: None,
            width: 200,
            height: 100,
        }
    }

    /// The same recording as if there was no niri. osu! tells the refresh if it is given.
    fn without_niri(recording: &str, refresh: Option<u64>) -> String {
        let mut lines = String::new();
        for line in recording.lines() {
            if let Ok(Some(Input::Niri(outputs))) = input::parse(line) {
                let niri = outputs.values().next().unwrap();
                let game = Game {
                    monotonic_us: niri.monotonic_us,
                    unix_us: niri.unix_us,
                    pid: Some(1),
                    stable: false,
                    desktop: "KDE".to_owned(),
                    x11: false,
                };
                lines += &(game.to_line() + "\n");
                continue;
            }
            let refresh = refresh.map(|refresh| format!("\"refresh\":{refresh},\"frames\""));
            let refresh = refresh.unwrap_or("\"frames\"".to_owned());
            lines += &(line.replacen("\"frames\"", &refresh, 1) + "\n");
        }
        lines
    }

    #[test]
    fn the_doctor_page_starts_with_the_facts() {
        let checks = r#"[{"section":"","status":"fact","name":"CPU","detail":"AMD, 32 threads","hint":""},{"section":"","status":"fact","name":"Game","detail":"lazer [+log]","hint":""},{"section":"System","status":"ok","name":"Kernel","detail":"7.3.8","hint":""}]"#;
        let session = play(checks);
        let lines = view(&session).doctor_lines();
        let lines: Vec<_> = lines.iter().map(|line| line.render(200, false)).collect();
        let expected = [
            "  CPU       AMD, 32 threads",
            "  Game      lazer [+log]",
            "",
            "  System",
            "  ok    Kernel: 7.3.8",
        ];
        let lines: Vec<_> = lines.iter().map(|line| line.trim_end()).collect();
        assert_eq!(lines, expected);
    }

    #[test]
    fn the_doctor_page_colors_the_marks_of_details() {
        let checks = r#"[{"section":"System","status":"ok","name":"USB input","detail":"2 devices\n✓ Keyboard: no hub\n! Mouse: behind a hub\nplain text","hint":""}]"#;
        let session = play(checks);
        let lines = view(&session).doctor_lines();
        let color_of = |mark: char| {
            let cells = lines.iter().flat_map(|line| line.cells());
            cells.into_iter().find(|(c, _)| *c == mark).unwrap().1.color
        };
        assert_eq!(color_of('✓'), Some(text::Color::Good));
        assert_eq!(color_of('!'), Some(text::Color::Warn));
        assert_eq!(color_of('K'), None);
        assert_eq!(color_of('p'), None);
    }

    #[test]
    fn shows_which_steps_are_unknown() {
        let recording = Simulation::default().run(&story("smooth"));
        // The official lazer, in the patched niri.
        let official: Vec<_> = recording
            .lines()
            .filter(|line| !line.contains("\"presses\"") && !line.contains("\"version\""))
            .collect();
        let official = official.join("\n");
        let text = panel(&play(&official));
        // Without the spaces of the columns.
        let short = text.split(' ').filter(|word| !word.is_empty());
        let short = short.collect::<Vec<_>>().join(" ");
        for wanted in [
            "picture latency ?",
            "├─ waits for next frame ?",
            "├─ lazer ? unknown: requires patched lazer with +log",
            "│ └─ GPU draws ?",
            "├─ on the way to niri ?",
            "└─ niri (compositor) ",
            "├─ VSync wait ",
            "├─ safety margin ",
            "└─ monitor blanking ",
        ] {
            assert!(short.contains(wanted), "{wanted}:\n{text}");
        }
        assert!(!text.contains("steps    💡"), "{text}");
        let stable = panel(&play(&official.replace("\"osu!\"", "\"osu!.exe\"")));
        assert!(stable.contains("unknown: only lazer can tell"), "{stable}");

        // Lazer with the log, on another desktop and in the patched niri.
        let text = panel(&play(&without_niri(&recording, None)));
        let wanted = "   ├─ reaches compositor         ?   unknown: requires patched niri";
        assert!(text.contains(wanted), "{text}");
        assert!(!text.contains("requires patched lazer"), "{text}");
        assert!(!panel(&play(&recording)).contains("unknown: "));
    }

    #[test]
    fn takes_the_frames_from_the_log_without_niri() {
        for seconds in ["mixed", "smooth", "freeze", "overloaded"] {
            let recording = Simulation::default().run(&story(seconds));
            let with = play(&recording);
            for refresh in [None, Some(5_556_000)] {
                let session = play(&without_niri(&recording, refresh));
                assert!(session.full(), "{seconds}");
                assert_eq!(session.summary.frames, with.summary.frames, "{seconds}");
                assert_eq!(session.outside.frames, with.outside.frames, "{seconds}");
                assert_eq!(session.output.guessed, refresh.is_none());
                if seconds == "smooth" {
                    let text = panel(&session);
                    assert_eq!(
                        text.contains("├─ compositor VSync"),
                        refresh.is_some(),
                        "{text}"
                    );
                }
                if seconds == "overloaded" && refresh.is_none() {
                    // Each frame stays for two refreshes, which looks like half the refresh rate.
                    assert!(panel(&session).contains("about 90 Hz, a guess"));
                    continue;
                }
                assert_eq!(session.summary.lost, with.summary.lost, "{seconds}");
                assert!(session.output.refresh_us.abs_diff(5556) < 60, "{seconds}");
                assert_eq!(session.rates.len(), 1, "{seconds}");
                let latency = |session: &Session| session.median_latency().unwrap();
                assert!((latency(&session) - latency(&with)).abs() < 0.01);

                // Only niri can tell what it did, so all of that is the desktop or the display.
                let of = |session: &Session, wanted: &[Cause]| {
                    let causes = causes(session).into_iter();
                    let causes = causes.filter(|(cause, ..)| wanted.contains(cause));
                    causes.map(|(_, count, _)| count).sum::<u32>()
                };
                let late = [Cause::Niri, Cause::Display];
                assert_eq!(of(&session, &late), of(&with, &late), "{seconds}");
                assert_eq!(of(&session, &[Cause::Niri]), 0);
                for cause in [Cause::Gpu, Cause::Cpu, Cause::Freeze, Cause::Unknown] {
                    assert_eq!(of(&session, &[cause]), of(&with, &[cause]), "{seconds}");
                }

                let text = panel(&session);
                assert!(text.contains("waits until shown"), "{text}");
                assert!(text.contains("KDE does not tell"), "{text}");
                for niri in ["composited", "scanout", "niri ", "max-render-time"] {
                    let text = text.replace("only the patched niri does", "");
                    let text = text.replace("requires patched niri", "");
                    assert!(!text.contains(niri), "{niri}:\n{text}");
                }
            }
        }
    }

    #[test]
    fn a_better_guess_of_the_refresh_is_no_new_mode() {
        // First at half the rate, and later at the full one.
        let seconds = [vec![Story::Overloaded; 14], vec![Story::Good; 4]].concat();
        let recording = Simulation::default().run(&seconds);
        for refresh in [None, Some(0)] {
            let session = play(&without_niri(&recording, refresh));
            assert!(session.output.guessed);
            assert!(session.rates.len() > 1, "{:?}", session.rates);
            let text = panel(&session);
            // One line for all columns.
            assert!(text.contains("  4 refreshes\n"), "{text}");
            assert!(!text.contains("refresh at"), "{text}");
        }
    }

    #[test]
    fn a_hidden_window_is_no_stutter() {
        let line = |time: u64, frames: &[(u64, u64)]| {
            let frames: Vec<_> = frames
                .iter()
                .map(|(ready, shown)| {
                    let update = ready - 2000;
                    format!(
                        r#"{{"update":{update}000,"update_end":{update}000,"draw":{update}000,"swap":{ready}000,"gpu":{ready}000,"shown":{shown}000}}"#
                    )
                })
                .collect();
            format!(
                "{{\"time\":{time}000,\"made\":60,\"refresh\":16667000,\"frames\":[{}],\"presses\":[]}}\n",
                frames.join(",")
            )
        };
        let mut lines = Game {
            pid: Some(1),
            ..Game::default()
        }
        .to_line();
        lines.push('\n');
        let mut shown = SECOND;
        for second in 1..12 {
            let mut frames = Vec::new();
            while shown < (second + 1) * SECOND {
                frames.push((shown - 3000, shown));
                shown += 16_667;
            }
            if second == 6 {
                // The last frame waits for the window.
                shown += 700_000;
                frames.push((shown - 703_000, shown));
                shown += 16_667;
            }
            lines += &line((second + 1) * SECOND, &frames);
        }
        let session = play(&lines);
        assert_eq!(session.summary.lost, 0);
        assert!(session.summary.frames > 500);
    }

    #[test]
    fn shows_the_sound_without_any_frames() {
        let recording = Simulation::default().run(&story("smooth"));
        let stock = without_niri(&without_late_and_states(&recording), None);
        let stock: Vec<&str> = stock
            .lines()
            .filter(|line| !line.contains("\"presses\"") && !line.contains("\"version\""))
            .collect();
        let stock = stock.join("\n");
        let session = play(&stock);
        assert!(session.focused && session.has_played() && !session.has_frames());
        assert!(session.sound_report().is_some());
        let text = panel(&session);
        for wanted in ["the official lazer does not tell", "sound ", "clocks "] {
            assert!(text.contains(wanted), "{wanted}:\n{text}");
        }

        let text = panel(&play(&stock.replace("\"stable\":false", "\"stable\":true")));
        for wanted in ["stable does not tell", "sound ", "clocks "] {
            assert!(text.contains(wanted), "{wanted}:\n{text}");
        }
        assert!(!text.contains("official lazer"), "{text}");

        // With a log, but on X11 or without JIT VSync.
        let header = r#"{"version":1,"pid":7,"unit":"ns","monotonic":1,"unix":2}"#;
        let text = panel(&play(&format!("{header}\n{stock}")));
        assert!(text.contains("must run on Wayland with OpenGL"), "{text}");
        assert!(!text.contains("Frame log on"), "{text}");
    }

    /// The panel for a session where niri does not draw late, so that all frames wait for a refresh more.
    fn panel_without_late_drawing(simulation: &Simulation, output: &str) -> String {
        let recording = simulation.run(&story("freeze"));
        let mut lines = String::new();
        for line in recording.lines() {
            let mut line = line.replace("\"adaptive\":true", "\"adaptive\":false");
            line = line.replace("\"budget_us\":1120", output);
            lines += &(line + "\n");
        }
        let mut session = play(&lines);
        session.spread = Spread::default();
        let mut frames: Vec<Frame> = session.frames.iter().copied().collect();
        for frame in &mut frames {
            for start in &mut frame.starts {
                *start += session.output.refresh_us - 100;
            }
        }
        for frame in &frames {
            session.spread.add(frame);
        }
        panel(&session)
    }

    #[test]
    fn tells_that_niri_draws_too_early() {
        for log in [true, false] {
            let simulation = Simulation {
                log,
                ..Simulation::default()
            };
            let off = panel_without_late_drawing(&simulation, "\"budget_us\":null");
            for text in [
                "of them are a finished frame waiting for the screen",
                "set max-render-time \"adaptive\"",
                "💡 max-render-time is off",
            ] {
                assert!(off.contains(text), "{text}:\n{off}");
            }
            assert!(!off.contains("headroom"), "{off}");
            // Only the patched osu! tells when it is in a map, but niri knows each frame rate.
            assert_eq!(off.contains("Includes menus and loading"), !log, "{off}");
            assert_eq!(off.contains("typically "), !log, "{off}");

            let fixed = panel_without_late_drawing(&simulation, "\"budget_us\":3000");
            assert!(fixed.contains("fixed, starts 3.00 ms"), "{fixed}");
            assert!(!fixed.contains("max-render-time"), "{fixed}");
        }
    }

    #[test]
    fn breaks_are_no_stutter() {
        let mut seconds = vec![Story::Good; 10];
        seconds[4] = Story::Away;
        seconds[5] = Story::Away;
        // Right after the break, so it is counted apart.
        seconds[6] = Story::Freeze;
        let session = play(&Simulation::default().run(&seconds));
        assert_eq!(session.summary.lost, 0);
        assert_eq!(session.summary.lost_after_break, 23);
        assert_eq!(session.seconds.len(), 8);
        assert_eq!(session.missing, 0);
    }

    #[test]
    fn counts_missing_frames() {
        let recording = Simulation::default().run(&story("smooth"));
        // Loses a line of niri, which is not a freeze.
        let mut niri_lines = 0;
        let lines: Vec<&str> = recording
            .lines()
            .filter(|line| {
                niri_lines += u32::from(line.starts_with("{\"HDMI"));
                !(line.starts_with("{\"HDMI") && niri_lines == 20)
            })
            .collect();
        let session = play(&lines.join("\n"));
        assert_eq!(session.missing, 180);
        assert_eq!(session.summary.lost, 0);
    }

    #[test]
    fn old_seconds_keep_their_notable_frames() {
        let mut seconds = vec![Story::Good; 10];
        seconds[4] = Story::SlowGpu;
        let mut session = play(&Simulation::default().run(&seconds));
        let first = session.seconds[0].time;
        let frames = |session: &Session, from: u64| view::frames_of(session, first + from, 2);
        assert_eq!(frames(&session, 0).len(), 359);

        // As when the session gets too long, up to the middle of second 6.
        session.frames.drain(..1100);
        assert_eq!(frames(&session, 0).len(), 2);
        let late = frames(&session, 4);
        assert!((MAX_NOTABLE..=MAX_NOTABLE + 2).contains(&late.len()));
        assert!(late.iter().any(|frame| frame.lost > 0));
        assert_eq!(frames(&session, 8).len(), 360);
    }

    #[test]
    fn a_log_from_before_a_reboot_hides_nothing() {
        let recording = Simulation::default().run(&story("smooth"));
        let old = r#"{"time":9000000000000000,"made":0,"discarded":0,"dropped":0,"frames":[],"late":[],"presses":[],"states":[{"since":9000000000000000,"state":"menu"}],"sounds":[]}"#;
        let session = play(&format!("{old}\n{recording}"));
        assert_eq!(session.seconds.len(), play(&recording).seconds.len());
        assert!(!session.seconds.is_empty());
    }

    /// Twelve good seconds of a game which goes from one output to the other and back.
    fn play_on_two_outputs(names: [&str; 2], refreshes: [u64; 2]) -> (Session, usize) {
        const START: u64 = 1000 * SECOND;
        let first = START + 4 * SECOND + SECOND / 2;
        let second = START + 8 * SECOND + SECOND / 2;
        // Which output shows the game at this time.
        let at = |time: u64| usize::from((first..second).contains(&time));
        let runs = refreshes.map(|refresh_us| {
            let simulation = Simulation {
                refresh_us,
                ..Simulation::default()
            };
            let recording = simulation.run(&[Story::Good; 12]);
            let lines = recording.lines().map(|line| input::parse(line).unwrap());
            lines.map(Option::unwrap).collect::<Vec<_>>()
        });
        let [a, b] = runs;
        let mut shown = 0;
        let mut session = Session::default();
        for (a, b) in a.into_iter().zip(b) {
            session.add(match (a, b) {
                (Input::Niri(mut a), Input::Niri(mut b)) if names[0] == names[1] => {
                    // One output with a new mode. niri tells only the refresh of now.
                    let (_, mut a) = a.pop_first().unwrap();
                    let (_, mut b) = b.pop_first().unwrap();
                    a.recent_frames.retain(|frame| at(frame.shown_us) == 0);
                    b.recent_frames.retain(|frame| at(frame.shown_us) == 1);
                    if at(a.monotonic_us) == 1 {
                        a.refresh_interval_us = b.refresh_interval_us;
                    }
                    a.recent_frames.append(&mut b.recent_frames);
                    a.recent_frames.sort_by_key(|frame| frame.shown_us);
                    for frame in &mut a.recent_frames {
                        shown += 1;
                        frame.number = shown as u64;
                    }
                    Input::Niri(BTreeMap::from([(names[0].to_owned(), a)]))
                }
                (Input::Niri(a), Input::Niri(b)) => {
                    let outputs = [a, b].into_iter().enumerate().map(|(i, mut outputs)| {
                        let (_, mut output) = outputs.pop_first().unwrap();
                        output.recent_frames.retain(|frame| at(frame.shown_us) == i);
                        // niri counts the frames of each output.
                        for frame in output.recent_frames.iter_mut() {
                            if i == 0 && frame.shown_us >= second {
                                frame.number -= (second - first) / refreshes[0];
                            }
                        }
                        shown += output.recent_frames.len();
                        (names[i].to_owned(), output)
                    });
                    Input::Niri(outputs.collect())
                }
                (Input::Osu(mut a), Input::Osu(b)) => {
                    let on = |frame: &OsuFrame| at(frame.shown.unwrap() / 1000);
                    a.frames.retain(|frame| on(frame) == 0);
                    a.frames
                        .extend(b.frames.iter().filter(|frame| on(frame) == 1));
                    Input::Osu(a)
                }
                (a, _) => a,
            });
        }
        session.finish();
        (session, shown)
    }

    #[test]
    fn follows_the_game_to_another_output() {
        for names in [["DP-1", "DP-2"], ["DP-2", "DP-1"]] {
            for refreshes in [[5556, 16667], [16667, 5556], [6944, 6060]] {
                let (session, shown) = play_on_two_outputs(names, refreshes);
                let about = format!("{names:?} {refreshes:?}");
                assert_eq!(session.summary.frames as usize, shown, "{about}");
                assert_eq!(session.output.name, names[0], "{about}");
                let lost = (session.summary.lost, session.summary.lost_after_break);
                assert_eq!(lost, (0, 0), "{about}");
                assert!(session.missing <= 1, "{about}: {}", session.missing);
                let rates: Vec<u64> = session.rates.keys().map(|rate| (*rate).into()).collect();
                let mut both = refreshes.to_vec();
                both.sort_unstable();
                assert_eq!(rates, both, "{about}");
            }
        }
    }

    #[test]
    fn follows_a_new_mode_of_the_output() {
        for refreshes in [[5556, 16667], [16667, 5556], [22237, 16667], [16667, 22237]] {
            let (session, shown) = play_on_two_outputs(["DP-1", "DP-1"], refreshes);
            let about = format!("{refreshes:?} {:?}", session.rates);
            assert_eq!(session.summary.frames as usize, shown, "{about}");
            let lost = (session.summary.lost, session.summary.lost_after_break);
            assert_eq!(lost, (0, 0), "{about}");
            assert_eq!(session.rates.len(), 2, "{about}");
        }
    }

    #[test]
    fn draws_one_refresh_at_its_height_for_each_mode() {
        // 45 Hz, then 60 Hz from 4.5 to 8.5 s, then 45 Hz again.
        let (session, _) = play_on_two_outputs(["DP-1", "DP-1"], [22237, 16667]);
        let text = panel(&session);
        let row = |label: &str| {
            let line = text.lines().find(|line| line.contains(label));
            let line = line.unwrap_or_else(|| panic!("no {label}:\n{text}"));
            let (_, cells) = line.split_once('┤').unwrap();
            cells.chars().take(12).collect::<String>()
        };
        let (slow, fast) = (row("one refresh at 45 Hz"), row("one refresh at 60 Hz"));
        let dashes = |cells: &str| -> Vec<usize> {
            let cells = cells.chars().enumerate();
            cells.filter(|(_, c)| *c == '┄').map(|(i, _)| i).collect()
        };
        assert_eq!(dashes(&slow), [0, 1, 2, 3, 8, 9, 10, 11], "{text}");
        // The bars are as high as this line, so they can cover it.
        assert!(dashes(&fast).iter().all(|i| (4..8).contains(i)), "{text}");
        assert!(
            text.contains("22.2 ms ┤") && text.contains("16.7 ms ┤"),
            "{text}"
        );
        let one = panel(&play(&Simulation::default().run(&story("smooth"))));
        assert!(one.contains("  one refresh\n"), "{one}");
    }

    #[test]
    fn the_other_output_changes_nothing() {
        let recording = Simulation::default().run(&story("mixed"));
        let alone = play(&recording);
        let mut session = Session::default();
        for line in recording.lines() {
            let mut line = input::parse(line).unwrap().unwrap();
            if let Input::Niri(outputs) = &mut line {
                let mut other = outputs["HDMI-A-2"].clone();
                other.refresh_interval_us = Some(16_667);
                for frame in &mut other.recent_frames {
                    (frame.window_id, frame.ready_us) = (None, None);
                }
                outputs.insert("DP-1".to_owned(), other.clone());
                outputs.insert("HDMI-A-3".to_owned(), other);
            }
            session.add(line);
        }
        session.finish();
        assert_eq!(session.output.name, "HDMI-A-2");
        assert_eq!(session.summary.frames, alone.summary.frames);
        assert_eq!(causes(&session), causes(&alone));
        assert_eq!((session.missing, session.rates.len()), (0, 1));
    }

    #[test]
    fn a_new_window_starts_again() {
        let first = Simulation::default().run(&story("smooth"));
        let second = first.replace("\"window_id\":1,", "\"window_id\":9,");
        let second = second.replace("{\"id\":1,", "{\"id\":9,");
        // Three minutes later, without a log.
        let mut session = Session::default();
        for line in first.lines() {
            session.add(input::parse(line).unwrap().unwrap());
        }
        for line in second.lines() {
            let Some(mut later) = input::parse(line).unwrap() else {
                continue;
            };
            if matches!(later, Input::Osu(_) | Input::OsuHeader) {
                continue;
            }
            if let Input::Niri(outputs) = &mut later {
                for output in outputs.values_mut() {
                    output.monotonic_us += 180 * SECOND;
                    for frame in &mut output.recent_frames {
                        frame.shown_us += 180 * SECOND;
                        frame.started_us += 180 * SECOND;
                        frame.queued_us += 180 * SECOND;
                        frame.ready_us = frame.ready_us.map(|ready| ready + 180 * SECOND);
                    }
                }
            }
            session.add(later);
        }
        session.finish();
        assert_eq!((session.seconds.len(), session.outside.frames), (60, 0));
        let ended = session.ended.unwrap();
        assert_eq!(ended.seconds.len(), 60);
        assert!(ended.full());
    }
}
