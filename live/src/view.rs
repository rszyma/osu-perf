//! Draws the panel.

use std::cmp::Ordering;
use std::collections::BTreeMap;

use crate::input::{BassWrites, Check, Clocks, Game, SoundBuffer};
use crate::session::{
    Apart, BLANKING, Cause, CauseSummary, DRAWS, Frame, GPU, Held, Histogram, KeyPress, LateReason,
    NIRI, RENDERS, STEPS, STRETCHED, Second, Session, SoundLevels, Spread, Summary, TO_NIRI,
    UPDATES, WAITS_FOR_NIRI, WAITS_FOR_SCREEN, WAITS_FOR_UPDATE, Why, at_least, is_above,
};
use crate::text::{self, BLOCK, BOLD, Color, DIM, Line, PLAIN, Style, color};

/// Where the charts start.
const LEFT: usize = 14;
/// The labels to the right of the strips.
const LABELS: usize = 66;
const ROWS: usize = 8;
const WATERFALL: usize = 24;
/// How many columns the steps of all frames have at most.
const SUMMARY: usize = 50;
/// Where the bars of the audio buffer start: right after their numbers.
const BUFFER_LEFT: usize = 34;
/// The most columns of a chart. With more, it is hard to see at a glance.
const WIDEST: usize = 120;
/// The fewest columns of the zoomed chart, if the terminal has room for them.
const ZOOM_COLUMNS: usize = 60;

const STEP_NAMES: [&str; STEPS] = [
    "waits for next frame",
    "updates",
    "update waits to draw",
    "CPU prepares",
    "GPU draws",
    "on the way to niri",
    "VSync wait",
    "renders",
    "safety margin",
    "monitor blanking",
];
/// All steps after the GPU, if no niri tells them apart.
const AFTER_GPU: &str = "waits until shown";
/// The first steps of a key press, which only the patched niri tells.
const PRESS_TO_OSU: [&str; 2] = ["waits for niri", "waits for input thread"];
/// The first step if each refresh shows a new frame. That is the same with and without VSync in lazer.
const COMPOSITOR_VSYNC: &str = "compositor VSync";
/// What `AFTER_GPU` is made of, on any compositor.
const COMPOSITOR_STEPS: [&str; STEPS - TO_NIRI] = [
    "reaches compositor",
    "VSync wait",
    "compositor renders",
    "safety margin",
    "monitor blanking",
];
const IS_WORK: [bool; STEPS] = [
    false, true, false, true, true, false, false, true, false, false,
];

const CPU_TIP: &str =
    "echo performance | sudo tee /sys/devices/system/cpu/cpu*/cpufreq/scaling_governor";
const GPU_TIP: &str =
    "echo high | sudo tee /sys/class/drm/card*/device/power_dpm_force_performance_level";

#[derive(Debug, Clone, Copy)]
pub struct Selection {
    /// A second of the selected candle.
    pub second: u64,
    pub frame: Frame,
}

/// How much time a column has. The default is the whole session, or a frame in each column.
#[derive(Debug, Clone, Copy, Default)]
pub struct Zoom {
    /// The seconds of a column, if the chart is only a part of the session.
    pub seconds: Option<u64>,
    /// A column in the chart of the frames has the time of `unit`, times 2 to the power of this.
    pub doubled: u32,
    /// The column of the selection before the zoom.
    pub at: Option<usize>,
    /// How many levels closer than that it is.
    pub steps: u32,
}

impl Zoom {
    /// About the time of a frame, in microseconds: a refresh, or less with tearing.
    pub fn unit(session: &Session) -> u32 {
        let refresh = session.output.refresh_us.max(1);
        let gap = session.main_spread().gaps.quantile(0.5);
        match gap.filter(|gap| *gap > 0. && session.summary.is_tearing()) {
            Some(gap) => {
                let frames = (refresh as f32 / (gap * 1000.)).max(1.) as u32;
                refresh >> frames.ilog2()
            }
            None => refresh,
        }
    }

    /// The time of a column in the chart of the frames, in microseconds.
    pub fn column_us(&self, session: &Session) -> u64 {
        u64::from(Self::unit(session)) << self.doubled
    }

    fn place(&self, columns: usize) -> usize {
        let mut at = self.at.unwrap_or(columns * 7 / 10);
        // Near the border, it goes half of the way to the middle with each level.
        if self.at.is_some() && !(columns * 3 / 10..=columns * 7 / 10).contains(&at) {
            let middle = columns as f32 / 2.;
            let rest = (at as f32 - middle) / f32::powi(2., self.steps.min(16) as i32);
            at = (middle + rest).round() as usize;
        }
        // With something to see on both sides.
        at.clamp(columns / 10, columns * 9 / 10)
    }

    /// The number of a column in the chart of the frames. It does not depend on the selection, so
    /// that the same frames stay together.
    pub fn bin(&self, session: &Session, time: u64) -> u64 {
        time / self.column_us(session)
    }

    /// The largest `doubled`, before a column has a second.
    pub fn most_doubled(session: &Session) -> u32 {
        (750_000 / Self::unit(session).max(1)).max(1).ilog2()
    }
}

/// What the columns of the chart of the frames show.
struct Columns {
    frames: Vec<Vec<Frame>>,
    /// The refreshes which had to show the frame before them again.
    late: Vec<bool>,
    /// When each column starts, in microseconds.
    starts: Vec<i64>,
}

impl Columns {
    /// One column for each frame, and one for each refresh without a new frame. The distance of two
    /// frames does not depend on the selection, so the whole chart moves with it. With tearing, a
    /// refresh has many frames.
    fn of_single_frames(
        session: &Session,
        selected: &Frame,
        center: usize,
        columns: usize,
    ) -> Self {
        let mut this = Self {
            frames: vec![Vec::new(); columns],
            late: vec![false; columns],
            starts: vec![0; columns],
        };
        let refresh_of = |frame: &Frame| u64::from(frame.refresh_us.max(1));
        let distance = |before: &Frame, after: &Frame| {
            let refresh = refresh_of(after);
            let refreshes = (after.shown.saturating_sub(before.shown) + refresh / 2) / refresh;
            refreshes.clamp(1, 2 * columns as u64) as usize
        };
        let frames = &session.frames;
        let start = || frames.partition_point(|frame| frame.shown < selected.shown);
        let index = session.index_of(selected).unwrap_or_else(start);
        // The first frame which can be seen, or the one before the chart, and its column.
        let (mut first, mut column) = (index, center as i64);
        while first > 0 && first < frames.len() && column >= 0 {
            column -= distance(&frames[first - 1], &frames[first]) as i64;
            first -= 1;
        }
        let refresh = i64::from(session.output.refresh_us.max(1));
        let mut start = selected.shown as i64;
        let mut each = refresh;
        // The columns before the first frame and after the last one have only times.
        let mut filled = 0;
        let mut at = 0; // the column of the frame before
        let mut before: Option<&Frame> = None;
        for frame in frames.range(first.min(frames.len())..) {
            if let Some(before) = before {
                column += distance(before, frame) as i64;
            }
            for i in filled..column.clamp(0, columns as i64) {
                this.starts[i as usize] = match before {
                    Some(_) => start + (i - at) * each,
                    None => frame.shown as i64 - (column - i) * refresh,
                };
                // Without a gap, there is a break before the frame, and nothing is known about it.
                this.late[i as usize] = before.is_some() && frame.gap > 0;
            }
            if column >= columns as i64 {
                filled = columns as i64;
                break;
            }
            if column >= 0 {
                this.frames[column as usize].push(*frame);
                this.starts[column as usize] = frame.shown as i64;
            }
            filled = (column + 1).max(0);
            (at, start, each) = (column, frame.shown as i64, refresh_of(frame) as i64);
            before = Some(frame);
        }
        for i in filled..columns as i64 {
            this.starts[i as usize] = start + (i - at) * each;
        }
        this
    }

    /// Several refreshes in each column, which start at multiples of `unit`.
    fn of_refreshes(
        session: &Session,
        selected: i64,
        unit: i64,
        center: usize,
        columns: usize,
    ) -> Self {
        let first = selected.div_euclid(unit) - center as i64;
        let mut this = Self {
            frames: vec![Vec::new(); columns],
            late: vec![false; columns],
            starts: (0..columns as i64).map(|i| (first + i) * unit).collect(),
        };
        let mut filled = 0;
        let from = ((first - 1) * unit).max(0) as u64;
        let start = session.frames.partition_point(|frame| frame.shown < from);
        for frame in session.frames.range(start..) {
            let column = (frame.shown as i64).div_euclid(unit) - first;
            // Without a gap, there is a break before the frame, and nothing is known about it.
            let known = if frame.gap > 0 { filled } else { column };
            for i in known.max(0)..column.min(columns as i64) {
                this.late[i as usize] = true;
            }
            filled = column + 1;
            if column >= columns as i64 {
                break;
            }
            if column >= 0 {
                this.frames[column as usize].push(*frame);
            }
        }
        this
    }
}

/// The frame to look at first.
pub fn worst(session: &Session, frames: &[Frame]) -> Option<Frame> {
    let full = session.full();
    let key = |f: &&Frame| (f.in_map, f.lost, f.full == full, f.latency_us(full));
    frames.iter().max_by_key(key).copied()
}

/// The doctor's results, in place of the panel.
#[derive(Debug, Clone, Copy)]
pub struct DoctorPage {
    /// The first line shown of `View::doctor_lines`.
    pub first: usize,
    pub live: bool,
    pub checking: bool,
}

/// The lines around the results: the title, the keys and an empty line for each.
pub const DOCTOR_FRAME: usize = 4;

pub struct View<'a> {
    pub session: &'a Session,
    pub selection: Option<Selection>,
    /// Whether the chart is the one of the frames.
    pub zoomed: bool,
    pub zoom: Zoom,
    /// Whether the charts only show the heights which the frames in maps have, and not all from 0.
    pub fitted: bool,
    /// The first line of the page with the keys, if it is open.
    pub help: Option<usize>,
    /// Whether the whole session shows all it knows, and not only the summary.
    pub details: bool,
    pub doctor: Option<DoctorPage>,
    /// Whether this is not a recording.
    pub live: bool,
    /// Whether there are keys to press.
    pub interactive: bool,
    /// The typical latency when the user played the last time, in milliseconds.
    /// The first line to show of those which scroll.
    pub scroll: usize,
    pub last_latency: Option<f32>,
    pub width: usize,
    pub height: usize,
}

const LATE_LEGEND: &str = "  ╱ late, tore (good)   ▪ direct (good)   ■ composited (bad)";

/// How the frames of a column got to the screen. Only direct scanout can tear, so each frame is one of
/// three.
#[derive(Clone, Copy, PartialEq)]
enum Scanout {
    Direct,
    Torn,
    TornLate,
    Composited,
}

impl Scanout {
    /// None without frames. Composited is bad, so a single such frame is enough for the mark.
    /// With Adaptive VSync, the same goes for a late frame which tore.
    fn of(frames: u32, composited: u32, torn: u32, tore_late: u32) -> Option<Self> {
        match (frames, composited) {
            (0, _) => None,
            (_, 0) if tore_late > 0 => Some(Self::TornLate),
            (_, 0) if torn * 2 > frames => Some(Self::Torn),
            (_, 0) => Some(Self::Direct),
            _ => Some(Self::Composited),
        }
    }

    /// A line, the same line in pieces, and a block on it, which also differ without colors.
    fn look(self) -> (char, Style) {
        match self {
            Self::Direct => ('▪', DIM),
            Self::Torn | Self::TornLate => ('╱', color(Color::Osu)),
            Self::Composited => ('■', color(Color::Warn)),
        }
    }
}

/// Some seconds in one column.
#[derive(Default)]
pub struct Candle {
    pub first: u64,
    /// Whether it has no frame of a map, only what came before or after.
    pub outside: bool,
    latency: Histogram,
    frames: u32,
    /// Of its last frame, or of the column before it, in microseconds.
    refresh_us: u32,
    composited: u32,
    torn: u32,
    tore_late: u32,
    /// The highest one, see the function.
    xrun_risk: Option<f32>,
    /// How often the sound cut out.
    cut_outs: u32,
    stutters: u32,
    longest_stay: u16,
    only_after_break: bool,
    lost: [u32; Cause::ALL.len()],
    /// The same of its menus, if it also has a part of a map. They are not in the numbers above.
    menu_stay: u16,
    menu_lost: [u32; Cause::ALL.len()],
}

/// The seconds of a session in columns.
pub struct Candles {
    pub list: Vec<Candle>,
    pub seconds: u64,
}

impl Candles {
    pub const SECONDS: [u64; 16] = [
        1, 2, 3, 5, 10, 15, 20, 30, 60, 120, 180, 300, 600, 900, 1800, 3600,
    ];

    /// The whole session.
    pub fn new(session: &Session, columns: usize) -> Self {
        let span = session.span().map_or(1, |(first, last)| last - first + 1);
        let fits = |seconds: &u64| span.div_ceil(*seconds) <= columns as u64;
        let seconds = Self::SECONDS.into_iter().find(fits);
        let seconds = seconds.unwrap_or(span.div_ceil(columns as u64));
        Self::part(session, seconds, 0, usize::MAX)
    }

    /// The chart as it is on the screen.
    pub fn shown(session: &Session, width: usize, zoom: Zoom, second: Option<u64>) -> Self {
        let columns = candle_columns(width);
        let whole = Self::new(session, columns);
        let (Some(seconds), Some(second)) = (zoom.seconds, second) else {
            return whole;
        };
        let Some((first, last)) = session.span() else {
            return whole;
        };
        // As wide as the whole session, so that they match.
        let columns = whole.list.len().max(ZOOM_COLUMNS).min(columns);
        let count = (last - first + 1).div_ceil(seconds) as usize;
        let column = (second.saturating_sub(first) / seconds) as usize;
        let skip = column.saturating_sub(zoom.place(columns));
        let skip = skip.min(count.saturating_sub(columns));
        Self::part(session, seconds, skip, columns)
    }

    /// All columns with this many seconds, also the ones outside of the screen.
    pub fn all(session: &Session, width: usize, zoom: Zoom) -> Self {
        match zoom.seconds {
            Some(seconds) => Self::part(session, seconds, 0, usize::MAX),
            None => Self::new(session, candle_columns(width)),
        }
    }

    /// Up to `columns` columns, after the first `skip` ones of the session.
    fn part(session: &Session, seconds: u64, skip: usize, columns: usize) -> Self {
        let Some((first, last)) = session.span() else {
            return Self {
                list: Vec::new(),
                seconds: 1,
            };
        };
        let first = first + skip as u64 * seconds;
        let span = (last + 1).saturating_sub(first);
        let count = span.div_ceil(seconds).min(columns as u64);
        let index = |time: u64| {
            let column = time.checked_sub(first)? / seconds;
            (column < count).then_some(column as usize)
        };

        let mut list: Vec<Candle> = (0..count)
            .map(|i| Candle {
                first: first + i * seconds,
                outside: true,
                only_after_break: true,
                ..Candle::default()
            })
            .collect();
        let full = session.full();
        for second in &session.seconds {
            let Some(candle) = index(second.time).map(|i| &mut list[i]) else {
                continue;
            };
            candle.outside = false;
            candle.add(second, full);
        }
        for second in &session.outside_seconds {
            let Some(candle) = index(second.time).map(|i| &mut list[i]) else {
                continue;
            };
            if candle.outside {
                candle.add(second, full);
            } else {
                candle.menu_stay = candle.menu_stay.max(second.longest_stay);
                for (lost, more) in candle.menu_lost.iter_mut().zip(second.lost) {
                    *lost += more;
                }
            }
        }
        let known = list.iter().map(|candle| candle.refresh_us);
        let mut refresh_us = known.clone().find(|refresh| *refresh > 0);
        for candle in &mut list {
            // The last guess is the best one, also for the frames before it.
            if session.output.guessed {
                candle.refresh_us = session.output.refresh_us;
            } else if candle.refresh_us == 0 {
                candle.refresh_us = refresh_us.unwrap_or(session.output.refresh_us);
            }
            refresh_us = Some(candle.refresh_us);
        }
        // Cuts are heard everywhere, so they do not go by the frames of the candle.
        for (time, sound) in session.sound().iter().flat_map(|sound| sound.samples()) {
            if let Some(column) = index(time / 1_000_000) {
                list[column].add_sound(sound);
            }
        }
        // The samples are a bit more than a second apart, so some columns have none of their own.
        if let Some(sound) = session.sound() {
            for candle in list.iter_mut().filter(|c| c.xrun_risk.is_none()) {
                let end = (candle.first + seconds) * 1_000_000;
                if let Some(next) = sound.next_sample(end) {
                    candle.add_level(next);
                }
            }
        }
        Self { list, seconds }
    }

    /// The column of a second.
    pub fn column(&self, second: u64) -> Option<usize> {
        let first = self.list.first()?.first;
        let column = (second.checked_sub(first)? / self.seconds) as usize;
        (column < self.list.len()).then_some(column)
    }

    pub fn is_empty(&self, column: usize) -> bool {
        self.list[column].frames == 0
    }

    /// The frames of a column which it counts, and the one shown at `selected`.
    pub fn frames(&self, session: &Session, column: usize, selected: Option<u64>) -> Vec<Frame> {
        let candle = &self.list[column];
        let mut frames = frames_of(session, candle.first, self.seconds);
        frames.retain(|f| f.in_map != candle.outside || Some(f.shown) == selected);
        frames
    }

    /// The same frames, the slowest first.
    pub fn ranked_frames(&self, session: &Session, column: usize, selected: u64) -> Vec<Frame> {
        let full = session.full();
        let mut frames = self.frames(session, column, Some(selected));
        frames.retain(|frame| frame.full == full || frame.shown == selected);
        frames.sort_by_key(|frame| std::cmp::Reverse((frame.latency_us(full), frame.shown)));
        frames
    }
}

impl Candle {
    fn add_sound(&mut self, sound: &SoundBuffer) {
        self.cut_outs += sound.cut_outs();
        self.add_level(sound);
    }

    fn add_level(&mut self, sound: &SoundBuffer) {
        let risk = xrun_risk(sound, sound.ms(sound.left));
        self.xrun_risk = Some(self.xrun_risk.map_or(risk, |most| most.max(risk)));
    }

    fn add(&mut self, second: &Second, full: bool) {
        let latency = if full {
            &second.latency
        } else {
            &second.ready_latency
        };
        self.latency.merge(latency);
        self.frames += second.ready_latency.count();
        self.refresh_us = second.refresh_us;
        self.composited += second.composited;
        self.torn += second.torn;
        self.tore_late += second.tore_late;
        self.stutters += second.stutters;
        self.longest_stay = self.longest_stay.max(second.longest_stay);
        self.only_after_break &= second.only_after_break;
        for (lost, more) in self.lost.iter_mut().zip(second.lost) {
            *lost += more;
        }
    }

    /// The longest stay of a frame. A menu only counts without a stutter in the map, which matters more.
    fn stay(&self) -> u16 {
        if self.is_only_menu() {
            self.menu_stay
        } else {
            self.longest_stay
        }
    }

    /// Whether the only stutter was in a menu. Then its number and its cause are gray.
    fn is_only_menu(&self) -> bool {
        self.longest_stay == 0 && self.menu_stay > 0
    }

    #[cfg(test)]
    pub fn has_sound(&self) -> bool {
        self.xrun_risk.is_some()
    }

    fn cause(&self) -> Option<Cause> {
        let lost = if self.is_only_menu() {
            &self.menu_lost
        } else {
            &self.lost
        };
        let causes = Cause::ALL.into_iter();
        causes
            .filter(|cause| lost[*cause as usize] > 0)
            .max_by_key(|cause| lost[*cause as usize])
    }
}

/// Whether they have a chart with a height, which `between` can stretch.
pub fn has_height(lines: &[Line]) -> bool {
    let mut cells = lines.iter().map(Line::cells);
    cells.any(|row| row.get(LEFT - 1).is_some_and(|(c, _)| *c == '┤'))
}

/// A part of the way from the old chart to the new one, with `whole` as the factor between them. It is made
/// of the one with more time, as the other one has nothing for the edges.
pub fn between(old: &[Line], new: &[Line], whole: f32, part: f32) -> Vec<Line> {
    let cursors = cursor_of(old).zip(cursor_of(new));
    let shift = cursors.map_or(0., |(from, to)| to as f32 - from as f32);
    if whole < 1. {
        let left = 1. - part;
        stretched(new, whole.powf(-left), -shift * left)
    } else {
        stretched(old, whole.powf(part), shift * part)
    }
}

/// The same lines with the chart stretched around the cursor, or squeezed if `factor` is below 1. It is
/// for a moment between two levels of zoom, so it does not need the frames. The cursor moves by `shift`
/// columns.
pub fn stretched(lines: &[Line], factor: f32, shift: f32) -> Vec<Line> {
    let mut lines = lines.to_vec();
    let cells: Vec<_> = lines.iter().map(Line::cells).collect();
    let mark = |row: &Vec<(char, Style)>| row.get(LEFT - 1).map(|(c, _)| *c);
    let find = |c: char| cells.iter().position(|row| mark(row) == Some(c));
    let (Some(first), Some(bottom)) = (find('┤'), find('┼')) else {
        return lines;
    };
    let columns = cells[bottom].len() - LEFT;
    let cursor = cells[..first].iter().rev();
    let cursor = cursor
        .take(1)
        .find_map(|row| row.iter().position(|(c, _)| *c == '▼'));
    let center = cursor.map_or(columns * 7 / 10, |at| at.saturating_sub(LEFT)) as f32;
    let target = (center + shift).round().clamp(0., columns as f32 - 1.);
    if cursor.is_some() {
        let mut row = Line::new();
        row.pad_to(LEFT + target as usize);
        for (c, style) in cells[first - 1].iter().skip(LEFT + center as usize) {
            row.push(*c, *style);
        }
        lines[first - 1] = row;
    }
    for (line, cells) in lines.iter_mut().zip(&cells).skip(first) {
        if cells.is_empty() {
            break;
        }
        // The times do not fit in between.
        if !matches!(mark(cells), Some('┤' | '│' | '┼')) {
            *line = Line::plain(" ");
            continue;
        }
        let mut row = Line::new();
        for (c, style) in &cells[..LEFT] {
            row.push(*c, *style);
        }
        for i in 0..columns {
            let from = (center + (i as f32 - target) / factor).round();
            let cell = (from >= 0. && (from as usize) < columns)
                .then(|| cells.get(LEFT + from as usize))
                .flatten();
            // The line of the cursor stays a line.
            let is_line = |c: char| c == '┊' || (from == center && matches!(c, '╵' | '╷'));
            let cell = cell.filter(|(c, _)| !is_line(*c) || i as f32 == target);
            let (c, style) = cell.copied().unwrap_or((' ', PLAIN));
            row.push(c, style);
        }
        for (c, style) in cells.iter().skip(LEFT + columns) {
            row.push(*c, *style);
        }
        *line = row;
    }
    lines
}

/// What the cells of the row "xrun risk" mean.
const RISK_LEGEND: &str = "▁ safe   ▇ close   ! too late (can crackle)   x xrun (cut out)";

/// How far the buffer drained with this much left, in milliseconds: from 0, which each period takes
/// anyway, to 1 at the deadline.
fn xrun_risk(buffer: &SoundBuffer, left: f32) -> f32 {
    let size = buffer.ms(buffer.buffer.into());
    let deadline = size - needs(buffer).unwrap_or(0.);
    // The sound server does not go by periods.
    let period = if buffer.shared {
        0.
    } else {
        buffer.ms(buffer.period.into())
    };
    let always = if period < deadline { period } else { 0. };
    (size - left.max(0.) - always) / (deadline - always).max(0.01)
}

/// A cell of that row. Past the deadline, the card has already read what lazer writes, but the driver
/// only calls it an xrun if nothing at all is left.
/// At most five characters.
fn short(count: u32) -> String {
    match count {
        0..1000 => count.to_string(),
        1000..9950 => format!("{:.1}k", count as f32 / 1000.).replace(".0k", "k"),
        _ => format!("{}k", (count + 500) / 1000),
    }
}

/// How far a second measurement of the same time is away, in milliseconds.
fn apart(ms: Option<f32>) -> String {
    ms.map_or("(Td ?)".to_owned(), |ms| format!("(Td {ms:.3}ms)"))
}

/// From 3 ms on, a drift of the offset is a warning. This is a guess.
fn offset_style(ms: f32) -> Style {
    if ms.abs() >= 3. {
        color(Color::Warn)
    } else {
        PLAIN
    }
}

/// Whether so many outliers are a problem of the column.
fn is_often(outliers: u32, all: u32) -> bool {
    outliers >= 3 && outliers * 50 > all
}

fn risk_cell(cut_out: bool, risk: f32) -> (char, Style) {
    match risk {
        _ if cut_out => ('x', color(Color::Worst)),
        1.0.. => ('!', color(Color::Warn)),
        _ => (RISKS[(risk.max(0.) * 7.) as usize], PLAIN),
    }
}

const RISKS: [char; 7] = ['▁', '▂', '▃', '▄', '▅', '▆', '▇'];

/// The column of the terminal in which the cursor is.
pub fn cursor_of(lines: &[Line]) -> Option<usize> {
    let mut lines = lines.iter().map(Line::cells);
    lines.find_map(|row| row.iter().position(|(c, _)| *c == '▼'))
}

/// How many columns the candles can use.
pub fn candle_columns(width: usize) -> usize {
    if width >= LEFT + 40 + LABELS {
        (width - LEFT - LABELS).min(WIDEST)
    } else {
        width.saturating_sub(LEFT + 2).clamp(20, 90)
    }
}

/// Which rows of a scroll bar have the mark, if there is something to scroll.
pub fn scroll_mark(scroll: usize, last: usize, rows: usize) -> Option<std::ops::Range<usize>> {
    if last == 0 || rows < 3 {
        return None;
    }
    let length = (rows * rows / (rows + last)).clamp(1, rows - 1);
    let room = rows - length;
    let scroll = scroll.min(last);
    // At the ends only if there is no more.
    let start = match scroll {
        0 => 0,
        _ if scroll == last => room,
        _ => (scroll * room / last).clamp(1.min(room - 1), room - 1),
    };
    Some(start..start + length)
}

/// The parts of the panel which are built already. Scrolling changes none of them, and needs them fast.
#[derive(Default)]
pub struct Built {
    /// With each number of folded rows.
    tops: [Option<Vec<Line>>; ROWS + 1],
    body: Option<Vec<Line>>,
}

/// The panel: what stays at the top, and what scrolls below it in this many rows.
struct Layout {
    top: Vec<Line>,
    body: Vec<Line>,
    rows: usize,
    /// The first line of the body to show.
    first: usize,
    /// The most that `scroll` can be.
    last_scroll: usize,
}

fn with_gaps(parts: Vec<Vec<Line>>) -> Vec<Line> {
    let mut lines = Vec::new();
    for part in parts.into_iter().filter(|part| !part.is_empty()) {
        if !lines.is_empty() {
            lines.push(Line::new());
        }
        lines.extend(part);
    }
    lines
}

/// What the cells of a candle mean.
/// A column of a chart with only one row, which has no height, so only its color tells something.
const FOLDED: char = '▮';

/// What a chart shows from the bottom to the top, in milliseconds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Heights {
    pub bottom: f32,
    pub top: f32,
}

impl Heights {
    pub fn to(top: f32) -> Self {
        Self { bottom: 0., top }
    }

    /// Around the frames of these columns, at round numbers. The second value tells which ones are in maps:
    /// the others only count if they are most of the chart, as nearly all of it could be above it then.
    ///
    /// The middle half of nearly each column fits, however few frames it has. The slowest frames can go on
    /// above the chart, as a single freeze would make all others flat.
    pub fn around(columns: &[(&Histogram, bool)]) -> Option<Self> {
        let columns = columns.iter().filter(|(latency, _)| latency.count() > 0);
        let (in_maps, others): (Vec<_>, Vec<_>) = columns.partition(|(_, in_map)| *in_map);
        let mut parts = Vec::new();
        if others.len() > in_maps.len() {
            parts.push(others);
        }
        parts.push(in_maps);
        let ranges = parts.iter().filter(|part| !part.is_empty()).map(|part| {
            let mut all = Histogram::default();
            part.iter().for_each(|(latency, _)| all.merge(latency));
            let edge = |share: f32, of_columns: f32| {
                let ends = part
                    .iter()
                    .filter_map(|(latency, _)| latency.quantile(share));
                let mut ends: Vec<f32> = ends.collect();
                ends.sort_by(f32::total_cmp);
                ends[((ends.len() - 1) as f32 * of_columns).round() as usize]
            };
            let [low, high] = [0.01, 0.99].map(|share| all.quantile(share).unwrap_or(0.));
            (low.min(edge(0.25, 0.05)), high.max(edge(0.75, 0.95)))
        });
        let (low, high) = ranges.reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)))?;
        let steps = [50., 20., 10., 5., 2., 1., 0.5, 0.2];
        let step = steps.into_iter().find(|step| step * 8. <= high - low);
        let step = step.unwrap_or(0.1);
        let first = (low / step).floor();
        // An even number of steps, so that the middle is a round number too.
        let count = (((high / step).ceil() - first) / 2.).ceil().max(1.) * 2.;
        Some(Self {
            bottom: first * step,
            top: (first + count) * step,
        })
    }

    /// How many of so many parts are below it.
    fn part(self, ms: f32, parts: usize) -> usize {
        ((ms - self.bottom) / (self.top - self.bottom) * parts as f32).round() as usize
    }

    fn middle(self) -> f32 {
        f32::midpoint(self.bottom, self.top)
    }

    /// Which row has the line of this height, in a chart with so many rows.
    fn row(self, ms: f32, rows: usize) -> usize {
        self.part(ms, rows).clamp(1, rows) - 1
    }

    fn has(self, ms: f32) -> bool {
        (self.bottom..=self.top).contains(&ms)
    }
}

/// The scale of a waterfall.
struct Scale {
    /// The milliseconds at its right end.
    end: f32,
    left: usize,
    columns: usize,
}

impl Scale {
    fn column(&self, ms: f32) -> usize {
        (ms / self.end * self.columns as f32).round() as usize
    }

    /// Adds the bar of a step, and how much longer the step can take. ▶ if it is longer than the scale.
    fn bar(&self, line: &mut Line, start: f32, length: f32, slow: f32, cell: &str, style: Style) {
        let columns = self.columns;
        let from = self.column(start).min(columns - 1);
        let to = self.column(start + length).clamp(from + 1, columns);
        if self.column(start + length) > columns {
            let from = self.column(start).min(columns);
            line.pad_to(self.left + from);
            line.push(cell.repeat(columns - from), style);
            line.push("▶", style);
            return;
        }
        line.pad_to(self.left + from);
        line.push(cell.repeat(to - from), style);
        let longest = self.column(start + slow);
        line.push("━".repeat(longest.min(columns).saturating_sub(to)), style);
        if longest > columns {
            line.push("▶", style);
        }
    }
}

/// A step in all frames or presses of a column.
#[derive(Clone, Copy)]
struct InColumn {
    /// How many are outliers of the session, and how many there are. None if only some are kept, or if the
    /// step is not measured.
    slow: Option<u32>,
    count: Option<u32>,
    max: Option<f32>,
}

/// The numbers in the row of a step, in milliseconds.
#[derive(Clone, Copy)]
struct Numbers {
    median: f32,
    slow: f32,
    /// What is above it is an outlier, see `Histogram::fence`.
    fence: f32,
    /// The one of the selected frame or press, or else the longest of all.
    last: Option<f32>,
    /// Of the selected column, if it combines several frames.
    column: Option<InColumn>,
    is_selected: bool,
    is_calculated: bool,
    /// Whether the median alone is a problem, however even the session is.
    is_too_long: bool,
    /// Whether the selected frame has nothing left of the safety margin.
    is_used_up: bool,
}

impl Numbers {
    /// Of all frames or presses. Few frames can have a slow 1 % below the median of another step.
    fn new(median: f32, slow: f32, max: f32) -> Self {
        let slow = slow.max(median);
        Self {
            median,
            slow,
            fence: f32::INFINITY,
            last: Some(max.max(slow)),
            column: None,
            is_selected: false,
            is_calculated: false,
            is_too_long: false,
            is_used_up: false,
        }
    }

    fn of(histogram: &Histogram) -> Self {
        let [median, slow] = [0.5, 0.99].map(|share| histogram.quantile(share).unwrap_or(0.));
        Self {
            last: Some(histogram.max()),
            fence: histogram.fence(),
            ..Self::new(median, slow, 0.)
        }
    }

    fn select(self, this: Option<f32>, column: Option<InColumn>) -> Self {
        Self {
            last: this,
            column,
            is_selected: true,
            ..self
        }
    }

    fn too_long(self, is_too_long: bool) -> Self {
        Self {
            is_too_long,
            ..self
        }
    }

    fn calculated(self, is_calculated: bool) -> Self {
        Self {
            is_calculated,
            ..self
        }
    }

    /// Without this time, which is a step of its own.
    fn without(self, ms: f32) -> Self {
        let rest = |all: f32| (all - ms).max(0.);
        Self {
            median: rest(self.median),
            slow: rest(self.slow),
            fence: rest(self.fence),
            last: self.last.map(rest),
            ..self
        }
    }
}

/// A step of a key press on its way to the sound card.
struct SoundStep {
    name: &'static str,
    /// Calculated if it is not measured, but known from the settings of the sound card.
    numbers: Numbers,
    cell: &'static str,
    style: Style,
}

impl SoundStep {
    fn new(name: &'static str, numbers: Numbers, cell: &'static str, style: Style) -> Self {
        Self {
            name,
            numbers,
            cell,
            style,
        }
    }
}

/// How much of the buffer the card needs, in milliseconds, if that is known.
fn needs(buffer: &SoundBuffer) -> Option<f32> {
    (buffer.reads_ahead > 0).then(|| buffer.ms(buffer.reads_ahead.into()))
}

fn drain_title(buffer: &SoundBuffer) -> &'static str {
    if buffer.shared {
        "Sound server buffer"
    } else {
        "Audio buffer"
    }
}

/// How far the buffer was from the deadline with this much left, in milliseconds. That tells if it is
/// good, unlike how much was used.
fn closeness(buffer: &SoundBuffer, left: f32) -> (String, Style) {
    let used = (buffer.ms(buffer.buffer.into()) - left).max(0.);
    match needs(buffer) {
        _ if left <= 0. => ("xrun".to_owned(), color(Color::Worst)),
        Some(needs) if left < needs => {
            let text = format!("{:.2} ms too late", needs - left);
            (text, color(Color::Warn))
        }
        Some(needs) => {
            let style = if left <= needs {
                color(Color::Warn)
            } else {
                PLAIN
            };
            (format!("{:.2} ms to spare", left - needs), style)
        }
        None => (format!("{used:.2} ms drained"), PLAIN),
    }
}

/// What the bars do not tell. How close it was to the deadline is next to them.
fn verdict(buffer: &SoundBuffer, levels: &SoundLevels) -> Option<(String, Style)> {
    if levels.cut_outs > 0 {
        let cuts = plural(levels.cut_outs, "time");
        let text = format!("⚠ the sound cut out {}{cuts}", at_least(levels.cut_outs));
        return Some((text, color(Color::Worst)));
    }
    needs(buffer)
        .is_none()
        .then(|| ("never ran empty".to_owned(), color(Color::Good)))
}

/// A sound comes at any time between two writes, and then waits for what was left in the buffer.
fn card_steps(buffer: &SoundBuffer) -> [SoundStep; 2] {
    let (period, room) = (buffer.ms(buffer.period.into()), buffer.ms(buffer.room()));
    let write = Numbers::new(period / 2., period, period).calculated(true);
    let wait = Numbers::new(room, room, room).calculated(true);
    [
        SoundStep::new("waits for next write", write, "░", DIM),
        SoundStep::new("waits in the buffer", wait, "░", DIM),
    ]
}

impl View<'_> {
    /// All steps of a sound in the buffer and after it.
    fn steps_to_card(&self, buffer: &SoundBuffer) -> Vec<SoundStep> {
        let mut steps = Vec::from(card_steps(buffer));
        steps.extend(self.over_usb().map(|ms| {
            let numbers = Numbers::new(ms, ms, ms).calculated(true);
            SoundStep::new("on its way over USB", numbers, "░", DIM)
        }));
        steps
    }

    fn over_usb(&self) -> Option<f32> {
        self.session.sound()?.levels()?.over_usb
    }

    fn candles(&self) -> Candles {
        let second = self.selection.map(|selection| selection.second);
        Candles::shown(self.session, self.width, self.zoom, second)
    }

    pub fn draw(&self) -> Vec<Line> {
        self.draw_with(&mut Built::default())
    }

    pub fn draw_with(&self, built: &mut Built) -> Vec<Line> {
        if let Some(first) = self.help {
            return self.help_page(first);
        }
        if let Some(page) = self.doctor {
            return self.doctor_page(page);
        }
        if !self.interactive {
            return with_gaps(vec![self.top(ROWS), self.body()]);
        }
        let Layout {
            top,
            body,
            rows,
            first,
            ..
        } = self.layout(built);
        let count = body.len();
        let body: Vec<Line> = body.into_iter().skip(first).take(rows).collect();
        let scroll = (count > rows || self.scroll > 0).then(|| {
            let last = first + body.len();
            format!("↑↓ scroll, {}-{last} of {count}", first + 1)
        });
        with_gaps(vec![top, body, vec![self.keys(scroll)]])
    }

    /// The most that `scroll` can be, and how many rows scroll.
    pub fn scroll_range(&self, built: &mut Built) -> (usize, usize) {
        let layout = self.layout(built);
        (layout.last_scroll, layout.rows)
    }

    /// Scrolling first folds the chart, row by row, and then moves what is below it.
    fn layout(&self, built: &mut Built) -> Layout {
        let mut top_with = |folded: usize| {
            let top = built.tops[folded].get_or_insert_with(|| self.top(ROWS - folded));
            top.clone()
        };
        let mut top = top_with(0);
        let mut body = built.body.get_or_insert_with(|| self.body()).clone();
        // The keys, and the empty lines above them and below the top.
        let needed = top.len() + 3;
        let mut rows = self.height.saturating_sub(needed);
        // At the end, the line below the chart goes too.
        let foldable = ROWS;
        if self.height < needed || rows + foldable < body.len().min(8) {
            // Too little room, so the chart scrolls too.
            body = with_gaps(vec![std::mem::take(&mut top), body]);
            rows = self.height.saturating_sub(2).max(1);
        }
        let mut last_scroll = body.len().saturating_sub(rows);
        // All of the chart or nothing, also where less would do, and still after a zoom to fewer lines.
        if !top.is_empty() && (last_scroll > 0 || self.scroll > 0) {
            last_scroll = last_scroll.max(foldable);
        }
        let scroll = self.scroll.min(last_scroll);
        let mut folded = 0;
        if !top.is_empty() && scroll > 0 {
            folded = scroll.min(foldable);
            top = top_with(folded);
            rows += folded;
        }
        Layout {
            top,
            body,
            rows,
            first: scroll - folded,
            last_scroll,
        }
    }

    fn is_waiting(&self) -> bool {
        self.session.summary.frames == 0 && self.selection.is_none()
    }

    /// What stays, with so many rows in the chart. With 0, it has one without the line below.
    fn top(&self, chart_rows: usize) -> Vec<Line> {
        let session = self.session;
        let mut top = vec![self.header()];
        let mut has_chart = true;
        if self.is_waiting() {
            top.push(self.waiting());
            // What the menus tell already.
            has_chart = session.outside.frames > 0 && !session.niri_too_old;
        }
        if has_chart {
            let chart = match self.selection {
                Some(selection) if self.zoomed => self.zoom(&selection, chart_rows),
                _ => self.chart(&self.candles(), chart_rows),
            };
            top.push([self.path(), chart].concat());
        }
        with_gaps(top)
    }

    /// What is below it.
    fn body(&self) -> Vec<Line> {
        let session = self.session;
        let mut body = Vec::new();
        if self.is_waiting() {
            if session.outside.frames > 0 && !session.niri_too_old {
                body.push(self.summary());
                if self.details {
                    body.push(self.buffer(None));
                    body.push(self.background_buffer());
                }
                body.push(self.settings(!self.details));
            } else if session.without_niri.is_some() && session.app.is_some() {
                body.push(self.buffer(None));
                body.push(self.background_buffer());
                body.push(self.sound_steps());
                body.push(self.settings(false));
            }
            return with_gaps(body);
        }
        if !(self.zoomed && self.selection.is_some()) {
            body.push(self.padded_stutter(&self.candles()));
        }
        // First all about the picture, then all about the sound.
        if let Some(selection) = &self.selection {
            body.push(self.steps(selection));
            body.push(self.sound_of(selection));
            body.push(self.buffer(Some(selection)));
        } else {
            body.push(self.summary());
            body.push(self.stretched());
            body.push(self.regular_peaks());
            body.push(self.offset_drift());
            body.push(self.settings(!self.details));
            if self.details {
                body.push(self.outside());
                body.push(self.all_steps());
                body.push(self.sound_steps());
                body.push(self.buffer(None));
                body.push(self.background_buffer());
            }
        }
        with_gaps(body)
    }

    fn doctor_page(&self, page: DoctorPage) -> Vec<Line> {
        let checks = self.session.doctor_checks();
        let mut title = Line::styled("  Doctor", BOLD);
        let state = match (page.live, page.checking) {
            (true, true) => "   checking...",
            (true, false) => "",
            (false, _) => "   as it was in the recording",
        };
        title.push(state, DIM);
        if !checks.is_empty() {
            let warnings = checks.iter().filter(|check| check.status == "warn");
            match warnings.count() as u32 {
                0 => title.push("   no warnings", color(Color::Good)),
                n => title.push(format!("   {}", plural(n, "warning")), color(Color::Warn)),
            }
        }

        let mut results = self.doctor_lines();
        let count = results.len();
        let height = self.height.saturating_sub(DOCTOR_FRAME).max(1);
        let first = page.first.min(count.saturating_sub(height));
        results.drain(..first);
        results.truncate(height);

        let mut keys = "  Esc back to the panel".to_owned();
        if page.live {
            keys.push_str("   r check again");
        }
        if count > height {
            let last = first + results.len();
            keys.push_str(&format!("   ↑↓ scroll, {}-{last} of {count}", first + 1));
        }
        keys.push_str("   Ctrl+Q quit");
        [
            vec![title, Line::new()],
            results,
            vec![Line::new(), Line::styled(keys, DIM)],
        ]
        .concat()
    }

    /// The checks as `osu-perf doctor` prints them, but wrapped at the width.
    pub fn doctor_lines(&self) -> Vec<Line> {
        const INDENT: usize = 8;
        const FACTS: usize = 12;
        let checks = self.session.doctor_checks();
        let mut lines = Vec::new();
        if checks.is_empty() {
            let text = match self.doctor {
                Some(page) if page.checking => "  Checking...",
                Some(page) if !page.live => "  The recording has no checks.",
                _ => "  The doctor did not run. Try it in another terminal: osu-perf doctor",
            };
            lines.push(Line::plain(text));
            return lines;
        }
        let columns = self.width.saturating_sub(INDENT);
        let mut section = "";
        for check in &checks {
            if check.section != section {
                if !lines.is_empty() {
                    lines.push(Line::new());
                }
                section = &check.section;
                lines.push(Line::styled(format!("  {section}"), BOLD));
            }
            if check.status == "fact" {
                let text = text::wrap(&check.detail, self.width.saturating_sub(FACTS));
                for (i, text) in text.into_iter().enumerate() {
                    let name = if i == 0 { &check.name[..] } else { "" };
                    let mut line = Line::plain("  ").with(name, BOLD);
                    line.pad_to(FACTS);
                    lines.push(line.with(text, PLAIN));
                }
                continue;
            }
            let is_warning = check.status == "warn";
            let status = match check.status.as_str() {
                "ok" => color(Color::Good),
                "info" => color(Color::Osu),
                "warn" => color(Color::Warn),
                _ => DIM,
            };
            let text = format!("{}: {}", check.name, check.detail);
            for (i, text) in text::wrap(&text, columns).into_iter().enumerate() {
                if i > 0 {
                    let mut line = Line::plain(" ".repeat(INDENT));
                    let mark = text.split_inclusive(' ').next().unwrap_or_default();
                    let style = match mark {
                        "✓ " => color(Color::Good),
                        "! " => color(Color::Warn),
                        _ => PLAIN,
                    };
                    line.push(mark, style);
                    line.push(&text[mark.len()..], PLAIN);
                    lines.push(line);
                    continue;
                }
                let line = Line::plain("  ").with(format!("{:<6}", check.status), status);
                // A long name can be wrapped itself.
                lines.push(match text.strip_prefix(check.name.as_str()) {
                    Some(rest) => line.with(check.name.as_str(), BOLD).with(rest, PLAIN),
                    None => line.with(text, PLAIN),
                });
            }
            let (mark, style) = if is_warning {
                ("💡 ", color(Color::Tip))
            } else {
                ("→ ", DIM)
            };
            let hint = text::wrap(&check.hint, columns.saturating_sub(text::width(mark)));
            for (i, text) in hint.into_iter().enumerate() {
                let mark = if i == 0 { mark } else { "" };
                let mut line = Line::plain(format!("{:INDENT$}", ""));
                line.push(mark, style);
                line.pad_to(INDENT + if is_warning { 3 } else { 2 });
                line.push(text, style);
                lines.push(line);
            }
        }
        lines
    }

    fn header(&self) -> Vec<Line> {
        let session = self.session;
        let app = match session.app.as_deref() {
            None => "osu-perf live",
            Some(app) => app,
        };
        let mut line = Line::plain(app);
        if let Some((first, last)) = session.span() {
            let from = self.clock(first * 1_000_000);
            let to = self.clock((last + 1) * 1_000_000);
            line.push(format!("   {from} to {to}"), PLAIN);
            let right = self.monitor();
            line.push("  ", PLAIN);
            line.pad_to(self.width.min(104).saturating_sub(right.len()));
            line.push(right, PLAIN);
        }
        let mut lines = if self.is_report() {
            vec![line, Line::new()]
        } else {
            Vec::new()
        };
        if session.summary.frames == 0 {
            lines.pop();
            return lines;
        }
        lines.extend(self.headline());
        if session.counts_menus() && session.summary.lost > 0 {
            let text =
                "Includes menus and loading. To count only maps, use patched lazer with +log.";
            lines.push(Line::plain(text));
        }

        if let Some(latency) = session.median_latency().filter(|_| self.is_report()) {
            let place = self.in_gameplay();
            let mut line = Line::plain(format!("Median latency{place}: "));
            line.push(format!("{latency:.2} ms"), self.compared(latency));
            let other = session.spread_with(!session.summary.is_tearing());
            let other = other.latency(session.full());
            if let Some(other) = other.filter(|_| session.is_mixed()) {
                let [this, that] = match session.summary.is_tearing() {
                    true => ["with", "without"],
                    false => ["without", "with"],
                };
                line.push(format!(" {this} tearing, {other:.2} ms {that} it"), PLAIN);
                if let Some(draws) = self.monitor_draws() {
                    line.push(format!(", and visible about {draws:.1} ms later"), PLAIN);
                }
            } else if let Some(draws) = self.monitor_draws() {
                let seen = latency + draws;
                line.push(format!(", and visible after about {seen:.1} ms"), PLAIN);
            }
            line.push(".", PLAIN);
            if let Some(last) = self.last_latency {
                let text = format!(" In the last session like this: {last:.2} ms.");
                line.push(text, PLAIN);
            }
            if let Some(waits) = session.drawn_too_early() {
                let text =
                    format!(" {waits:.2} ms of them are a finished frame waiting for the screen.");
                line.push(text, PLAIN);
            }
            lines.push(line);
        }
        if session.drawn_too_early().is_some() {
            let text = "💡 niri draws almost a full refresh too early: set max-render-time \"adaptive\" in the debug section of its config";
            lines.extend(self.wrapped(Line::new(), "", 3, text, color(Color::Tip)));
        }
        if session.rates.len() > 1 {
            let rates = session.rates.iter().map(|(refresh, frames)| {
                let hz = 1e6 / (*refresh).max(1) as f32;
                format!("{hz:.0} Hz ({})", plural(*frames, "frame"))
            });
            let rates: Vec<_> = rates.collect();
            let text = format!("The numbers mix refresh rates: {}.", rates.join(", "));
            lines.push(Line::styled(text, color(Color::Warn)));
        }
        if session.missing > 0 {
            let text = format!("{} frames are missing in the data.", session.missing);
            lines.push(Line::styled(text, color(Color::Warn)));
        }
        lines
    }

    /// Whether it is text for reading later, without keys to press for more.
    fn is_report(&self) -> bool {
        self.details && !self.interactive
    }

    fn monitor(&self) -> String {
        let session = self.session;
        let output = &session.output;
        let hz = 1000. / output.refresh();
        match (&session.without_niri, output.vrr) {
            (Some(_), false) if output.guessed => format!("about {hz:.0} Hz, a guess"),
            (Some(_), false) => format!("{hz:.0} Hz"),
            (Some(_), true) => format!("up to {hz:.0} Hz, VRR"),
            (None, true) => format!("{}, {hz:.0} Hz, VRR", output.name),
            (None, false) => format!("{}, {hz:.0} Hz, no VRR", output.name),
        }
    }

    /// The time of a refresh, of the same frames as the median steps. In milliseconds.
    fn typical_refresh(&self) -> f32 {
        let session = self.session;
        let summary = match session.summary.frames {
            0 => &session.outside,
            _ => &session.summary,
        };
        summary.refresh().unwrap_or(session.output.refresh())
    }

    /// The monitor draws from top to bottom, also with tearing, so a spot waits for half a refresh on
    /// average. Without tearing, it always starts at the top, after the blanking. In milliseconds. A guess of the refresh is too long if the game is slow.
    fn monitor_draws(&self) -> Option<f32> {
        let is_known = self.session.full() && !self.session.output.guessed;
        let blank = match self.session.summary.is_tearing() {
            true => 0.,
            false => self.session.output.blank_us.unwrap_or(0) as f32 / 1000.,
        };
        is_known.then(|| (self.typical_refresh() - blank) / 2.)
    }

    /// Compares the time between two frames with a refresh.
    fn frames_per_refresh(&self, wait: f32) -> Ordering {
        let half = self.typical_refresh() / 2.;
        if wait < half * 0.85 {
            Ordering::Greater
        } else if wait > half * 1.15 {
            Ordering::Less
        } else {
            Ordering::Equal
        }
    }

    /// With this typical wait. A frame with tearing does not wait for the monitor, at any rate.
    fn wait_name(&self, wait: f32, tearing: bool) -> &'static str {
        // A guessed refresh is the time between two frames, so it would always fit.
        let is_known = !self.session.output.guessed;
        if is_known && !tearing && self.frames_per_refresh(wait).is_eq() {
            COMPOSITOR_VSYNC
        } else {
            STEP_NAMES[WAITS_FOR_UPDATE]
        }
    }

    /// Whether the work of a step takes so much of a refresh that the others hardly fit. The outliers do not
    /// tell, as they compare with the session, and there it can be the same in all frames.
    fn is_too_long(&self, step: usize, median: f32) -> bool {
        IS_WORK[step] && median > self.typical_refresh() / 2.
    }

    /// The largest step without tearing, and nothing in lazer or niri is slow then.
    /// The first of the texts which has room, or none.
    fn push_fitting(&self, line: &mut Line, texts: &[&str]) {
        let room = self.width.saturating_sub(line.width());
        if let Some(text) = texts.iter().find(|text| text::width(text) <= room) {
            line.push(*text, DIM);
        }
    }

    fn chart_title(&self, what: &str, column: &str, more: &str) -> Line {
        let short = format!("   one column is {column}");
        let long = format!("{short}{more}");
        let whole = Line::styled(what, BOLD);
        let without_steps = what.split(", from").next().unwrap_or(what);
        let mut line = if whole.width() + text::width(&short) <= self.width {
            whole
        } else {
            Line::styled(without_steps, BOLD)
        };
        self.push_fitting(&mut line, &[&long, &short, &format!("   {column}")]);
        line
    }

    /// The mark of the cursor, and the first of the texts which has room on a side of it.
    fn push_cursor(&self, line: &mut Line, column: usize, texts: &[&str]) {
        for text in texts {
            let length = text::width(text) + 1;
            if column + 1 + length <= self.width {
                line.pad_to(column);
                line.push("▼", BOLD);
                return line.push(format!(" {text}"), DIM);
            }
            if column >= length {
                line.pad_to(column - length);
                line.push(format!("{text} "), DIM);
                return line.push("▼", BOLD);
            }
        }
        line.pad_to(column);
        line.push("▼", BOLD);
    }

    /// The text after the start of its first line. The next ones begin at `column`, after `rail`.
    fn wrapped(
        &self,
        first: Line,
        rail: &str,
        column: usize,
        text: &str,
        style: Style,
    ) -> Vec<Line> {
        let columns = self.width.saturating_sub(column.max(first.width())).max(20);
        let mut start = Some(first);
        let lines = text::wrap(text, columns).into_iter().map(|text| {
            let mut line = start.take().unwrap_or_else(|| {
                let mut line = Line::plain(rail);
                line.pad_to(column);
                line
            });
            line.push(text, style);
            line
        });
        lines.collect()
    }

    /// The color of the latency, if it is not like in the last session of the same kind.
    fn compared(&self, latency: f32) -> Style {
        let mut style = PLAIN;
        if let Some(last) = self.last_latency {
            let more = latency - last;
            if more <= -0.1 {
                style = color(Color::Good);
            } else if more >= 0.1 {
                style = color(self.severity(more).unwrap_or(Color::Warn));
            }
        }
        style
    }

    /// The numbers of the session in a line for each. The details are the same with their steps.
    fn summary(&self) -> Vec<Line> {
        let session = self.session;
        if self.is_report() {
            return Vec::new();
        }
        let row = |name: &str| Line::styled(format!("  {name:<10}"), BOLD);
        let mut lines = Vec::new();
        // Both ways of a mixed session, or all frames.
        let modes = if session.is_mixed() {
            vec![
                (session.spread_with(true), " with tearing"),
                (session.spread_with(false), " without tearing"),
            ]
        } else {
            vec![(session.main_spread(), "")]
        };
        for (i, (spread, mode)) in modes.into_iter().enumerate() {
            let steps = session.medians_of(spread);
            let Some((steps, latency)) = steps.zip(spread.latency(session.full())) else {
                continue;
            };
            let draws = self.monitor_draws();
            let about = if draws.is_some() { "≈" } else { "" };
            let mut line = row(if i == 0 { "Picture" } else { "" });
            let seen = latency + draws.unwrap_or(0.);
            line.push(format!("{about}{seen:.2} ms"), self.compared(latency));
            let refresh = self.typical_refresh();
            let name = self.wait_name(steps[WAITS_FOR_UPDATE], session.summary.is_tearing());
            let for_refresh = name == COMPOSITOR_VSYNC;
            let text = match (session.full(), draws) {
                (true, Some(_)) => " until visible",
                (true, None) => " until the monitor gets it",
                (false, _) => " from when a frame is ready",
            };
            line.push(text, PLAIN);
            line.push(mode, PLAIN);
            if mode.is_empty() && session.full() && for_refresh && latency <= refresh {
                let hz = 1000. / refresh;
                let how = if self.tears_when_late() {
                    "with Adaptive VSync"
                } else {
                    "without tearing"
                };
                line.push(format!(": good {how} at {hz:.0} Hz"), PLAIN);
            }
            if let Some(last) = self.last_latency {
                let last = last + draws.unwrap_or(0.);
                line.push(format!("   session before: {about}{last:.2}"), DIM);
            }
            lines.push(line);
        }
        let Some(sound) = session.sound() else {
            return lines;
        };
        let buffer = &sound.buffer;
        if buffer.shared {
            let text = "goes through the sound server, so its latency is not known";
            lines.push(row("Sound").with(text, DIM));
        } else if let Some((_, total)) = self.press_steps(buffer) {
            let total = total.median;
            let card: f32 = card_steps(buffer)
                .iter()
                .map(|step| step.numbers.median)
                .sum();
            let usb = self.over_usb();
            let before = total - card - usb.unwrap_or(0.);
            let who = match session.press_times.through_niri.count() {
                0 => "lazer",
                _ => "lazer and niri",
            };
            let usb = usb.map_or(String::new(), |ms| format!(", USB {ms:.2}"));
            let text = format!("{total:.2} ms   {who} {before:.2}, buffer {card:.2}{usb}");
            lines.push(row("Sound").with(text, PLAIN));
        }
        if let Some(levels) = sound.levels() {
            let mut line = row("Buffer");
            let (text, style) = closeness(buffer, levels.average.unwrap_or(levels.usual_low));
            line.push(text, style);
            line.push(", worst ", PLAIN);
            let (text, style) = closeness(buffer, levels.lowest);
            line.push(text, style);
            if let Some((buffer, levels)) = session.background_sound() {
                let (text, style) = closeness(buffer, levels.lowest);
                const START: &str = "   in the background: worst ";
                if line.width() + START.len() + text::width(&text) > self.width {
                    lines.push(std::mem::take(&mut line));
                    line.pad_to(9);
                }
                line.push(START, DIM);
                line.push(text, style);
            }
            lines.push(line);
        }
        lines
    }

    fn doctor_tips(&self) -> u32 {
        let warned = |check: &&Check| check.status == "warn" && !check.hint.is_empty();
        self.session.doctor_checks().iter().filter(warned).count() as u32
    }

    /// What the numbers are about, if the log tells menus and gameplay apart.
    fn in_gameplay(&self) -> &'static str {
        match self.session.outside.frames {
            0 => "",
            _ => " during gameplay",
        }
    }

    fn headline(&self) -> Vec<Line> {
        let summary = &self.session.summary;
        // A frame which is a refresh old is as bad as none: the latency jumps.
        let uneven = summary.lost + summary.old;
        let share = uneven as f32 / summary.refreshes.max(1.) as f32;
        let late =
            |second: &&Second| second.old > 0 || second.stutters > 0 && !second.only_after_break;
        let late = self.session.seconds.iter().filter(late).count();
        let seconds = self.session.seconds.len();
        let freeze = &summary.causes[Cause::Freeze as usize];

        let (word, style, text) = if uneven == 0 {
            let text = if summary.lost_after_break > 0 {
                "The only stutter was right after a break or a start."
            } else {
                "No frame came late."
            };
            let mut text = text.to_owned();
            // Only a slow game is that even, if it is not limited to this rate.
            let usual = self.session.seconds.iter().map(|second| second.usual).max();
            if let Some(usual @ 2..) = usual {
                let fps = 1000. / self.session.output.refresh() / f32::from(usual);
                text = format!("Each frame stays for {usual} refreshes, steady at {fps:.0} fps.");
            }
            ("SMOOTH", Color::Good, text)
        } else if share < 0.01 {
            let text = match (freeze.count, freeze.longest) {
                (1, Some(frame)) => {
                    let (gap, at) = (frame.gap / 1000, self.clock(frame.shown));
                    format!("One freeze of {gap} ms at {at}.")
                }
                (count @ 2.., Some(frame)) => {
                    let (gap, at) = (frame.gap / 1000, self.clock(frame.shown));
                    format!("{count} freezes, the longest {gap} ms at {at}.")
                }
                _ => {
                    let count = summary.count + summary.old;
                    format!("{} came late.", plural(count, "frame"))
                }
            };
            ("MOSTLY SMOOTH", Color::Warn, text)
        } else {
            let main = summary.sorted().first().map(|(cause, _)| *cause);
            let main = match main {
                _ if summary.old > summary.lost => "frames were shown a refresh late",
                Some(Cause::Freeze) => "freezes",
                Some(Cause::Game) => "the game is too slow",
                Some(Cause::Missed) => "frames came just too late",
                Some(Cause::Waited) => "something else had the CPU",
                Some(Cause::Collected) => "memory cleanup",
                Some(Cause::Blocked) => "the game had to wait",
                Some(Cause::Unknown) | None => "unknown",
                Some(cause) => cause.name(),
            };
            if late * 2 > seconds {
                let share = share * 100.;
                let what = if summary.old > 0 {
                    "lost or late"
                } else {
                    "lost"
                };
                let text = format!("{share:.0} of 100 refreshes are {what}. Main cause: {main}.");
                ("STUTTER ALL THE TIME", Color::Worst, text)
            } else {
                let text = format!("In {late} of {seconds} seconds. Main cause: {main}.");
                ("STUTTER", Color::Worst, text)
            }
        };
        let style = Style {
            color: Some(style),
            bold: true,
            block: false,
        };
        let start = Line::styled(word, style).with(format!("{}   ", self.in_gameplay()), PLAIN);
        self.wrapped(start, "", 3, &text, PLAIN)
    }

    fn waiting(&self) -> Vec<Line> {
        if self.session.niri_too_old {
            return vec![
                Line::plain("This niri does not send its frames. The panel needs a niri whose"),
                Line::plain("`niri msg --json render-times` has \"recent_frames\"."),
            ];
        }
        if let (Some(game), true) = (&self.session.without_niri, self.session.app.is_some())
            && !self.session.has_frames()
        {
            return self.no_frames(game);
        }
        if self.session.outside.frames > 0 {
            let text = if self.interactive {
                "Waiting for a map, for the latency and the stutter. This is from the menus so far."
            } else {
                "No map was played."
            };
            let mut lines = self.wrapped(Line::new(), "", 0, text, PLAIN);
            lines.extend(self.outside());
            return lines;
        }
        let mut lines = vec![Line::plain(if self.interactive {
            "Waiting for the game. Play for a while, then come back to this window."
        } else {
            "No frames of the game."
        })];
        if !self.session.other_apps.is_empty() {
            let apps: Vec<&str> = self.session.other_apps.iter().map(String::as_str).collect();
            let text = format!(
                "Other apps so far: {}. To watch one: --app NAME",
                apps.join(", ")
            );
            lines.push(Line::styled(text, DIM));
        }
        lines
    }

    /// Why there are no frames of a game which runs without our niri.
    fn no_frames(&self, game: &Game) -> Vec<Line> {
        let place = desktop(game);
        let texts = match self.session.log() {
            _ if game.stable => [
                format!("No latency and stutter here: stable does not tell when its frames are shown, and neither does {place}."),
                "The patched niri can tell which of them came late.".to_owned(),
            ],
            (false, _) => [
                format!("No latency and stutter here: the official lazer does not tell when its frames are shown, and neither does {place}."),
                "Patched lazer with +log can tell it: pick it in osu-perf, and start it with the live view.".to_owned(),
            ],
            (true, false) => [
                "lazer has not told about its frames yet. They come after a few seconds with its window in front.".to_owned(),
                format!("If not: lazer must run on Wayland with OpenGL, on a desktop that tells when it shows a frame. This is {place}."),
            ],
            (true, true) => [
                "Waiting for the first frames.".to_owned(),
                "Play for a while, then come back to this window.".to_owned(),
            ],
        };
        let mut lines: Vec<Line> = texts.into_iter().map(Line::plain).collect();
        lines.push(Line::plain(
            "The sound and the settings below, and the doctor, work with stable, with any lazer and on any desktop.",
        ));
        lines
    }

    /// Where the user is: the whole session, one of its columns, or the frames in it.
    fn path(&self) -> Vec<Line> {
        if !self.interactive {
            return Vec::new();
        }
        let mut names = ["Whole session", "One column", "Single frames"].map(str::to_owned);
        let mut current = 0;
        if let Some(selection) = self.selection {
            current = if self.zoomed { 2 } else { 1 };
            let candles = self.candles();
            if let Some(column) = candles.column(selection.second) {
                let first = candles.list[column].first;
                let from = self.clock(first * 1_000_000);
                let to = self.clock((first + candles.seconds) * 1_000_000);
                names[1] = format!("{from} to {to}");
            }
            if self.zoom.doubled > 0 {
                let ms = self.zoom.column_us(self.session) as f32 / 1000.;
                names[2] = if ms < 10. {
                    format!("{ms:.1} ms per column")
                } else {
                    format!("{ms:.0} ms per column")
                };
            }
        }
        let mut line = Line::plain(" ");
        for (i, name) in names.into_iter().enumerate() {
            if i > 0 {
                line.push(" › ", DIM);
            }
            let style = match i {
                _ if i == current => BLOCK,
                _ if i < current => PLAIN,
                _ => DIM,
            };
            line.push(format!(" {name} "), style);
        }
        if current > 0 && line.width() + 15 <= self.width {
            line.push("     ", PLAIN);
            line.push(" Esc ", BLOCK);
            line.push(" back", PLAIN);
        }
        vec![line, Line::new()]
    }

    /// The top of the charts with tearing, in milliseconds, if that is lower than this one, which has
    /// room for whole refreshes. The latency can be far shorter than those then.
    fn fitted_top(&self, usual: f32) -> Option<f32> {
        const TOPS: [f32; 14] = [
            1., 2., 3., 4., 6., 8., 10., 12., 16., 20., 24., 32., 40., 60.,
        ];
        let session = self.session;
        if !session.summary.is_tearing() || session.is_mixed() {
            return None;
        }
        let needed = session.median_latency()? * 2.5;
        let top = TOPS.into_iter().find(|top| *top >= needed)?;
        (top < usual).then_some(top)
    }

    fn heights_around<'b>(
        &self,
        columns: impl Iterator<Item = (&'b Histogram, bool)>,
    ) -> Option<Heights> {
        if !self.fitted {
            return None;
        }
        Heights::around(&columns.collect::<Vec<_>>())
    }

    fn chart(&self, candles: &Candles, rows: usize) -> Vec<Line> {
        let (has_axis, rows) = (rows > 0, rows.max(1));
        let session = self.session;
        // The user can change the mode in between, and each column has the line of its own.
        let refreshes_us = candles.list.iter().map(|candle| candle.refresh_us);
        let slowest = refreshes_us.clone().max();
        let refresh = slowest.map_or(session.output.refresh(), |us| us as f32 / 1000.);
        let from = if session.full() {
            "  Picture latency"
        } else {
            "  Latency, from when a frame is ready to the screen"
        };
        let seconds = plural(candles.seconds as u32, "second");
        let frames = candles.list.iter().map(|candle| candle.frames).max();
        let frames = thousands(frames.unwrap_or(0).into());
        let more = format!(", up to {frames} frames combined");
        let around = self.heights_around(candles.list.iter().map(|c| (&c.latency, !c.outside)));
        let from = titled(from, around);
        let mut lines = vec![self.chart_title(&from, &seconds, &more)];
        // On the right of the chart, above and below the line of one refresh.
        let is_gray = candles.list.iter().any(|c| c.outside && c.frames > 0);
        let mut cursor = Line::new();
        let selected = self.selection.and_then(|s| candles.column(s.second));
        if let Some(column) = selected {
            let first = candles.list[column].first;
            let from = self.clock(first * 1_000_000);
            let to = self.clock((first + candles.seconds) * 1_000_000);
            let frames = plural(candles.list[column].frames, "frame");
            self.push_cursor(
                &mut cursor,
                LEFT + column,
                &[
                    &format!("{from} to {to}, {frames} combined"),
                    &format!("{from} to {to}"),
                ],
            );
        }
        lines.push(cursor);

        let mut refreshes = 1;
        while session.median_latency().unwrap_or(0.) > 1.2 * refresh * refreshes as f32 {
            refreshes *= 2;
        }
        let fitted = self.fitted_top(2. * refresh * refreshes as f32);
        let all = Heights::to(fitted.unwrap_or(2. * refresh * refreshes as f32));
        let heights = around.unwrap_or(all);
        let usual = session.median_latency().unwrap_or(0.);
        let columns: Vec<_> = candles
            .list
            .iter()
            .map(|c| candle_cells(&c.latency, usual, heights, rows))
            .collect();
        let colors: Vec<_> = candles.list.iter().map(|c| c.bar_style()).collect();
        // With tearing, there is no line of a refresh, and a chart of a few rows has no room for it.
        let has_line = fitted.is_none() && rows > 2;
        let row_of = |us: u32| {
            let ms = us as f32 / 1000. * refreshes as f32;
            (heights.has(ms) && has_line).then(|| heights.row(ms, rows))
        };
        let hz = |us: u32| (1e6 / us.max(1) as f32).round() as u32;
        let refreshes_us = refreshes_us.filter(|_| has_line);
        let modes: BTreeMap<u32, u32> = refreshes_us.map(|us| (hz(us), us)).collect();
        let what = match refreshes {
            1 => "one refresh".to_owned(),
            n => format!("{n} refreshes"),
        };
        for row in (0..rows).rev() {
            let here: Vec<_> = modes
                .iter()
                .filter(|(_, us)| row_of(**us) == Some(row))
                .collect();
            let mut line = match here.first() {
                Some((_, us)) => axis_at(**us as f32 / 1000. * refreshes as f32),
                None => axis(row, heights, rows),
            };
            for (i, (cells, style)) in columns.iter().zip(&colors).enumerate() {
                let on_line = row_of(candles.list[i].refresh_us) == Some(row);
                match cells[row] {
                    ' ' if selected == Some(i) => line.push(
                        cursor_cell(cells, row),
                        Style {
                            bold: true,
                            ..*style
                        },
                    ),
                    ' ' if on_line => line.push("┄", DIM),
                    cell => line.push(cell, *style),
                }
            }
            if !here.is_empty() {
                let rates: Vec<_> = here.iter().map(|(hz, _)| format!("{hz} Hz")).collect();
                let rates = rates.join(" and ");
                match modes.len() {
                    1 => self.push_fitting(&mut line, &[&format!("  {what}")]),
                    _ => {
                        let long = format!("  {what} at {rates}");
                        self.push_fitting(&mut line, &[&long, &format!("  {rates}")]);
                    }
                }
            } else if row == 1 && rows > 4 && is_gray {
                self.push_fitting(&mut line, &["  gray: outside of maps, not counted"]);
            }
            lines.push(line);
        }
        let count = candles.list.len();
        if has_axis {
            let axis = format!("{:>LEFT$}{}", "┼", "─".repeat(count));
            lines.push(Line::styled(axis, DIM));
        }

        let strip = |name: &str, label: &str, cell: &dyn Fn(&Candle) -> (char, Style)| {
            let mut line = Line::plain(format!("{name:>12} │"));
            for candle in &candles.list {
                let (cell, style) = if candle.frames == 0 {
                    (' ', PLAIN)
                } else {
                    cell(candle)
                };
                // The sound matters as much outside of maps.
                let dim = candle.outside && name != "xrun risk";
                line.push(cell, if dim { DIM } else { style });
            }
            if LEFT + candles.list.len() + LABELS <= self.width {
                line.push(format!("  {label}"), DIM);
            }
            line
        };
        lines.push(strip(
            "stutter",
            "how long the worst one was, in refreshes, + is over 9",
            &|candle| {
                let cell = match candle.stay() {
                    0 => return ('·', DIM),
                    stay @ 1..=9 => (b'0' + stay as u8) as char,
                    _ => '+',
                };
                let style = if candle.is_only_menu() {
                    DIM
                } else {
                    candle.stutter_style()
                };
                (cell, style)
            },
        ));
        // Only the ones which are in the list below.
        let summary = &self.session.summary;
        if summary.lost > 0 || summary.frames == 0 {
            lines.push(strip("cause", "first letter of a line below", &|candle| {
                let is_outside = candle.outside && summary.frames > 0;
                let counts = !is_outside && !candle.is_only_menu() && !candle.only_after_break;
                let cause = candle.cause().filter(|_| counts);
                let letter = cause.and_then(|cause| cause.name().chars().next());
                (letter.unwrap_or(' '), PLAIN)
            }));
        }
        if self.shows_scanout() {
            let columns = candles.list.iter().map(|candle| {
                let scanout = Scanout::of(
                    candle.frames,
                    candle.composited,
                    candle.torn,
                    if self.tears_when_late() {
                        candle.tore_late
                    } else {
                        0
                    },
                );
                (scanout, candle.outside)
            });
            lines.push(self.scanout_line(columns));
        }
        if self.session.sound().is_some() {
            lines.push(strip(
                "xrun risk",
                RISK_LEGEND,
                &|candle| match candle.xrun_risk {
                    None if candle.cut_outs == 0 => (' ', PLAIN),
                    risk => risk_cell(candle.cut_outs > 0, risk.unwrap_or(1.)),
                },
            ));
        }
        lines.push(self.time_axis(candles));
        lines
    }

    /// Only niri tells. The row is also there if all is well, as no row would look like not measured.
    fn shows_scanout(&self) -> bool {
        self.session.without_niri.is_none() && self.session.has_frames()
    }

    /// Whether niri tells which frames were torn. Older versions do not.
    fn knows_torn(&self) -> bool {
        let summaries = [&self.session.summary, &self.session.outside];
        summaries.iter().any(|summary| summary.torn.is_some())
    }

    /// Whether only late frames tore.
    fn tears_when_late(&self) -> bool {
        let summaries = [&self.session.summary, &self.session.outside];
        summaries.iter().any(|summary| summary.tore_late() > 0)
            && !summaries.iter().any(|summary| summary.is_tearing())
    }

    /// The row for columns, and whether each is outside of maps.
    fn scanout_line(&self, columns: impl Iterator<Item = (Option<Scanout>, bool)>) -> Line {
        let mut line = Line::plain(format!("{:>12} │", "scanout"));
        for (column, outside) in columns {
            let (mark, style) = column.map_or((' ', PLAIN), Scanout::look);
            line.push(mark, if outside { DIM } else { style });
        }
        let label = if self.tears_when_late() {
            LATE_LEGEND
        } else if self.knows_torn() {
            "  ╱ tearing (great)   ▪ direct (good)   ■ composited (bad)"
        } else {
            "  ▪ direct (good)   ■ composited (bad)"
        };
        if line.width() + label.chars().count() <= self.width {
            line.push(label, DIM);
        }
        line
    }

    fn time_axis(&self, candles: &Candles) -> Line {
        let mut line = Line::new();
        line.pad_to(LEFT);
        let mut last_minute = None;
        for (i, candle) in candles.list.iter().enumerate() {
            let time = self.clock((candle.first + candles.seconds - 1) * 1_000_000);
            let minute = time[..5].to_owned();
            let text = if i == 0 {
                self.clock(candle.first * 1_000_000)
            } else {
                minute.clone()
            };
            let new = last_minute.as_ref() != Some(&minute);
            let gap = if i == 0 { 0 } else { 2 };
            if new && LEFT + i >= line.width() + gap && LEFT + i + text.len() <= self.width {
                line.pad_to(LEFT + i);
                line.push(text, DIM);
            }
            last_minute = Some(minute);
        }
        line
    }

    /// As high as in the column with the most lines, so that what is below does not move between columns.
    fn padded_stutter(&self, candles: &Candles) -> Vec<Line> {
        let mut lines = self.stutter(candles);
        if let Some(selection) = self.selection {
            // Also the ones outside of the screen, which can come in with the next key.
            let all = Candles::all(self.session, self.width, self.zoom);
            let columns = all.list.iter().filter(|candle| candle.stutters > 0);
            let heights = columns.take(300).map(|candle| {
                let selection = Some(Selection {
                    second: candle.first,
                    ..selection
                });
                View { selection, ..*self }.stutter(&all).len()
            });
            let height = heights.max().unwrap_or(0).max(lines.len());
            lines.resize(height, Line::new());
        }
        lines
    }

    fn stutter(&self, candles: &Candles) -> Vec<Line> {
        let of_candle;
        let mut lines = Vec::new();
        let selected = self.selection.and_then(|s| candles.column(s.second));
        let summary = if let Some(column) = selected {
            let candle = &candles.list[column];
            of_candle = self.summary_of(candles, column);
            let text = format!(
                "{} combined, {}",
                plural(candle.frames, "frame"),
                match candle.stutters {
                    0 => "no stutter".to_owned(),
                    n => {
                        let longest = of_candle.causes.iter().filter_map(|cause| cause.longest);
                        let longest = longest.map(|frame| frame.gap / 1000).max();
                        let up_to = if n == 1 { "" } else { "up to " };
                        let stayed = longest.map(|ms| {
                            format!(": the picture before stayed on screen for {up_to}{ms} ms")
                        });
                        let stutters = plural(n, "stutter");
                        format!("{stutters}{}", stayed.unwrap_or_default())
                    }
                }
            );
            let start = Line::styled("  This column", BOLD).with("   ", PLAIN);
            lines.extend(self.wrapped(start, "", 16, &text, PLAIN));
            let mut line = lines.pop().unwrap_or_default();
            let mut more = |text: String, style: Style| {
                line.push(",", PLAIN);
                if line.width() + 1 + text::width(&text) + 1 > self.width {
                    lines.push(std::mem::take(&mut line));
                    line.pad_to(16);
                } else {
                    line.push(" ", PLAIN);
                }
                line.push(text, style);
            };
            if candle.outside {
                more("outside of maps: not counted".to_owned(), DIM);
            }
            let times = candle.first * 1_000_000..(candle.first + candles.seconds) * 1_000_000;
            let drift = self.session.offsets.farthest_in(times);
            if let Some(drift) = drift
                .map(|drift| drift.total())
                .filter(|ms| ms.abs() >= 0.5)
            {
                let side = if drift > 0. { "later" } else { "earlier" };
                more(
                    format!("offset {:.1} ms {side} than usual", drift.abs()),
                    offset_style(drift),
                );
            }
            if candle.cut_outs > 0 {
                let cuts = plural(candle.cut_outs, "time");
                let text = format!("the sound cut out {}{cuts}", at_least(candle.cut_outs));
                more(text, color(Color::Worst));
            }
            lines.push(line);
            if candle.stay() == 0 && candle.cut_outs == 0 && !candle.outside {
                let warn = color(Color::Warn);
                let slow = self.outliers_of(candle);
                let is_late = candle.xrun_risk.is_some_and(|risk| risk >= 1.);
                let (text, style) = match candle.frames {
                    0 => ("no frames here".to_owned(), DIM),
                    _ if is_late => (
                        "the sound was written too late at least once, so it can crackle"
                            .to_owned(),
                        warn,
                    ),
                    all if is_often(slow, all) => {
                        let slow = thousands(slow.into());
                        let text =
                            format!("{slow} frames were much slower than usual, see the steps");
                        (text, warn)
                    }
                    1 => ("no issue found in this frame".to_owned(), DIM),
                    _ => {
                        let text = "no issues found, the steps of the slowest frame are below";
                        (text.to_owned(), DIM)
                    }
                };
                lines.push(Line::styled(format!("  └─ {text}"), style));
            }
            &of_candle
        } else {
            let summary = &self.session.summary;
            let refreshes = thousands(summary.refreshes.round() as u64);
            let text = if summary.lost == 0 {
                format!("none in {refreshes} refreshes")
            } else if self.session.output.vrr {
                let frames = thousands(u64::from(summary.frames));
                format!("{} of {frames} frames came late", summary.count)
            } else {
                format!(
                    "{} in {refreshes} refreshes",
                    plural(summary.count, "frame")
                )
            };
            lines.push(Line::styled("  Stutter", BOLD).with(format!("   {text}"), PLAIN));
            if summary.old > 0 {
                let share = summary.old as f32 * 100. / summary.frames.max(1) as f32;
                let count = plural(summary.old, "frame");
                let share = if share < 0.1 {
                    String::new()
                } else {
                    format!(" ({share:.1} %)")
                };
                let text = format!(
                    "{count}{share} waited a refresh longer than the others, so the latency jumped"
                );
                let start = Line::styled("  Jumps", BOLD).with("     ", PLAIN);
                lines.extend(self.wrapped(start, "", 12, &text, PLAIN));
            }
            &self.session.summary
        };

        let causes = summary.sorted();
        let mut tip_shown = false;
        for (i, (cause, of_cause)) in causes.iter().enumerate() {
            let last = i + 1 == causes.len();
            let share = of_cause.lost as f32 * 100. / summary.lost.max(1) as f32;
            let (text, tip) = self.explain(*cause, of_cause);
            let mut line = Line::plain(if last { "  └─ " } else { "  ├─ " });
            line.push(format!("{share:>3.0}%  "), PLAIN);
            line.push(format!("{:<17}", cause.name()), BOLD);
            let rail = if last { "   " } else { "  │" };
            lines.extend(self.wrapped(line, rail, 28, &text, PLAIN));
            if let Some(tip) = tip.filter(|_| !tip_shown) {
                tip_shown = true;
                let mut line = Line::plain(rail);
                line.pad_to(12);
                let tip = format!("💡 {tip}");
                lines.extend(self.wrapped(line, rail, 15, &tip, color(Color::Tip)));
            }
        }
        lines
    }

    /// A step which takes longer at a regular distance. It hides in all other numbers.
    /// The refreshes which VRR made longer, and who was late. They are no stutter.
    fn stretched(&self) -> Vec<Line> {
        let summary = &self.session.summary;
        let count = |steps: std::ops::Range<usize>| summary.stretched[steps].iter().sum::<u32>();
        let all = count(0..STEPS);
        if all == 0 {
            return Vec::new();
        }
        let niri = count(NIRI..WAITS_FOR_SCREEN);
        let who = [
            (count(0..NIRI), "before niri"),
            (niri, "in niri"),
            (count(WAITS_FOR_SCREEN..STEPS), "after niri"),
        ];
        let who = who.into_iter().filter(|(count, _)| *count > 0);
        let who = who.map(|(count, name)| format!("{} {name}", thousands(count.into())));
        let text = format!(
            "{} {} stretched by {:.2} ms or more, up to {:.2} ms. Late: {}",
            thousands(all.into()),
            if all == 1 { "refresh" } else { "refreshes" },
            STRETCHED as f32 / 1000.,
            summary.most_stretched as f32 / 1000.,
            who.collect::<Vec<_>>().join(", ")
        );
        let line = Line::styled("  VRR", BOLD).with("       ", PLAIN);
        let style = if is_often(niri, all) {
            color(Color::Warn)
        } else {
            PLAIN
        };
        self.wrapped(line, "", 12, &text, style)
    }

    fn regular_peaks(&self) -> Vec<Line> {
        let Some((step, rhythm)) = self.session.regular_peaks() else {
            return Vec::new();
        };
        let time = match rhythm.time {
            us @ ..1_000_000 => format!("{} ms", us / 1000),
            us => format!("{:.1} s", us as f32 / 1e6),
        };
        let often = if rhythm.by_frames {
            format!("{} frames ({time})", rhythm.frames)
        } else {
            time
        };
        // The driver counts 1024 batches of work: 3 per frame of the patched lazer, else 2.
        let nvidia = step == TO_NIRI && matches!(rhythm.frames, 335..=343 | 505..=514);
        let why = if nvidia && rhythm.by_frames {
            "NVIDIA's driver, so turn on NVIDIA stutter fix in the launcher"
        } else if (UPDATES..TO_NIRI).contains(&step) {
            "this can be sliders which appear, a timer, the driver or another program"
        } else {
            "this can be a timer, the driver or another program"
        };
        let (name, extra) = (STEP_NAMES[step], rhythm.extra);
        let text = format!("💡 often every {often}, \"{name}\" takes {extra:.1} ms longer: {why}");
        let line = Line::styled("  Regular peaks", BOLD).with("   ", PLAIN);
        self.wrapped(line, "", 21, &text, color(Color::Tip))
    }

    /// Whether the circles kept their distance to the song.
    fn offset_drift(&self) -> Vec<Line> {
        let Some(stability) = self.session.offsets.stability() else {
            return Vec::new();
        };
        let most = stability.most;
        let text = if most < 1. {
            format!(
                "none, the offset stayed within {:.1} ms in each map",
                most.max(0.1)
            )
        } else {
            let what = if stability.by_song {
                "the song clock shifted"
            } else {
                "the picture latency changed"
            };
            let at = self.clock(stability.farthest.time);
            format!(
                "{most:.1} ms in the worst map, most at {at}: {what}. Usual in a map: {:.1} ms",
                stability.usual
            )
        };
        let line = Line::styled("  Offset drift", BOLD).with("   ", PLAIN);
        self.wrapped(line, "", 17, &text, offset_style(most))
    }

    /// What happened outside of maps, which no other number contains.
    fn outside(&self) -> Vec<Line> {
        let outside = &self.session.outside;
        if outside.frames == 0 {
            return Vec::new();
        }
        let freezes = &outside.causes[Cause::Freeze as usize];
        let mut text = match freezes.longest {
            Some(longest) => {
                let (gap, at) = (longest.gap / 1000, self.clock(longest.shown));
                let freezes = plural(freezes.count, "freeze");
                format!("{freezes}, the longest {gap} ms at {at}")
            }
            None => "no freezes".to_owned(),
        };
        text.push_str(" (not counted anywhere else)");
        let start = Line::styled("  Outside of maps", BOLD).with("   ", PLAIN);
        self.wrapped(start, "", 20, &text, PLAIN)
    }

    /// The stutter in some seconds. The stutter after a break counts here.
    fn summary_of(&self, candles: &Candles, column: usize) -> Summary {
        let mut summary = Summary::default();
        for mut frame in candles.frames(self.session, column, None) {
            frame.after_break = false;
            summary.add(&frame);
        }
        summary
    }

    /// What happened, and what the user can do.
    fn explain(&self, cause: Cause, summary: &CauseSummary) -> (String, Option<String>) {
        let refresh = self.session.output.refresh();
        let normal = self.session.median_steps().unwrap_or_default();
        let Some(longest) = summary.longest else {
            return (String::new(), None);
        };
        let slowest = summary.slowest.map_or(0., |(slowest, _)| slowest);
        let average = summary.sum / summary.count.max(1) as f32;
        let gap = longest.gap as f32 / 1000.;
        match cause {
            Cause::Freeze => {
                let at = self.clock(longest.shown);
                let mut text = if summary.count == 1 {
                    format!("no new frame for {gap:.0} ms at {at}")
                } else {
                    format!("{} times, the longest {gap:.0} ms at {at}", summary.count)
                };
                text.push_str(&format!(", {}", freeze_reason(&longest)));
                (text, None)
            }
            Cause::Gpu => {
                let text = if average > refresh * 0.9 {
                    format!("frames took {average:.2} ms, a refresh is {refresh:.2}")
                } else {
                    let usual = normal[GPU];
                    format!("up to {slowest:.2} ms for a frame, usually {usual:.2}")
                };
                match self.gpu_reason(normal[GPU], slowest) {
                    Some(reason) => (format!("{text}: {reason}"), self.gpu_tip()),
                    None => (text, None),
                }
            }
            Cause::Cpu => {
                let steps = summary.slowest.map(|(_, frame)| frame.steps());
                let steps = steps.unwrap_or_default();
                let (what, usual) = if steps[UPDATES] > steps[DRAWS] {
                    ("update", normal[UPDATES])
                } else {
                    ("draw", normal[DRAWS])
                };
                let text = format!("up to {slowest:.2} ms to {what} a frame, usually {usual:.2}");
                match self.cpu_reason(usual, slowest) {
                    Some(reason) => (format!("{text}: {reason}"), self.cpu_tip()),
                    None => {
                        let held = summary.slowest.and_then(|(_, frame)| frame.held);
                        let worked = held.is_some_and(|held| held.why == Why::Worked);
                        let reason = if worked {
                            "just a heavy frame"
                        } else {
                            "reason unknown"
                        };
                        (format!("{text}: {reason}"), None)
                    }
                }
            }
            Cause::Game => (format!("no new frame in time, for up to {gap:.0} ms"), None),
            Cause::Niri => {
                let usual = normal[RENDERS];
                let text = if slowest > usual * 1.5 + 0.1 {
                    format!("it rendered for up to {slowest:.2} ms, usually {usual:.2}")
                } else {
                    let frames = plural(summary.count, "frame");
                    format!("{frames} ready in time, but niri showed them later")
                };
                (text, None)
            }
            Cause::Handover => {
                let usual = normal[TO_NIRI];
                let text = format!(
                    "finished, but niri got it up to {slowest:.2} ms later, usually {usual:.2}"
                );
                (text, None)
            }
            Cause::Display => {
                let frames = plural(summary.count, "frame");
                let text = match self.session.without_niri {
                    Some(_) => format!(
                        "{frames} finished in time, but the desktop or the display showed them later"
                    ),
                    None => format!("{frames} shown late although niri was in time"),
                };
                let tip = "press d to check the settings";
                let has_tip = self.interactive && self.doctor_tips() > 0;
                (text, has_tip.then(|| tip.to_owned()))
            }
            Cause::Waited | Cause::Collected | Cause::Blocked => {
                let held = summary.slowest.and_then(|(_, frame)| frame.held);
                let text = held.map(|held| held_text(&held, "up to "));
                let text = text.unwrap_or_default();
                if cause == Cause::Waited {
                    let (reason, tip) = self.who_had_the_cpu();
                    (format!("{text}: {reason}"), tip)
                } else {
                    (text, None)
                }
            }
            Cause::Missed => {
                let frames = plural(summary.count, "frame");
                let mut reasons: Vec<_> = LateReason::ALL
                    .into_iter()
                    .map(|reason| (summary.late[reason as usize], reason.name()))
                    .filter(|(count, _)| *count > 0)
                    .collect();
                reasons.sort_by_key(|(count, _)| std::cmp::Reverse(*count));
                if reasons.is_empty() {
                    let text = format!("{frames} missed the refresh, although no step was slow");
                    return (text, None);
                }
                let latest = summary.latest as f32 / 1000.;
                let reasons: Vec<_> = reasons
                    .into_iter()
                    .map(|(count, name)| format!("{name} ({count})"))
                    .collect();
                let reasons = reasons.join(", ");
                let text = format!("{frames}, up to {latest:.2} ms later than planned: {reasons}");
                (text, None)
            }
            Cause::Unknown => {
                let frames = plural(summary.count, "frame");
                (format!("{frames} came late, no step was slow"), None)
            }
        }
    }

    /// The clock in the seconds with stutter of this cause, and in the others.
    fn clock_change(
        &self,
        cause: Cause,
        clock: impl Fn(&Second) -> Option<u32>,
    ) -> Option<(u32, u32)> {
        let average = |late: bool| {
            let seconds = self.session.seconds.iter();
            let clocks: Vec<u32> = seconds
                .filter(|second| (second.lost[cause as usize] > 0) == late)
                .filter_map(&clock)
                .collect();
            let sum: u64 = clocks.iter().map(|mhz| u64::from(*mhz)).sum();
            (!clocks.is_empty()).then(|| (sum / clocks.len() as u64) as u32)
        };
        let (late, good) = (average(true)?, average(false)?);
        (late as f32 <= good as f32 * 0.85).then_some((late, good))
    }

    /// What had the CPU when the game waited for one, and what to do about it. Only a trace with root
    /// rights can prove it.
    fn who_had_the_cpu(&self) -> (String, Option<String>) {
        let wifi = self.session.check("Wi-Fi");
        if let Some(check) = wifi.filter(|check| check.status == "warn") {
            let command = check.hint.lines().next().and_then(|line| {
                let (_, command) = line.split_once(": ")?;
                Some(format!("turn off Wi-Fi power saving: {command}"))
            });
            return ("probably the Wi-Fi driver had it".to_owned(), command);
        }
        let suspects = self.session.suspects.iter().map(|suspect| {
            let kernel = if suspect.kernel { " in the kernel" } else { "" };
            let turn = suspect.turn_us as f32 / 1000.;
            format!("{}{kernel} ({turn:.1} ms at a time)", suspect.name)
        });
        let suspects: Vec<_> = suspects.collect();
        if suspects.is_empty() {
            return ("the kernel or another program had it".to_owned(), None);
        }
        (format!("maybe {} had it", suspects.join(" or ")), None)
    }

    fn gpu_reason(&self, usual: f32, slowest: f32) -> Option<String> {
        let clock = |second: &Second| second.clocks.as_ref()?.gpu_mhz;
        if let Some((late, good)) = self
            .clock_change(Cause::Gpu, clock)
            .filter(|(late, good)| clock_explains(usual, slowest, *late, *good))
        {
            let (late, good) = (thousands(late.into()), thousands(good.into()));
            let hot = hot(self.session.hottest.1);
            return Some(format!(
                "it ran at {late} MHz, at {good} MHz otherwise{hot}"
            ));
        }
        self.gpu_suspect(self.clocks_during(Cause::Gpu))
            .map(|_| "probably its power level, auto lets it clock down".to_owned())
    }

    fn cpu_reason(&self, usual: f32, slowest: f32) -> Option<String> {
        let clock = |second: &Second| second.clocks.as_ref()?.cpu_mhz;
        if let Some((late, good)) = self
            .clock_change(Cause::Cpu, clock)
            .filter(|(late, good)| clock_explains(usual, slowest, *late, *good))
        {
            let (late, good) = (thousands(late.into()), thousands(good.into()));
            let hot = hot(self.session.hottest.0);
            return Some(format!(
                "it ran at {late} MHz, at {good} MHz otherwise{hot}"
            ));
        }
        self.cpu_suspect(self.clocks_during(Cause::Cpu))
            .map(|suspect| format!("probably {suspect}"))
    }

    /// The clocks and settings when frames were late from this cause. The ones of now can differ:
    /// gamemode sets the governor back when the game closes.
    fn clocks_during(&self, cause: Cause) -> Option<&Clocks> {
        let seconds = self.session.seconds.iter().rev();
        seconds
            .filter(|second| second.lost[cause as usize] > 0)
            .find_map(|second| second.clocks.as_ref())
    }

    /// The setting which can make the GPU slow.
    fn gpu_suspect(&self, clocks: Option<&Clocks>) -> Option<&'static str> {
        let level = clocks?.gpu_level.as_deref()?;
        (level == "auto").then_some("the auto power level: the GPU clocks down")
    }

    /// The setting which can make the CPU slow.
    fn cpu_suspect(&self, clocks: Option<&Clocks>) -> Option<String> {
        let clocks = clocks?;
        let governor = clocks.governor.as_deref()?;
        let driver = clocks.cpu_driver.as_deref().unwrap_or_default();
        // These drivers pick the clock by the energy preference.
        let by_preference = matches!(driver, "intel_pstate" | "amd-pstate-epp");
        match (governor, clocks.energy_preference.as_deref()) {
            ("performance", _) => None,
            (_, Some(preference @ ("power" | "balance_power"))) => Some(format!(
                "the {preference} setting: the CPU clocks up slowly"
            )),
            ("powersave", _) if by_preference => None,
            ("powersave", _) => {
                Some("the powersave governor: the CPU keeps its lowest clock".to_owned())
            }
            _ => Some(format!("the {governor} governor: the CPU clocks up slowly")),
        }
    }

    /// How to change the setting which made the GPU slow, unless the settings were good.
    fn gpu_tip(&self) -> Option<String> {
        self.gpu_suspect(self.clocks_during(Cause::Gpu))?;
        Some(self.tip_of("GPU clocks", GPU_TIP))
    }

    fn cpu_tip(&self) -> Option<String> {
        self.cpu_suspect(self.clocks_during(Cause::Cpu))?;
        Some(self.tip_of("CPU clocks", CPU_TIP))
    }

    /// The doctor knows the exact file, for example.
    fn tip_of(&self, check: &str, otherwise: &str) -> String {
        let hint = self.session.check(check).map(|check| check.hint.as_str());
        let command = hint
            .and_then(|hint| hint.lines().find(|line| line.contains("sudo tee")))
            .map(|line| line.trim_start_matches("while the game runs:").trim());
        format!("while lazer runs: {}", command.unwrap_or(otherwise))
    }

    /// Why the steps of lazer are not known, if they are not.
    fn lazer_unknown(&self) -> Option<&'static str> {
        let session = self.session;
        if session.full() || !session.is_osu() {
            return None;
        }
        // "Version" is in older recordings.
        let build = session.check("Game").or(session.check("Version"));
        let build = build.map(|check| &check.detail[..]);
        Some(if session.is_stable() {
            "unknown: only lazer can tell"
        } else if session.log().0 {
            "unknown: lazer must run on Wayland with OpenGL"
        } else if build.is_some_and(|build| {
            ["[+log", "-frame-log", "-source"]
                .iter()
                .any(|name| build.contains(name))
        }) {
            "unknown: use \"Launch with live view\""
        } else {
            "unknown: requires patched lazer with +log"
        })
    }

    fn unknown_step(prefix: &str, name: &str, why: &str) -> Line {
        let name = format!("{prefix}{name}");
        Line::styled(format!("  {name:<26}{:>8}   {why}", "?"), DIM)
    }

    /// The top of the tree without the steps of lazer.
    fn unknown_lazer(why: &str) -> Vec<Line> {
        let mut lines = vec![
            Self::unknown_step("", "picture latency", ""),
            Self::unknown_step("├─ ", STEP_NAMES[WAITS_FOR_UPDATE], ""),
            Self::unknown_step("├─ ", "lazer", why),
        ];
        for (i, name) in STEP_NAMES[..TO_NIRI].iter().enumerate().skip(UPDATES) {
            let prefix = if i + 1 == TO_NIRI {
                "│  └─ "
            } else {
                "│  ├─ "
            };
            lines.push(Self::unknown_step(prefix, name, ""));
        }
        lines.push(Self::unknown_step("├─ ", STEP_NAMES[TO_NIRI], ""));
        lines
    }

    /// The steps below `AFTER_GPU`.
    fn unknown_compositor() -> Vec<Line> {
        let last = COMPOSITOR_STEPS.len() - 1;
        let steps = COMPOSITOR_STEPS.iter().enumerate();
        steps
            .map(|(i, name)| {
                let prefix = if i == last {
                    "   └─ "
                } else {
                    "   ├─ "
                };
                let why = if i == 0 {
                    "unknown: requires patched niri"
                } else {
                    ""
                };
                Self::unknown_step(prefix, name, why)
            })
            .collect()
    }

    /// The steps of all frames, one after the other, and how much longer each one can take.
    fn all_steps(&self) -> Vec<Line> {
        let session = self.session;
        let spread = session.main_spread();
        let Some(medians) = session.median_steps() else {
            return Vec::new();
        };
        let full = session.full();
        let first = if full { 0 } else { NIRI };
        let sum = |range: std::ops::Range<usize>| medians[range].iter().sum::<f32>();
        let of_steps = spread.steps.each_ref().map(Numbers::of);
        let of_niri = Numbers::of(&spread.niri);
        let root = if full {
            Numbers::of(&spread.total).calculated(true)
        } else {
            of_niri
        };
        let total = root.median;

        let unknown = self.lazer_unknown();
        let mut rows = Vec::new();
        if full {
            rows.push(("", "picture latency", root, None));
        } else if unknown.is_some() {
            rows.push(("└─ ", "niri (compositor)", root, None));
        } else {
            rows.push(("", "ready to monitor", root, None));
        }
        let end = shown_steps(spread);
        let has_blanking = full && end == STEPS;
        let last_of_niri = if has_blanking { end - 2 } else { end - 1 };
        for i in first..end {
            if session.without_niri.is_some() && i >= TO_NIRI {
                if i == WAITS_FOR_SCREEN {
                    rows.push(("└─ ", AFTER_GPU, of_steps[i], Some(i)));
                }
                continue;
            }
            if full && i == NIRI {
                let prefix = if has_blanking { "├─ " } else { "└─ " };
                let numbers = Numbers::of(&spread.compositor);
                rows.push((prefix, "niri (compositor)", numbers, None));
            }
            if full && i == UPDATES {
                rows.push(("├─ ", "lazer", Numbers::of(&spread.osu), None));
            }
            let last = i == last_of_niri || i == TO_NIRI - 1;
            let prefix = match (full || unknown.is_some(), i < TO_NIRI, last) {
                _ if i == TO_NIRI || i == WAITS_FOR_UPDATE => "├─ ",
                _ if has_blanking && i == BLANKING => "└─ ",
                (true, _, false) if has_blanking => "│  ├─ ",
                (true, _, true) if has_blanking => "│  └─ ",
                (false, _, false) => "├─ ",
                (false, _, true) => "└─ ",
                (true, true, false) => "│  ├─ ",
                (true, true, true) => "│  └─ ",
                (true, false, false) => "   ├─ ",
                (true, false, true) => "   └─ ",
            };
            let name = match i {
                WAITS_FOR_UPDATE => self.wait_name(medians[i], session.summary.is_tearing()),
                _ => STEP_NAMES[i],
            };
            let numbers = of_steps[i]
                .calculated(i == WAITS_FOR_UPDATE)
                .too_long(self.is_too_long(i, medians[i]));
            rows.push((prefix, name, numbers, Some(i)));
        }

        let columns = self.width.saturating_sub(self.bars_left() + 2);
        let columns = columns.clamp(WATERFALL, SUMMARY);
        let start = |step: Option<usize>| step.map_or(0., |i| sum(first..i));
        let ends = rows
            .iter()
            .enumerate()
            .filter(|(row, (.., step))| *row == 0 || step.is_some())
            .map(|(_, (_, _, numbers, step))| start(*step) + numbers.slow);
        // So that a few freezes do not make everything else tiny.
        let end = ends.fold(total, f32::max).min(total * 2.5).max(0.01);
        let left = self.bars_left();
        let scale = Scale { end, left, columns };

        let which = match (session.is_mixed(), session.summary.is_tearing()) {
            (false, _) => "all frames",
            (true, true) => "the frames with tearing",
            (true, false) => "the frames without tearing",
        };
        // The names of the columns are between the legend and the bars, which look alike.
        let [apart_total, apart_osu, apart_niri] =
            spread.apart.map(|us| apart(us.map(|us| us as f32 / 1000.)));
        let mut heading = Line::styled(format!("  Steps of {which}, ms"), BOLD)
            .with(format!(" {apart_total}"), DIM);
        let legend = "   ━ longer in the slowest 1 %";
        if heading.width() + text::width(legend) <= self.width {
            heading.push(legend, DIM);
        }
        let mut lines = vec![heading, Line::styled(self.number_names(None, None), DIM)];
        lines.extend(unknown.map(Self::unknown_lazer).into_iter().flatten());
        for (row, (prefix, name, numbers, step)) in rows.into_iter().enumerate() {
            let mut line = self.step_line(prefix, name, numbers);
            let (cell, style) = match step {
                None if row == 0 => ("█", PLAIN),
                None => {
                    let apart = if name == "lazer" {
                        &apart_osu
                    } else {
                        &apart_niri
                    };
                    self.push_apart(&mut line, apart);
                    lines.push(line);
                    continue;
                }
                Some(i) if !IS_WORK[i] => ("░", DIM),
                Some(i) if i < NIRI => ("█", color(Color::Osu)),
                Some(_) => ("█", color(Color::Niri)),
            };
            scale.bar(
                &mut line,
                start(step),
                numbers.median,
                numbers.slow,
                cell,
                style,
            );
            lines.push(line);
        }
        if session.without_niri.is_some() {
            lines.extend(Self::unknown_compositor());
        }
        if full {
            if let Some(draws) = self.monitor_draws() {
                for (name, ms, style) in [
                    ("+ reaches screen middle", draws, PLAIN),
                    ("= time until visible", total + draws, BOLD),
                ] {
                    let ms = format!("≈{ms:.2}");
                    lines.push(Line::styled(format!("  {name:<26}{ms:>8}"), style));
                }
                // The EDID is not worth reading for it. Of 143301 EDIDs (21568 models, linuxhw/EDID, January
                // 2026), none has a response time. Of the models with 20 to 39 inches since 2023, 1 of 1949
                // has a video latency.
                let why = "almost no monitor reports it";
                lines.push(Self::unknown_step("+ ", "monitor delay", why));
            }
        }
        lines
    }

    /// The steps of the selected frame.
    fn steps(&self, selection: &Selection) -> Vec<Line> {
        let session = self.session;
        let full = session.full();
        let frame = selection.frame;
        let spread = session.spread_for(&frame);
        let Some(medians) = session.medians_of(spread) else {
            return Vec::new();
        };
        let steps = frame.steps();
        let known = full && frame.full;
        let which = if full && !frame.full {
            "lazer's steps of this frame are missing".to_owned()
        } else {
            let mut text = self.rank(selection).unwrap_or_default();
            text.push_str(&format!("at {}", self.clock_millis(frame.shown)));
            if frame.lost > 0 {
                text.push_str(", after a stutter");
            }
            if !frame.in_map {
                text.push_str(", outside of maps");
            }
            text
        };

        // The usual length of a note. Terminals with less room always have a line for the notes, so that
        // what is below does not move from frame to frame.
        const NOTE: usize = 60;
        let (of_all, all_kept) = self.column_spread(selection).unzip();
        let count = of_all.as_ref().map(|spread| spread.niri.count());
        // The session has only the frames of maps, and a menu is not slow because it differs from them.
        let count = count.filter(|_| all_kept.unwrap_or(false) && frame.in_map);
        let compare = |here: &Histogram, session: &Histogram| InColumn {
            slow: count.map(|_| here.above(self.outliers_from(&Numbers::of(session)))),
            count,
            max: (here.count() > 0).then(|| here.max()),
        };
        let of_column = |numbers: fn(&Spread) -> &Histogram| {
            of_all
                .as_ref()
                .map(|here| compare(numbers(here), numbers(spread)))
        };
        let notes_below = self.width < self.bars_left() + WATERFALL + 4 + NOTE;
        let notes = self.notes(&frame, &medians);
        let notes_fit = !notes_below
            && notes
                .iter()
                .flatten()
                .all(|note| self.bars_left() + WATERFALL + 4 + note.chars().count() <= self.width);

        let of_frame = |of: fn(&Apart) -> u32| {
            apart(frame.apart.as_ref().map(|apart| of(apart) as f32 / 1000.))
        };
        let title = Line::styled("  Steps of a frame, ms", BOLD);
        let title = title.with(format!(" {}   ", of_frame(|apart| apart.total)), DIM);
        let mut lines = self.wrapped(title, "", 25, &which, DIM);
        lines.push(Line::styled(self.number_names(Some("frame"), count), DIM));
        let sum = |steps: &[f32], from: usize| steps[from..].iter().sum::<f32>();
        let first = if full { 0 } else { NIRI };
        let shown_total = known
            .then(|| sum(&steps, 0))
            .or((!full).then(|| sum(&steps, NIRI)));
        let unknown = self.lazer_unknown();
        let (prefix, root) = match (full, unknown) {
            (true, _) => ("", "picture latency"),
            (false, Some(_)) => ("└─ ", "niri (compositor)"),
            (false, None) => ("", "ready to monitor"),
        };
        lines.extend(unknown.map(Self::unknown_lazer).into_iter().flatten());
        let of_niri = Numbers::of(&spread.niri);
        let numbers = if full {
            Numbers::of(&spread.total).calculated(true)
        } else {
            of_niri
        };
        let here = if full {
            of_column(|spread| &spread.total)
        } else {
            of_column(|spread| &spread.niri)
        };
        lines.push(self.step_line(prefix, root, numbers.select(shown_total, here)));

        let mut below = Vec::new();
        let total = sum(&steps, if known { 0 } else { NIRI }).max(0.01);
        let mut start = 0.;
        let mut column = 0;
        let without_niri = session.without_niri.is_some();
        let end = shown_steps(spread);
        let has_blanking = full && end == STEPS;
        let last_of_niri = if has_blanking { end - 2 } else { end - 1 };
        for i in first..end {
            if without_niri && (TO_NIRI..WAITS_FOR_SCREEN).contains(&i) {
                continue;
            }
            if full && (i == UPDATES || i == NIRI) {
                let end = if i == NIRI { BLANKING } else { TO_NIRI };
                let (prefix, name) = if i == UPDATES {
                    ("├─ ", "lazer")
                } else {
                    let prefix = if has_blanking { "├─ " } else { "└─ " };
                    (prefix, "niri (compositor)")
                };
                let (numbers, here) = if i == NIRI {
                    let numbers = Numbers::of(&spread.compositor);
                    (numbers, of_column(|spread| &spread.compositor))
                } else {
                    (Numbers::of(&spread.osu), of_column(|spread| &spread.osu))
                };
                let this = steps[i..end].iter().sum();
                let this = (known || i == NIRI).then_some(this);
                let mut line = self.step_line(prefix, name, numbers.select(this, here));
                let apart = if i == NIRI {
                    of_frame(|apart| apart.niri)
                } else {
                    of_frame(|apart| apart.osu)
                };
                self.push_apart(&mut line, &apart);
                lines.push(line);
            }
            let last = i == last_of_niri || i == TO_NIRI - 1;
            let branch = if last { "└─ " } else { "├─ " };
            let prefix = match (full, i < TO_NIRI) {
                _ if i == TO_NIRI || i == WAITS_FOR_UPDATE => "├─ ".to_owned(),
                _ if has_blanking && i == BLANKING => "└─ ".to_owned(),
                (true, false) if has_blanking => format!("│  {branch}"),
                (false, _) if unknown.is_none() => branch.to_owned(),
                (false, _) => format!("   {branch}"),
                (true, true) => format!("│  {branch}"),
                (true, false) => format!("   {branch}"),
            };
            let is_margin = i == WAITS_FOR_SCREEN && !without_niri;
            let step = if is_margin { frame.margin() } else { steps[i] };
            let this = (known || i >= NIRI).then_some(step);
            let (prefix, name) = if without_niri && i >= NIRI {
                ("└─ ".to_owned(), AFTER_GPU)
            } else if i == WAITS_FOR_UPDATE {
                // Next to a late frame, it is longer than what the refresh takes.
                let name = match notes[i] {
                    Some(_) => STEP_NAMES[i],
                    None => self.wait_name(medians[i], frame.torn == Some(true)),
                };
                (prefix, name)
            } else {
                (prefix, STEP_NAMES[i])
            };
            let numbers = Numbers::of(&spread.steps[i])
                .calculated(i == WAITS_FOR_UPDATE)
                .too_long(self.is_too_long(i, medians[i]));
            let here = of_all
                .as_ref()
                .map(|here| compare(&here.steps[i], &spread.steps[i]));
            let numbers = Numbers {
                is_used_up: is_margin && frame.stretched.is_some() && step < 0.005,
                ..numbers.select(this, here)
            };
            let mut line = self.step_line(&prefix, name, numbers);
            if this.is_some() {
                let scale = WATERFALL as f32 / total;
                let from = ((start * scale).round() as usize).max(column);
                start += steps[i];
                // Each step gets at least one cell, also when that moves the ones after it.
                let left = end - 1 - i;
                let from = from.min(WATERFALL - 1 - left);
                column = ((start * scale).round() as usize)
                    .max(from + 1)
                    .min(WATERFALL - left);
                line.pad_to(self.bars_left() + from);
                let (cell, style) = match (IS_WORK[i], i < NIRI) {
                    (false, _) => ("░", DIM),
                    (true, true) => ("█", color(Color::Osu)),
                    (true, false) => ("█", color(Color::Niri)),
                };
                line.push(cell.repeat(column - from), style);
            }
            if let Some(note) = &notes[i] {
                if notes_fit {
                    line.pad_to(self.bars_left() + WATERFALL + 2);
                    line.push(format!("← {note}"), DIM);
                } else {
                    let name = Line::plain(format!("  {}: ", STEP_NAMES[i]));
                    below.extend(self.wrapped(name, "", 4, note, DIM));
                }
            }
            lines.push(line);
        }
        if without_niri {
            lines.extend(Self::unknown_compositor());
        }
        if notes_below && below.is_empty() {
            below.push(Line::new());
        }
        lines.extend(below);

        lines.push(Line::new());
        let gap = (frame.gap > 0).then_some(frame.gap as f32 / 1000.);
        let gaps = Numbers::of(&spread.gaps).select(gap, of_column(|spread| &spread.gaps));
        let mut line = self.step_line("", "since the frame before", gaps);
        if frame.cause == Some(Cause::Freeze) {
            line.push("   ← ", DIM);
            let column = line.width();
            lines.extend(self.wrapped(line, "", column, &freeze_reason(&frame), DIM));
        } else if let Some(stretched) = frame.stretched {
            line.push("   ← ", DIM);
            let column = line.width();
            let step = frame.late_step(stretched.by, &medians);
            let text = stretched_reason(stretched.by, step, &steps, &medians);
            lines.extend(self.wrapped(line, "", column, &text, color(Color::Warn)));
        } else {
            lines.push(line);
        }
        lines
    }

    fn is_single_frames(&self) -> bool {
        self.zoomed && self.zoom.doubled == 0
    }

    /// Of the frames in the selected column, and whether that is all of them. None for a single frame.
    fn column_spread(&self, selection: &Selection) -> Option<(Spread, bool)> {
        if self.is_single_frames() {
            return None;
        }
        let session = self.session;
        let (frames, all_kept) = if self.zoomed {
            let range = self.bin_range(selection);
            let start = session.frames.partition_point(|f| f.shown < range.start);
            let frames = session.frames.range(start..);
            let frames = frames.take_while(|f| f.shown < range.end);
            (frames.copied().collect(), true)
        } else {
            let candles = self.candles();
            let column = candles.column(selection.second)?;
            let all_kept = keeps_all(session, candles.list[column].first);
            (candles.frames(session, column, None), all_kept)
        };
        Some((Spread::of(&frames), all_kept))
    }

    /// Which frame of its candle it is, by its latency. A bare number would look like its place in time.
    fn rank(&self, selection: &Selection) -> Option<String> {
        if self.zoomed {
            return None;
        }
        let candles = self.candles();
        let column = candles.column(selection.second)?;
        let candle = &candles.list[column];
        let selected = selection.frame;
        let frames = candles.ranked_frames(self.session, column, selected.shown);
        let index = frames.iter().position(|frame| frame.is(&selected))?;
        let rank = match index {
            0 => "slowest".to_owned(),
            _ if index + 1 == frames.len() => "fastest".to_owned(),
            _ => format!("{} slowest", ordinal(index as u64 + 1)),
        };
        let count = thousands(frames.len() as u64);
        // Of old candles, only a few frames are left.
        let kept = if keeps_all(self.session, candle.first) {
            ""
        } else {
            "kept "
        };
        Some(format!("{rank} of {count} {kept}frames, "))
    }

    /// Whether the steps have three numbers. Else the one in the middle goes, as for a single frame, which
    /// needs only the one of the session to compare.
    fn has_all_numbers(&self) -> bool {
        self.width >= 100 && !self.is_single_frames()
    }

    /// Where the bars of the steps start.
    fn bars_left(&self) -> usize {
        if self.has_all_numbers() { 65 } else { 53 }
    }

    /// Above the numbers of a step.
    fn number_names(&self, selected: Option<&str>, count: Option<u32>) -> String {
        let names = match selected {
            None => vec!["slowest 1 %".to_owned(), "max".to_owned()],
            Some(what) if self.is_single_frames() => vec![format!("this {what}")],
            Some(_) => {
                let slow = count.map_or("slow".to_owned(), |n| format!("slow of {}", short(n)));
                vec!["column max".to_owned(), slow]
            }
        };
        // Without room for both, the first one matters more.
        let shown = if self.has_all_numbers() {
            names.len()
        } else {
            1
        };
        let mut text = format!("{:27}{:>9}", "", "session ~");
        let columns = if self.has_all_numbers() { 13 } else { 14 };
        for name in &names[..shown] {
            text += &format!("{name:>columns$}");
        }
        text
    }

    fn outliers_of(&self, candle: &Candle) -> u32 {
        let Some(selection) = self.selection else {
            return 0;
        };
        let spread = self.session.spread_for(&selection.frame);
        let all = match self.session.full() {
            true => &spread.total,
            false => &spread.niri,
        };
        candle.latency.above(self.outliers_from(&Numbers::of(all)))
    }

    fn is_in_map(&self) -> bool {
        self.selection
            .is_none_or(|selection| selection.frame.in_map)
    }

    /// A very steady step has outliers which nobody could notice, so they must also be this far off.
    fn outliers_from(&self, numbers: &Numbers) -> f32 {
        let least = (self.session.output.refresh() * 0.02).max(0.1);
        numbers.fence.max(numbers.median + least)
    }

    fn step_line(&self, prefix: &str, name: &str, numbers: Numbers) -> Line {
        let name = format!("{prefix}{name}");
        let style = if prefix.is_empty() { BOLD } else { PLAIN };
        let mut line = Line::styled(format!("  {name:<26}"), style);
        let sign = if numbers.is_calculated { "≈" } else { "" };
        let ms = |ms: f32| format!("{sign}{ms:.2}");
        let style = if numbers.is_too_long {
            color(Color::Worst)
        } else {
            PLAIN
        };
        line.push(format!("{:>8}", ms(numbers.median)), style);
        // An outlier also stands out, if it is small.
        let style = |ms: f32| {
            let more = ms - numbers.median;
            let is_rare = numbers.is_selected
                && self.is_in_map()
                && is_above(ms, self.outliers_from(&numbers));
            let severity = self.severity(more).or(is_rare.then_some(Color::Warn));
            severity.map_or(PLAIN, color)
        };
        let number = |number: Option<f32>| match number {
            Some(number) => (ms(number), style(number)),
            None => ("?".to_owned(), DIM),
        };
        let is_wide = self.has_all_numbers();
        let others = if !numbers.is_selected {
            let slow = number(Some(numbers.slow));
            if is_wide {
                vec![slow, number(numbers.last)]
            } else {
                vec![slow]
            }
        } else if let Some(InColumn { slow, count, max }) = numbers.column {
            let often = slow.zip(count).is_some_and(|(n, all)| is_often(n, all));
            let style = match (slow, often) {
                (None | Some(0), _) => DIM,
                (_, true) => color(Color::Warn),
                _ => PLAIN,
            };
            let slow = slow.map_or("-".to_owned(), |slow| thousands(slow.into()));
            if is_wide {
                vec![number(max), (slow, style)]
            } else {
                vec![number(max)]
            }
        } else if numbers.is_used_up {
            vec![(ms(0.), color(Color::Warn))]
        } else {
            vec![number(numbers.last)]
        };
        let columns = if is_wide { 13 } else { 14 };
        for (text, style) in others {
            line.push(format!("{text:>columns$}"), style);
        }
        line
    }

    /// Next to a row without a bar.
    fn push_apart(&self, line: &mut Line, apart: &str) {
        if self.bars_left() + text::width(apart) <= self.width {
            line.pad_to(self.bars_left());
            line.push(apart, DIM);
        }
    }

    /// How far the measured way from the audio thread to the card is away from the calculated steps, at most.
    fn sound_apart(&self, buffer: &SoundBuffer) -> Option<f32> {
        let (shortest, longest) = self.session.sound()?.levels()?.to_card?;
        let steps = card_steps(buffer);
        let calculated = steps.iter().map(|step| step.numbers.median).sum::<f32>();
        Some((longest - calculated).max(calculated - shortest))
    }

    /// Why a step was slow in this frame.
    fn notes(&self, frame: &Frame, medians: &[f32; STEPS]) -> [Option<String>; STEPS] {
        let refresh = frame.refresh();
        let steps = frame.steps();
        let slow = |i: usize| steps[i] - medians[i] > refresh * 0.05;
        let second = frame.shown / 1_000_000;
        let seconds = if frame.in_map {
            &self.session.seconds
        } else {
            &self.session.outside_seconds
        };
        let clocks = seconds
            .binary_search_by_key(&second, |second| second.time)
            .ok()
            .and_then(|i| seconds[i].clocks.as_ref());
        // Measured in this second, and lower than in the others.
        let slow_clock = |step: usize, clock: fn(&Second) -> Option<u32>, now: Option<u32>| {
            let all: Vec<u32> = self.session.seconds.iter().filter_map(clock).collect();
            let sum: u64 = all.iter().map(|mhz| u64::from(*mhz)).sum();
            let usual = sum.checked_div(all.len() as u64)?;
            let now = u64::from(now?);
            let explains = clock_explains(medians[step], steps[step], now as u32, usual as u32);
            (now as f32 <= usual as f32 * 0.85 && explains)
                .then(|| (thousands(now), thousands(usual)))
        };

        let mut notes = [const { None }; STEPS];
        let (wait, usual) = (steps[WAITS_FOR_UPDATE], medians[WAITS_FOR_UPDATE]);
        if frame.full && slow(WAITS_FOR_UPDATE) && wait > usual * 1.5 {
            let name = self.wait_name(usual, frame.torn == Some(true));
            notes[WAITS_FOR_UPDATE] = Some(if name == COMPOSITOR_VSYNC {
                format!("usually {usual:.2}, the rest is from a late frame")
            } else {
                let (before, usual) = (wait * 2., usual * 2.);
                format!("the update before was {before:.2} ms earlier, usually {usual:.2}")
            });
        }
        if frame.full && slow(GPU) {
            let now = clocks.and_then(|clocks| clocks.gpu_mhz);
            notes[GPU] = match slow_clock(GPU, |s| s.clocks.as_ref()?.gpu_mhz, now) {
                Some((now, usual)) => {
                    Some(format!("the GPU ran at {now} MHz, usually at {usual} MHz"))
                }
                None => self.gpu_suspect(clocks).map(|s| format!("probably {s}")),
            };
        }
        for step in [UPDATES, DRAWS] {
            if !frame.full || !slow(step) {
                continue;
            }
            let held = self.session.held_in(frame, step, medians);
            if let Some(held) = held.filter(|held| held.why != Why::Worked) {
                notes[step] = Some(held_text(&held, ""));
                continue;
            }
            let now = clocks.and_then(|clocks| clocks.cpu_mhz);
            notes[step] = match slow_clock(step, |s| s.clocks.as_ref()?.cpu_mhz, now) {
                Some((now, usual)) => {
                    Some(format!("the CPU ran at {now} MHz, usually at {usual} MHz"))
                }
                None => self.cpu_suspect(clocks).map(|s| format!("probably {s}")),
            };
        }
        if slow(TO_NIRI) {
            notes[TO_NIRI] =
                Some("the GPU was done, but niri did not have the frame yet".to_owned());
        }
        let waited = steps[WAITS_FOR_NIRI];
        if frame.lost > 0 && waited < refresh && waited > refresh * 0.5 && slow(WAITS_FOR_NIRI) {
            let late = refresh - waited;
            notes[WAITS_FOR_NIRI] = Some(format!(
                "{late:.2} ms too late for niri, waited for the next refresh"
            ));
        }
        if slow(RENDERS) && !frame.direct_scanout {
            notes[RENDERS] = Some("niri drew the screen itself, no direct scanout".to_owned());
        }
        if steps[WAITS_FOR_SCREEN] > refresh && slow(WAITS_FOR_SCREEN) {
            let note = match self.session.without_niri {
                Some(_) => "the desktop or the display showed it late",
                None => "the display showed it late, although niri was in time",
            };
            notes[WAITS_FOR_SCREEN] = Some(note.to_owned());
        }
        notes
    }

    fn zoom(&self, selection: &Selection, rows: usize) -> Vec<Line> {
        let (has_axis, rows) = (rows > 0, rows.max(1));
        let session = self.session;
        let full = session.full();
        let refresh = selection.frame.refresh();
        // As wide as the chart of the session, so that they match, but not tiny after a short one.
        let of_session = Candles::new(session, candle_columns(self.width)).list.len();
        let room = self.width.saturating_sub(LEFT + 14).max(20);
        let columns = of_session.max(ZOOM_COLUMNS).min(room);
        let center = self.zoom.place(columns);
        let selected = selection.frame.shown as i64;
        let single = self.zoom.doubled == 0;
        let unit = match single {
            true => i64::from(selection.frame.refresh_us.max(1)),
            false => self.zoom.column_us(session) as i64,
        };
        let Columns {
            frames: frames_in,
            late,
            starts,
        } = match single {
            true => Columns::of_single_frames(session, &selection.frame, center, columns),
            false => Columns::of_refreshes(session, selected, unit, center, columns),
        };
        let cells: Vec<Option<Frame>> = frames_in.iter().map(|f| worst(session, f)).collect();

        let what = match (full, single) {
            (true, true) => "  Picture latency of each frame",
            (true, false) => "  Picture latency",
            (false, true) => "  Latency of each frame, from when it is ready to the screen",
            (false, false) => "  Latency, from when a frame is ready to the screen",
        };
        let (column, more) = if single {
            match selection.frame.torn {
                Some(true) => (
                    "one frame".to_owned(),
                    ", or a refresh without one".to_owned(),
                ),
                _ => (format!("one refresh, {refresh:.2} ms"), String::new()),
            }
        } else {
            let ms = unit as f32 / 1000.;
            let refreshes = unit as f32 / session.output.refresh_us.max(1) as f32;
            let column = match refreshes.round() as u32 {
                _ if refreshes < 0.9 => format!("{ms:.1} ms"),
                1 => format!("one refresh, {ms:.0} ms"),
                n => format!("{n} refreshes, {ms:.0} ms"),
            };
            let most = frames_in.iter().map(Vec::len).max().unwrap_or(0) as u32;
            (
                column,
                format!(", up to {} combined", plural(most, "frame")),
            )
        };
        let latencies: Vec<(Histogram, bool)> = frames_in
            .iter()
            .zip(&cells)
            .map(|(frames, worst)| {
                let in_map = worst.is_some_and(|worst| worst.in_map);
                let frames = frames.iter().filter(|frame| frame.in_map == in_map);
                let latency = frames
                    .filter(|frame| frame.full || !full)
                    .map(|frame| frame.latency_us(full))
                    .collect();
                (latency, in_map)
            })
            .collect();
        let around = self.heights_around(latencies.iter().map(|(all, in_map)| (all, *in_map)));
        let mut lines = vec![self.chart_title(&titled(what, around), &column, &more)];
        let mut cursor = Line::new();
        let at = self.clock_millis(selection.frame.shown);
        self.push_cursor(&mut cursor, LEFT + center, &[&at]);
        lines.push(cursor);

        let mut refreshes = 1;
        while session.median_latency().unwrap_or(0.) > 1.2 * refresh * refreshes as f32 {
            refreshes *= 2;
        }
        let fitted = self.fitted_top(2. * refresh * refreshes as f32);
        let all = Heights::to(fitted.unwrap_or(2. * refresh * refreshes as f32));
        let heights = around.unwrap_or(all);
        let line_at = refresh * refreshes as f32;
        let has_line = fitted.is_none() && rows > 2 && heights.has(line_at);
        let refresh_row = has_line.then(|| heights.row(line_at, rows));
        // The same candles as of the session, until a column has only one frame.
        let usual = self.session.median_latency().unwrap_or(0.);
        let candles: Vec<_> = latencies
            .iter()
            .map(|(latency, _)| candle_cells(latency, usual, heights, rows))
            .collect();
        for row in (0..rows).rev() {
            let mut line = match refresh_row == Some(row) {
                true => axis_at(line_at),
                false => axis(row, heights, rows),
            };
            for (i, frame) in cells.iter().enumerate() {
                let halves = frame.map_or(0, |frame| {
                    heights.part(frame.latency(full), rows * 2).max(1)
                });
                let candle = Some(candles[i][row]).filter(|cell| *cell != ' ');
                let on_line = Some(row) == refresh_row;
                let cursor = match single {
                    true if halves > 0 && halves == row * 2 => '╵',
                    true => '┊',
                    false => cursor_cell(&candles[i], row),
                };
                let cell = match halves {
                    _ if !single && candle.is_some() => candle.unwrap_or_default(),
                    n if single && n > 0 && rows == 1 => FOLDED,
                    n if single && n > rows * 2 && row == rows - 1 => '▲',
                    n if single && n >= row * 2 + 2 => '┃',
                    n if single && n > row * 2 => '╻',
                    _ if i == center => cursor,
                    _ if on_line => {
                        line.push("┄", DIM);
                        continue;
                    }
                    _ => ' ',
                };
                let mut style = PLAIN;
                if let Some(frame) = frame.filter(|frame| frame.lost > 0) {
                    style = color(stay_color(frame.stay));
                }
                if frame.is_some_and(|frame| !frame.in_map) {
                    style = DIM;
                }
                style.bold = i == center;
                line.push(cell, style);
            }
            if Some(row) == refresh_row {
                let text = match refreshes {
                    1 => "  one refresh".to_owned(),
                    n => format!("  {n} refreshes"),
                };
                self.push_fitting(&mut line, &[&text]);
            }
            lines.push(line);
        }
        // Marks at round times, which move with the frames.
        let wall = session.wall.unix_us(selection.frame.shown) as i64;
        let steps =
            [10, 20, 50, 100, 200, 500, 1000, 2000, 5000, 10_000, 15_000].map(|ms| ms * 1000);
        let (start, end) = (starts[0], starts[columns - 1] + unit);
        let marks_every = |step: i64| -> Vec<(usize, u64)> {
            let first = (wall - selected + start).div_euclid(step) + 1;
            (first..)
                .map(|i| selected + i * step - wall)
                .take_while(|time| *time < end)
                .map(|time| {
                    (
                        starts.partition_point(|start| *start <= time) - 1,
                        time as u64,
                    )
                })
                .collect()
        };
        // Far enough apart for their times, also where the columns have less time.
        let fits =
            |marks: &Vec<(usize, u64)>| marks.windows(2).all(|two| two[1].0 >= two[0].0 + 15);
        let mut marks = steps
            .into_iter()
            .filter(|step| (end - start) / step <= columns as i64 / 15 + 1)
            .map(marks_every);
        let marks = marks.find(fits).unwrap_or_default();
        let mut line = Line::styled(format!("{:>LEFT$}", "┼"), DIM);
        for i in 0..columns {
            let mark = marks.iter().any(|(column, _)| *column == i);
            line.push(if mark { "┬" } else { "─" }, DIM);
        }
        if has_axis {
            lines.push(line);
        }
        let mut line = Line::plain(format!(
            "{:>12} │",
            if single { "new frame" } else { "stutter" }
        ));
        for ((frame, frames), late) in cells.iter().zip(&frames_in).zip(&late) {
            // The longest one of the map, or else of a menu, in gray.
            let longest = |in_map: bool| {
                let frames = frames.iter().filter(|f| f.lost > 0 && f.in_map == in_map);
                frames.map(|frame| frame.stay).max()
            };
            let of_map = longest(true);
            let stay = of_map.or(longest(false));
            match (frame, stay) {
                (Some(_), _) if single => line.push("█", PLAIN),
                (Some(_), Some(stay)) => {
                    let style = match of_map {
                        Some(stay) => color(stay_color(stay)),
                        None => DIM,
                    };
                    let cell = char::from_digit(stay.into(), 10).unwrap_or('+');
                    line.push(cell, style);
                }
                (Some(_), None) => line.push("·", DIM),
                (None, _) if *late => line.push("·", DIM),
                (None, _) => line.push(" ", PLAIN),
            }
        }
        let label = if single {
            "  · no new frame of the game"
        } else {
            "  how long the worst one was, in refreshes, + is over 9"
        };
        if line.width() + label.chars().count() <= self.width {
            line.push(label, DIM);
        }
        lines.push(line);
        // Few frames show a press first, so they are hard to find without marks.
        if session.press_times.to_sound.count() > 0 {
            let mut line = Line::plain(format!("{:>12} │", "hits"));
            for frames in &frames_in {
                let is_hit = frames.iter().any(|f| !session.hits_of(f).is_empty());
                line.push(if is_hit { "●" } else { " " }, PLAIN);
            }
            let label = "  ● key press with a hitsound";
            if line.width() + label.chars().count() <= self.width {
                line.push(label, DIM);
            }
            lines.push(line);
        }
        if self.shows_scanout() {
            let columns = frames_in.iter().map(|frames| {
                let composited = frames.iter().filter(|f| !f.direct_scanout).count();
                let torn = frames.iter().filter(|f| f.torn == Some(true)).count();
                let late = frames.iter().filter(|f| f.tore_late()).count();
                let late = if self.tears_when_late() { late } else { 0 };
                let scanout = Scanout::of(
                    frames.len() as u32,
                    composited as u32,
                    torn as u32,
                    late as u32,
                );
                (scanout, false)
            });
            lines.push(self.scanout_line(columns));
        }

        if let Some(sound) = session.sound() {
            let mut line = Line::plain(format!("{:>12} │", "xrun risk"));
            for (i, frames) in frames_in.iter().enumerate() {
                // One sample is about a second, so many columns can have the same.
                let from = starts[i];
                let to = starts.get(i + 1).map_or(from + unit, |next| *next);
                let range = from.max(0) as u64..to.max(0) as u64;
                // Not in breaks. A late frame is no break, and the sound goes on.
                let played = !frames.is_empty() || late[i];
                let levels = sound.levels_in(range).filter(|_| played);
                let Some(levels) = levels else {
                    line.push(" ", PLAIN);
                    continue;
                };
                let risk = xrun_risk(&sound.buffer, levels.lowest);
                let (cell, style) = risk_cell(levels.cut_outs > 0, risk);
                line.push(cell, style);
            }
            let legend = format!("  {RISK_LEGEND}");
            let resolution = " (1 second resolution)";
            for label in [legend.clone() + resolution, legend] {
                if line.width() + label.chars().count() <= self.width {
                    line.push(label, DIM);
                    break;
                }
            }
            lines.push(line);
        }

        let mut line = Line::new();
        for (column, time) in marks {
            line.pad_to(LEFT + column);
            line.push(self.clock_millis(time), DIM);
        }
        lines.push(line);
        lines
    }

    /// How far the sound buffer drained: in the whole session, in the column, or in the second of the frame.
    /// Its lines and its scale do not depend on what is selected, so that one can compare.
    fn buffer(&self, selection: Option<&Selection>) -> Vec<Line> {
        let Some(sound) = self.session.sound() else {
            return Vec::new();
        };
        let Some(all) = sound.levels() else {
            return Vec::new();
        };
        let buffer = &sound.buffer;
        let (levels, place) = match selection {
            None => (Some(all.clone()), ""),
            Some(selection) if self.zoomed && self.zoom.doubled > 0 => (
                sound.levels_in(self.bin_range(selection)),
                " in this column",
            ),
            Some(selection) if self.zoomed => {
                let shown = selection.frame.shown;
                (sound.levels_in(shown..shown), " around this frame")
            }
            Some(selection) => {
                let candles = self.candles();
                let levels = candles.column(selection.second).and_then(|column| {
                    let first = candles.list[column].first;
                    sound.levels_in(first * 1_000_000..(first + candles.seconds) * 1_000_000)
                });
                (levels, " in this column")
            }
        };

        let mut lines = self.drain_bars(buffer, place, levels.as_ref(), all.average.is_some());
        // Also without one here, so that nothing below moves.
        if all.bass.is_some() {
            let write = levels.as_ref().and_then(|levels| levels.bass.as_ref());
            lines.push(write.map_or_else(Line::new, |write| self.bass_write(write)));
        }
        if selection.is_none() && buffer.too_tight() && !buffer.shared {
            let tip = format!("       → {}", buffer.next_step_text());
            lines.push(Line::styled(tip, color(Color::Tip)));
        }
        lines
    }

    /// What took the most from the buffer. The CPU time tells if BASS had much to do, or was held up.
    fn bass_write(&self, write: &BassWrites) -> Line {
        let BassWrites {
            usual,
            late,
            mixed,
            on_cpu,
            ..
        } = write;
        let mut line = Line::plain("  BASS at worst   ");
        line.push(
            format!("woke up {late:.2} ms late, mixed for {mixed:.2}"),
            PLAIN,
        );
        self.push_fitting(
            &mut line,
            &[
                &format!(" (on a CPU for {on_cpu:.2} of it, usually mixes for {usual:.2})"),
                &format!(" (usually {usual:.2})"),
            ],
        );
        line
    }

    /// The sound buffer while the user looks at this panel, and not at the game.
    fn background_buffer(&self) -> Vec<Line> {
        let Some((buffer, levels)) = self.session.background_sound() else {
            return Vec::new();
        };
        let place = format!(" in the background, last {} s", levels.seconds);
        self.drain_bars(buffer, &place, Some(&levels), levels.average.is_some())
    }

    /// `averages` tells if there is an average in general, so that the rows are always the same.
    fn drain_bars(
        &self,
        buffer: &SoundBuffer,
        place: &str,
        levels: Option<&SoundLevels>,
        averages: bool,
    ) -> Vec<Line> {
        let needs = needs(buffer);
        let whose = drain_title(buffer);
        let mut title = Line::styled(format!("  {whose}{place}"), BOLD);
        let verdict = match levels {
            Some(levels) => verdict(buffer, levels),
            None => Some(("not measured here".to_owned(), DIM)),
        };
        if let Some((mut text, mut style)) = verdict {
            // All cuts of the session, also those which nobody hears in a map.
            let maps = self.session.sound_in_maps();
            let cut_out = levels.is_some_and(|levels| levels.cut_outs > 0);
            if let Some(maps) = maps.filter(|_| cut_out && place.is_empty()) {
                text += &match maps.crackles {
                    0 => ", but not in maps".to_owned(),
                    n => format!(", in maps {}", plural(n, "time")),
                };
                if maps.is_rare() {
                    style = DIM;
                }
            }
            title.push(format!("   {text}"), style);
        }

        let columns = self.width.saturating_sub(BUFFER_LEFT + 2);
        let columns = columns.clamp(WATERFALL, SUMMARY);
        let size = buffer.ms(buffer.buffer.into()).max(0.01);
        let column = |ms: f32| ((ms / size * columns as f32).round() as usize).min(columns);
        // What the card needs must stay, so the rest is what may be used.
        let limit = needs.map(|needs| size - needs);
        let mark = limit.map(|limit| column(limit).clamp(1, columns - 2));

        // The end of each period but the last, which is the end of the buffer.
        let period = buffer.period.max(1);
        let ends = (1..).map(|count| count * period);
        let ends = ends.take_while(|end| *end < buffer.buffer);
        let ends: Vec<usize> = ends.map(|end| column(buffer.ms(end.into()))).collect();

        // The sound moves to the right: a period at a time comes in on the left, and the card takes
        // it out on the right, in parts which have nothing to do with the period.
        let ahead_text = needs.map(|_| " in flight");
        // In a narrow terminal, this text starts further left, so there is no room for more.
        let wide = mark
            .zip(ahead_text.as_ref())
            .is_none_or(|(mark, text)| BUFFER_LEFT + mark + 1 + text.chars().count() <= self.width);
        let legend = Line::plain("▇").with(" sound   ░ free", DIM);
        let mut names = Line::plain("  ");
        // The sound server does not go by periods.
        let whole = !buffer.shared && buffer.buffer.is_multiple_of(period);
        let period_ms = buffer.ms(period.into());
        let length = if whole {
            format!("buffer: {} × {period_ms:.2} ms", buffer.buffer / period)
        } else {
            format!("buffer: {size:.2} ms")
        };
        names.push(length, DIM);
        let source = if buffer.shared {
            "sound server "
        } else {
            "lazer "
        };
        let card = " sound card";
        let room = columns.saturating_sub(source.len() + card.len());
        // Counted from the end, so that the last one is always next to the card.
        let flow = (0..room)
            .rev()
            .map(|at| if at % 4 == 0 { '>' } else { ' ' });
        let flow: String = flow.collect();
        names.pad_to(BUFFER_LEFT);
        names.push(format!("{source}{flow}{card}"), PLAIN);
        let mut lines = vec![title, names];

        // The same rows for the whole session. Old recordings only have the lowest level of each second.
        for worst in [false, true] {
            let (name, left) = match levels {
                _ if worst => ("worst", levels.map(|levels| levels.lowest)),
                _ if averages => ("average", levels.and_then(|levels| levels.average)),
                _ => ("usual peak", levels.map(|levels| levels.usual_low)),
            };
            let mut line = Line::plain(format!("  {name}"));
            let Some(left) = left else {
                line.pad_to(BUFFER_LEFT - 3);
                line.push("-", DIM);
                lines.push(line);
                continue;
            };
            let ran_out = left <= 0.;
            let too_much = needs.is_some_and(|needs| left <= needs);
            let used = (size - left).max(0.);
            let (text, style) = closeness(buffer, left);
            line.pad_to(BUFFER_LEFT - 2 - text.len());
            line.push(text, style);
            line.pad_to(BUFFER_LEFT);
            let mut to = column(used);
            // Rounding does not hide on which side of the mark it is.
            if let Some(mark) = mark {
                to = if too_much {
                    to.max(mark + 2)
                } else {
                    to.min(mark)
                };
            }
            // Without a known mark, only the end of the buffer was surely needed.
            let needed = match mark {
                Some(mark) => mark + 1,
                None if ran_out => columns - columns / 8,
                None => columns,
            };
            // Lower than a line, so that the sound in the two bars does not touch.
            for at in 0..columns {
                match at {
                    at if Some(at) == mark => line.push("┃", PLAIN),
                    at if ends.contains(&at) => line.push("│", PLAIN),
                    // Missing when the card needed it: easy to see, also without colors.
                    at if at < to && at >= needed => line.push(
                        "x",
                        Style {
                            bold: true,
                            ..style
                        },
                    ),
                    at if at < to => line.push("░", DIM),
                    // The card can have read this part already, so it must stay full.
                    at if mark.is_some_and(|mark| at > mark) => line.push("▇", color(Color::Card)),
                    _ => line.push("▇", PLAIN),
                }
            }
            lines.push(line);
        }

        // It writes when a period is free. A sound server writes when it wants.
        let first = ends.first().filter(|end| **end > 0 && !buffer.shared);
        let period = first.map(|end| {
            // Not below the end of the period itself, where it would join the line above.
            let inner = end.saturating_sub(2);
            if inner >= 12 {
                format!("└{:─^inner$}┘", " 1 period ")
            } else {
                format!("└{}┘ 1 period", "─".repeat(inner))
            }
        });
        let mut deadline = Line::new();
        let mut ahead = Line::new();
        if let Some(mark) = mark {
            let at = BUFFER_LEFT + mark;
            let text = "▲ deadline";
            let length = text.chars().count();
            let why = ": past it, the sound can crackle";
            if at + length <= self.width {
                if let Some(period) = period.filter(|period| period.chars().count() < mark) {
                    deadline.pad_to(BUFFER_LEFT);
                    deadline.push(period, DIM);
                }
                deadline.pad_to(at);
                deadline.push(text, PLAIN);
                if at + length + why.len() <= self.width {
                    deadline.push(why, PLAIN);
                }
            } else {
                deadline.pad_to(at + 1 - length);
                deadline.push("deadline ▲", PLAIN);
            }
            // With a space before the text below the deadline.
            if wide || mark > legend.width() + 12 {
                ahead.pad_to(BUFFER_LEFT);
                ahead.append(legend);
            }
            if wide {
                ahead.pad_to(at);
            }
        } else {
            if let Some(period) = period {
                deadline.pad_to(BUFFER_LEFT);
                deadline.push(period, DIM);
            }
            ahead.pad_to(BUFFER_LEFT);
            ahead.append(legend);
        }
        lines.push(deadline);
        if let Some(text) = ahead_text {
            let end = BUFFER_LEFT + mark.unwrap_or_default() + 1;
            // In a narrow terminal, it ends below the deadline.
            ahead.pad_to(end.saturating_sub(text.chars().count() + 1).min(end - 1));
            ahead.push("▇", color(Color::Card));
            ahead.push(text, DIM);
        }
        lines.push(ahead);
        if mark.is_none() {
            let text = if buffer.tells_when_dry {
                "  no deadline: USB tells each time it is empty"
            } else {
                "  how much the card needs is not known"
            };
            lines.push(Line::styled(text, DIM));
        }
        lines
    }

    /// The way of a hit sound from the key press to the sound card, or as much of it as is known.
    fn sound_steps(&self) -> Vec<Line> {
        let session = self.session;
        let Some(sound) = session.sound().filter(|_| session.is_osu()) else {
            return self.presses();
        };
        if sound.buffer.shared {
            let mut lines = self.presses();
            let text = "   goes through the sound server, so its latency is not known";
            lines.push(Line::styled("  Sound", BOLD).with(text, DIM));
            return lines;
        }
        let count = thousands(session.press_times.to_sound.count().into());
        let title = format!("  Steps of {count} key presses, ms");
        let mut lines = Vec::new();
        match self.press_steps(&sound.buffer) {
            Some((steps, total)) => {
                lines.extend(self.sound_waterfall(title, steps, total, &sound.buffer));
            }
            None => {
                lines = self.presses();
                if !lines.is_empty() {
                    lines.push(Line::new());
                }
                let steps = self.steps_to_card(&sound.buffer);
                let sum = |number: fn(&Numbers) -> f32| {
                    steps.iter().map(|step| number(&step.numbers)).sum::<f32>()
                };
                let slow = sum(|numbers| numbers.slow);
                let total = Numbers::new(sum(|numbers| numbers.median), slow, slow);
                let (title, total) = ("  Sound, ms".to_owned(), total.calculated(true));
                lines.extend(self.sound_waterfall(title, steps, total, &sound.buffer));
            }
        }
        lines.extend(self.sound_notes());
        lines
    }

    /// The same for the slowest key press of the selected column or frame. It is always as high as with
    /// a press, so that what is below does not move.
    fn sound_of(&self, selection: &Selection) -> Vec<Line> {
        let mut lines = self.sound_of_selection(selection);
        if !lines.is_empty() {
            let height = self.sound_steps().len();
            lines.resize(height.max(lines.len()), Line::new());
        }
        lines
    }

    /// The time of the selected column in the chart of the frames, if a column has several.
    fn bin_range(&self, selection: &Selection) -> std::ops::Range<u64> {
        let unit = self.zoom.column_us(self.session);
        let bin = self.zoom.bin(self.session, selection.frame.shown);
        bin * unit..(bin + 1) * unit
    }

    fn sound_of_selection(&self, selection: &Selection) -> Vec<Line> {
        let session = self.session;
        let sound = session.sound().filter(|sound| !sound.buffer.shared);
        let Some(sound) = sound.filter(|_| session.press_times.to_sound.count() > 0) else {
            return Vec::new();
        };
        let buffer = &sound.buffer;
        let is_frame = self.is_single_frames();
        let presses: Vec<KeyPress> = if is_frame {
            let hits = session.hits_of(&selection.frame).into_iter();
            hits.map(|(press, _)| press).collect()
        } else if self.zoomed {
            // The same as in the row of the hits.
            let range = self.bin_range(selection);
            let start = session.frames.partition_point(|f| f.shown < range.start);
            let frames = session.frames.range(start..);
            let frames = frames.take_while(|frame| frame.shown < range.end);
            let hits = frames.flat_map(|frame| session.hits_of(frame));
            hits.map(|(press, _)| press).collect()
        } else {
            let candles = self.candles();
            let Some(column) = candles.column(selection.second) else {
                return Vec::new();
            };
            let first = candles.list[column].first;
            let range = first * 1_000_000..(first + candles.seconds) * 1_000_000;
            let mut presses = session.presses_in(range);
            // The others have no way to the sound card.
            presses.retain(|press| press.sound.is_some());
            presses
        };
        let Some(press) = presses.iter().max_by_key(|press| press.took()) else {
            if is_frame {
                let text = "no hit right before this frame, press s for the next one";
                let title = Line::styled("  Steps of a key press", BOLD).with("   ", DIM);
                return self.wrapped(title, "", 25, text, DIM);
            }
            let text = "   no hits in this column";
            return vec![Line::styled("  Sound", BOLD).with(text, DIM)];
        };
        let Some((mut steps, total)) = self.press_steps(buffer) else {
            return Vec::new();
        };
        let ms = |us: u32| us as f32 / 1000.;
        let delay = steps.iter().find(|step| step.name == "Key delay");
        let delay = delay.map_or(0., |step| step.numbers.median);
        // Without the time of niri, its step says nothing here.
        let through_niri = press.through_niri;
        steps.retain(|step| through_niri.is_some() || !PRESS_TO_OSU.contains(&step.name));
        // In milliseconds, or None for the steps which are the same for all presses.
        let measured = |press: &KeyPress, step: &str| {
            let (judge, start) = press.sound.unwrap_or_default();
            let (in_niri, to_osu) = press.through_niri.unwrap_or_default();
            Some(match step {
                name if name == PRESS_TO_OSU[0] => ms(in_niri),
                name if name == PRESS_TO_OSU[1] => ms(to_osu),
                "Key delay" => delay.min(ms(press.to_update)),
                "waits for update thread" => (ms(press.to_update) - delay).max(0.),
                "lazer judges the hit" => ms(judge),
                "waits for audio thread" => ms(start),
                _ => return None,
            })
        };
        let all = |numbers: &Numbers, all: Vec<f32>, is_measured: bool| {
            (!is_frame).then(|| InColumn {
                slow: is_measured.then(|| {
                    let slow = all
                        .iter()
                        .filter(|ms| is_above(**ms, self.outliers_from(numbers)));
                    slow.count() as u32
                }),
                count: Some(all.len() as u32),
                max: all.iter().copied().reduce(f32::max),
            })
        };
        let same: Vec<(&str, f32)> = steps.iter().map(|s| (s.name, s.numbers.median)).collect();
        let took = |press: &KeyPress| -> f32 {
            let steps = same.iter();
            steps
                .map(|(name, usual)| measured(press, name).unwrap_or(*usual))
                .sum()
        };
        for step in &mut steps {
            let usual = step.numbers.median;
            let of = |press: &KeyPress| measured(press, step.name).unwrap_or(usual);
            let is_measured = measured(press, step.name).is_some();
            let here = all(&step.numbers, presses.iter().map(of).collect(), is_measured);
            step.numbers = step.numbers.select(Some(of(press)), here);
        }
        let here = all(&total, presses.iter().map(took).collect(), true);
        let total = total.select(Some(took(press)), here);
        let title = "  Steps of a key press, ms".to_owned();
        let mut lines = self.sound_waterfall(title, steps, total, buffer);
        let at = self.clock_millis(press.arrived);
        let which = match (presses.len(), is_frame) {
            (1, _) => format!("at {at}"),
            (n, true) => format!("the slowest of {n}, at {at}"),
            (n, false) => format!("the slowest of {n} in this column, at {at}"),
        };
        let half = buffer.ms(buffer.period.into()) / 2.;
        let text = format!(
            "{which}. The two waits for the sound card are calculated, and can differ by {half:.2} ms"
        );
        lines.extend(self.wrapped(Line::plain("     "), "", 5, &text, DIM));
        lines
    }

    /// The steps from the key press to the sound card, and all of them together.
    fn press_steps(&self, buffer: &SoundBuffer) -> Option<(Vec<SoundStep>, Numbers)> {
        let times = &self.session.press_times;
        let slowest = self.session.slowest_sound()?;
        times.to_update.quantile(0.5)?;
        let all = Numbers::of(&times.to_sound);
        let niri = Numbers::of(&times.through_niri);
        let press = Numbers::of(&times.to_update);
        let mut steps = Vec::new();
        // Only the patched niri tells when a key was pressed.
        if niri.slow > 0. {
            for (name, times) in PRESS_TO_OSU
                .into_iter()
                .zip([&times.in_niri, &times.to_osu])
            {
                steps.push(SoundStep::new(name, Numbers::of(times), "░", DIM));
            }
        }
        let clocks = self.session.latest_clocks();
        let delay = clocks.and_then(|clocks| clocks.click_delay_ms);
        match delay.filter(|delay| *delay > 0. && *delay <= press.median) {
            Some(delay) => {
                let numbers = Numbers::new(delay, delay, delay);
                steps.push(SoundStep::new("Key delay", numbers, "░", DIM));
                let rest = press.without(delay);
                steps.push(SoundStep::new("waits for update thread", rest, "░", DIM));
            }
            None => steps.push(SoundStep::new("waits for update thread", press, "░", DIM)),
        }
        let osu = color(Color::Osu);
        let judges = Numbers::of(&times.judges);
        steps.push(SoundStep::new("lazer judges the hit", judges, "█", osu));
        let starts = Numbers::of(&times.starts_sound);
        steps.push(SoundStep::new("waits for audio thread", starts, "░", DIM));
        steps.extend(self.steps_to_card(buffer));
        // They are rarely slow at the same time.
        let period = buffer.ms(buffer.period.into());
        let room = buffer.ms(buffer.room()) + self.over_usb().unwrap_or(0.);
        let median = niri.median + all.median + period / 2. + room;
        let slow = (all.slow + period / 2.)
            .max(all.median + period)
            .max(all.median + niri.slow);
        let max = slowest.took() as f32 / 1000. + period + room;
        let total = Numbers {
            fence: all.fence + niri.median + period / 2. + room,
            ..Numbers::new(median, slow + niri.median + room, max)
        };
        Some((steps, total.calculated(true)))
    }

    /// The end of the scale of the steps, in milliseconds. It is the same for all columns and frames, so
    /// that they can be compared, except for a press which would not fit.
    fn sound_scale(&self, buffer: &SoundBuffer) -> f32 {
        let end = match self.press_steps(buffer) {
            Some((_, total)) => total.slow.min(total.median * 2.5),
            None => self
                .steps_to_card(buffer)
                .iter()
                .map(|step| step.numbers.slow)
                .sum(),
        };
        (end * 2.).ceil().max(1.) / 2.
    }

    fn sound_waterfall(
        &self,
        title: String,
        steps: Vec<SoundStep>,
        total: Numbers,
        buffer: &SoundBuffer,
    ) -> Vec<Line> {
        let one_press = total.is_selected;
        let this = total.last.unwrap_or(0.);
        let root = if steps.len() > self.steps_to_card(buffer).len() {
            "sound latency"
        } else {
            "played to sound card"
        };
        let legend = if one_press {
            ""
        } else {
            "   ━ longer in the slowest 1 %   ▶ off the scale"
        };
        let columns = self.width.saturating_sub(self.bars_left() + 2);
        let mut end = self.sound_scale(buffer);
        if one_press {
            // One slow step would push all steps after it off the scale.
            end = end.max((this * 2.).ceil() / 2.);
        }
        let scale = Scale {
            end,
            left: self.bars_left(),
            columns: columns.clamp(WATERFALL, SUMMARY),
        };
        let names = self.number_names(
            one_press.then_some("press"),
            total.column.and_then(|all| all.count),
        );
        let mut names = format!("{names:<0$}", scale.left);
        let end = format!("{:.1} ms", scale.end);
        names += &format!("0{end:>0$}", scale.columns - 1);
        let mut heading = Line::styled(title, BOLD);
        let apart = format!(" {}", apart(self.sound_apart(buffer)));
        if heading.width() + text::width(&apart) <= self.width {
            heading.push(apart, DIM);
        }
        // The most important signs come first.
        let mut signs: Vec<&str> = legend.trim_start().split("   ").collect();
        while !signs.is_empty() {
            let text = format!("   {}", signs.join("   "));
            if heading.width() + text::width(&text) <= self.width {
                heading.push(text, DIM);
                break;
            }
            signs.pop();
        }
        let mut lines = vec![heading];
        lines.push(Line::styled(names, DIM));

        // The bars are the press, or the median and the slowest 1 % after it.
        let bar = |numbers: &Numbers| match numbers.last {
            Some(this) if one_press => (this, this),
            _ => (numbers.median, numbers.slow),
        };
        let mut line = self.step_line("", root, total);
        let (length, slow) = bar(&total);
        scale.bar(&mut line, 0., length, slow, "█", PLAIN);
        lines.push(line);
        let mut start = 0.;
        let last = steps.len() - 1;
        for (i, step) in steps.into_iter().enumerate() {
            let prefix = if i == last { "└─ " } else { "├─ " };
            let mut line = self.step_line(prefix, step.name, step.numbers);
            let (length, slow) = bar(&step.numbers);
            scale.bar(&mut line, start, length, slow, step.cell, step.style);
            start += length;
            lines.push(line);
        }
        lines
    }

    /// What the steps leave out.
    fn sound_notes(&self) -> Vec<Line> {
        let silence = self
            .session
            .hit_sounds
            .values()
            .map(|(silence, _)| *silence);
        let silence = silence.fold(0., f32::max);
        let silence = if self.session.hit_sounds.is_empty() {
            Some("silence at the start of the hit sounds".to_owned())
        } else {
            // Below that, it would show as 0.0.
            (silence >= 0.05).then(|| {
                format!("up to {silence:.1} ms of silence at the start of your hit sounds")
            })
        };
        let from = if self.session.press_times.to_sound.count() == 0 {
            None
        } else if self.session.press_times.through_niri.count() > 0 {
            Some("the keyboard".to_owned())
        } else {
            Some("the way of the press to lazer".to_owned())
        };
        let card =
            ["the DAC and its own buffer", "the headphones"].map(|part| Some(part.to_owned()));
        let parts: Vec<String> = [from]
            .into_iter()
            .chain(card)
            .chain([silence])
            .flatten()
            .collect();
        let (last, others) = parts.split_last().expect("the card is always there");
        let text = format!("     not included: {} and {last}", others.join(", "));
        vec![Line::styled(text, DIM)]
    }

    fn presses(&self) -> Vec<Line> {
        let presses = &self.session.press_times.to_update;
        if !self.session.is_osu() {
            return Vec::new();
        }
        let Some(slowest) = self.session.slowest_press.filter(|_| presses.count() > 0) else {
            return Vec::new();
        };
        let numbers = Numbers {
            last: Some(slowest),
            ..Numbers::of(presses)
        };
        let count = thousands(presses.count().into());
        let head = format!("  Key presses, {count}, ms");
        let names = self.number_names(None, None).split_off(head.len());
        let mut lines = vec![
            Line::styled(head, BOLD).with(names, DIM),
            self.step_line("", "press to update", numbers),
        ];
        let clocks = self.session.latest_clocks();
        let delay = clocks.and_then(|clocks| clocks.click_delay_ms);
        // Mouse buttons have no delay, so presses can also be faster than it.
        if let Some(delay) = delay.filter(|delay| *delay > 0. && *delay <= numbers.median) {
            lines.push(self.step_line("├─ ", "Key delay", Numbers::new(delay, delay, delay)));
            lines.push(self.step_line("└─ ", "waits for update thread", numbers.without(delay)));
        }
        lines
    }

    /// The highest frame limiter of lazer up to 500 fps, and its frame rate, if lazer makes many more frames
    /// than that.
    fn lower_limit(&self) -> Option<(u32, f32)> {
        let session = self.session;
        let hz = 1000. / session.output.refresh();
        let limits = [8, 4, 2].map(|times| (times, hz * times as f32));
        let limit = limits.into_iter().find(|(_, fps)| *fps <= 500.);
        let limit = limit.unwrap_or(limits[2]);
        let made = session.made_per_second().or(session.frame_rate())?;
        (session.is_osu() && made > limit.1 * 1.2).then_some(limit)
    }

    /// The frame rate as niri sees it, and which limit of osu! it fits.
    fn frame_rate(&self) -> Option<String> {
        let rate = self.session.frame_rate()?;
        let mut text = format!("typically {rate:.0} fps");
        let times = rate * self.session.output.refresh() / 1000.;
        if self.session.is_osu()
            && let Some(limit) = [2., 4., 8.].iter().find(|n| (times / *n - 1.).abs() < 0.01)
        {
            text += &format!(", {limit}× the refresh rate");
        }
        Some(text)
    }

    fn why_no_tearing(&self) -> String {
        let session = self.session;
        let most = session.most_video_memory;
        let Some((time, most)) = most.filter(|(_, most)| most.is_nearly_full()) else {
            return "unless you turned it off yourself, the graphics driver probably refused it, and niri then pauses it:\n\
                    look for \"refused an async page flip\" in the log of niri"
                .to_owned();
        };
        let now = session.video_memory.unwrap_or(most);
        let is_full = now.is_nearly_full();
        let (is, when) = match (self.live, is_full) {
            (true, true) => ("is", "now"),
            (true, false) => ("was", "now"),
            (false, _) => ("was", "at the end"),
        };
        let mut text = format!(
            "the video memory {is} nearly full ({when} {} of {} MiB, peaked {} at {}), and then the driver can refuse tearing.\n",
            now.used,
            now.total,
            most.used,
            self.clock(time)
        );
        text += if self.live && !is_full {
            "Now there is room, so restart the game"
        } else {
            "Close other programs, then restart the game"
        };
        if most.total <= 2048 {
            text += "\nIf your BIOS has an option for more video memory, that helps too";
        }
        text
    }

    /// All of them, or only what the user can fix.
    fn settings(&self, only_tips: bool) -> Vec<Line> {
        let session = self.session;
        let output = &session.output;
        let mut items: Vec<(&str, String, bool)> = Vec::new();
        if !self.is_report() && session.span().is_some() {
            items.push(("monitor", self.monitor(), false));
        }
        if session.is_osu() {
            let mut parts = Vec::new();
            // An average of both would be wrong for both.
            if let Some(made) = session.made_per_second().filter(|_| !session.is_mixed()) {
                parts.push(format!("makes {made:.0} frames per second"));
            }
            let clocks = session.latest_clocks();
            if let Some(delay) = clocks.and_then(|clocks| clocks.click_delay_ms) {
                parts.push(format!("Key delay {delay:.2} ms"));
            }
            if session.made_per_second().is_none() && !session.is_mixed() {
                parts.splice(0..0, self.frame_rate());
            }
            if !parts.is_empty() {
                let game = if session.is_stable() {
                    "stable"
                } else {
                    "lazer"
                };
                items.push((game, parts.join(", "), false));
            }
        } else if let Some(rate) = self.frame_rate() {
            items.push(("game", rate, false));
        }
        let start = match output.budget_us {
            Some(us) => format!("starts {:.2} ms before the VBlank", us as f32 / 1000.),
            None => "starts right after the VBlank".to_owned(),
        };
        let mode = if output.adaptive {
            format!(
                "adaptive, headroom {:.2} ms",
                output.headroom_us as f32 / 1000.
            )
        } else if output.budget_us.is_some() {
            "fixed".to_owned()
        } else {
            "max-render-time is off".to_owned()
        };
        let (summary, place) = match session.summary.frames {
            0 => (&session.outside, " outside of maps"),
            _ => (&session.summary, ""),
        };
        let scanout = match summary.composited {
            0 => "all frames direct scanout".to_owned(),
            drawn => {
                let why = if session.is_on_other_gpu(summary) {
                    "\nprobably because lazer runs on another GPU than the monitor"
                } else if session.is_composited() {
                    "\nsomething was over lazer, such as a notification, or lazer was not in fullscreen: the row \"scanout\" shows when"
                } else {
                    ""
                };
                format!("{} composited{place}{why}", plural(drawn, "frame"))
            }
        };
        let scanout = match summary.tore_late() {
            0 => scanout,
            late => format!(
                "{} tore instead of waiting{place}, {scanout}",
                plural(late, "late frame")
            ),
        };
        items.push(match &session.without_niri {
            None => (
                "niri",
                // A torn frame has no VBlank to start before.
                if summary.is_tearing() {
                    format!("tearing, {scanout}")
                } else {
                    format!("{mode}, {start}, {scanout}")
                },
                session.drawn_too_early().is_some() || session.is_composited(),
            ),
            Some(game) => {
                let place = desktop(game);
                let mut text = format!(
                    "{place} does not tell what it does with each frame, only the patched niri does"
                );
                let clocks = session.latest_clocks();
                let other_gpu = clocks.is_some_and(|clocks| clocks.monitor_gpu.is_some());
                if other_gpu {
                    text +=
                        "\nmaybe no direct scanout, as lazer runs on another GPU than the monitor";
                }
                ("desktop", text, other_gpu)
            }
        });
        if let Some(frames) = session.tearing_stopped() {
            let why = self.why_no_tearing();
            let text = format!("{} did not tear: {why}", plural(frames, "frame"));
            items.push(("tearing", text, true));
        }
        if let Some((text, bad)) = session.niri_timing() {
            items.push(("timing", text, bad));
        }
        let now = session.latest_clocks();
        let temperatures = [
            (
                "CPU",
                now.and_then(|now| now.cpu_temperature),
                session.hottest.0,
            ),
            (
                "GPU",
                now.and_then(|now| now.gpu_temperature),
                session.hottest.1,
            ),
        ];
        let parts: Vec<String> = temperatures
            .into_iter()
            .filter_map(|(name, now, hottest)| {
                let (now, hottest) = (now?, hottest?);
                Some(format!("{name} {now} °C, up to {hottest}"))
            })
            .collect();
        if let Some(sound) = session.sound() {
            let buffer = &sound.buffer;
            let mut text = format!(
                "card {}, {} Hz, buffer {:.2} ms, ",
                buffer.card,
                thousands(buffer.rate.into()),
                buffer.ms(buffer.buffer.into())
            );
            if buffer.shared {
                text.insert_str(0, "sound server, ");
            }
            let in_maps = session.sound_in_maps();
            text += &match sound.ran_out {
                0 => format!(
                    "drained by up to {:.2} ms",
                    buffer.ms(buffer.buffer.into()) - sound.left
                ),
                n => match in_maps {
                    Some(maps) => {
                        let others = sound.crackles.saturating_sub(maps.crackles);
                        let others = match others {
                            0 => String::new(),
                            _ => format!(", {others} in menus or right after a start"),
                        };
                        maps.text() + &others
                    }
                    None => {
                        let cuts = format!("cut out {}{}", at_least(n), plural(n, "time"));
                        format!("{}, {cuts}", sound.crackles_text())
                    }
                },
            };
            if buffer.too_tight() {
                let ahead = buffer.ms(buffer.reads_ahead.into());
                text +=
                    &format!("\nit can crackle all the time: the card reads {ahead:.2} ms ahead");
            }
            // In menus, nobody plays, and a larger buffer does not help while lazer loads.
            let crackles = match in_maps {
                Some(maps) => !maps.is_rare(),
                None => sound.ran_out > 0,
            };
            let bad = crackles || buffer.too_tight();
            let causes = session.delays_sound();
            if bad && !buffer.too_tight() && !causes.is_empty() {
                let names: Vec<_> = causes.iter().map(|(name, _)| &name[..]).collect();
                text += &format!(
                    "\nfix these warnings of the doctor first: {}",
                    names.join(", ")
                );
            } else if bad && buffer.shared {
                text += "\npick your sound card as ALSA device in the launcher, so that lazer has it for itself";
            } else if bad {
                text += &format!("\n{}", buffer.next_step_text());
                if !buffer.too_tight() {
                    text += "\nif that does not help, osu-perf doctor --watch-sound says why while you play";
                }
            }
            items.push(("sound", text, bad));
        }
        if let Some((text, bad)) = session.hit_sound_files(if only_tips { 3 } else { usize::MAX }) {
            items.push(("hit sounds", text, bad));
        }
        if session.on_battery {
            let text = "on battery, so the CPU and the GPU can be slower";
            items.push(("power", text.to_owned(), true));
        }
        if let Some((before, lowest, since)) = session.cpu_slowed_down() {
            let (before, lowest) = (thousands(before.into()), thousands(lowest.into()));
            let mut text = format!(
                "slowed down from {before} to {lowest} MHz at {}, probably because it got too hot or needed too much power",
                self.clock(since * 1_000_000)
            );
            if let Some((limit, fps)) = self.lower_limit() {
                text += &format!(
                    "\nset the frame limiter of lazer to \"{limit}x refresh rate\" ({fps:.0} fps), so that it stays cooler and faster"
                );
                // Before it unlocked the limiter while the compositor tears.
                if session.log().0 {
                    text +=
                        "\nif it is locked, turn off JIT VSync in the launcher, or update lazer";
                }
            }
            items.push(("CPU", text, true));
        }
        if let Some(now) = now.and_then(|now| now.gpu_memory_mhz) {
            let clocks = session.seconds.iter().filter_map(|s| s.clocks.as_ref());
            let lowest = clocks.filter_map(|clocks| clocks.gpu_memory_mhz).min();
            let mut text = format!("GPU memory {} MHz", thousands(now.into()));
            if let Some(lowest) = lowest.filter(|lowest| *lowest < now) {
                text += &format!(", lowest {}", thousands(lowest.into()));
            }
            items.push(("clocks", text, false));
        }
        if session.gpu_sleeps() {
            let mut text = "the GPU sleeps between frames, so each one takes longer".to_owned();
            if let Some(device) = now.and_then(|now| now.gpu_device.as_deref()) {
                text += ". To keep it awake until a reboot:\n";
                // The file takes a binary number: 0 forbids the sleep.
                text += &format!(
                    r"printf '\0\0\0\0' | sudo tee /sys/kernel/debug/dri/{device}/amdgpu_gfxoff"
                );
            }
            items.push(("sleep", text, true));
        }
        if !parts.is_empty() {
            let is_hot = [session.hottest.0, session.hottest.1]
                .iter()
                .any(|hottest| !hot(*hottest).is_empty());
            let text = if is_hot {
                format!("{}: so hot, they can clock down", parts.join(", "))
            } else {
                parts.join(", ")
            };
            items.push(("heat", text, is_hot));
        }
        let checks = session.doctor_checks();
        if !checks.is_empty() && self.doctor.is_none() {
            match self.doctor_tips() {
                0 => items.push(("doctor", "no warnings".to_owned(), false)),
                n => {
                    let see = if self.interactive {
                        "press d"
                    } else {
                        "see osu-perf doctor"
                    };
                    let text = format!("{}, {see}", plural(n, "tip"));
                    items.push(("doctor", text, true));
                }
            }
        }
        if only_tips {
            items.retain(|(_, _, tip)| *tip);
        }
        if items.is_empty() {
            return Vec::new();
        }
        let mut lines = vec![Line::styled("  Settings", BOLD)];
        let count = items.len();
        for (i, (name, text, tip)) in items.into_iter().enumerate() {
            let branch = if i + 1 == count { "└─" } else { "├─" };
            let below = if i + 1 == count { " " } else { "│" };
            let text = if tip { format!("💡 {text}") } else { text };
            let columns = self.width.saturating_sub(19).max(20);
            for (row, text) in text::wrap(&text, columns).into_iter().enumerate() {
                let start = if row == 0 {
                    format!("  {branch} {name:<11}")
                } else {
                    format!("  {below}{:16}", "")
                };
                let style = if tip { color(Color::Tip) } else { PLAIN };
                lines.push(Line::plain(start).with(text, style));
            }
        }
        lines
    }

    fn keys(&self, scroll: Option<String>) -> Line {
        let fit = if self.fitted {
            "z full height"
        } else {
            "z fit height"
        };
        let text = if !self.session.has_frames() {
            "d doctor   Ctrl+Q quit".to_owned()
        } else if self.zoomed {
            format!(
                "←→ frame   +- zoom   n next stutter   s next hit sound   {fit}   Esc back to the column   d doctor   ? all keys   Ctrl+Q quit"
            )
        } else if self.selection.is_some() {
            format!(
                "←→ column   +- zoom   n next stutter   Enter frames   {fit}   Esc back to the whole session   d doctor   ? keys   Ctrl+Q quit"
            )
        } else {
            let details = if self.details {
                "Esc less"
            } else {
                "Tab details"
            };
            format!(
                "←→ pick a column   +- zoom   n next stutter   Enter frames   {fit}   {details}   d doctor   ? keys   Ctrl+Q quit"
            )
        };
        self.fitting_keys(&text, scroll)
    }

    /// Without the last keys which have no room, but always with the ones for more and to quit.
    fn fitting_keys(&self, text: &str, scroll: Option<String>) -> Line {
        let mut keys: Vec<&str> = scroll
            .as_deref()
            .into_iter()
            .chain(text.split("   "))
            .collect();
        let fits = |keys: &[&str]| text::width(&keys.join("   ")) + 2 <= self.width;
        while keys.len() > 4 && !fits(&keys) {
            keys.remove(keys.len() - 4);
        }
        Line::styled(format!("  {}", keys.join("   ")), DIM)
    }

    /// The color for this many milliseconds more than normal.
    fn severity(&self, more: f32) -> Option<Color> {
        match more / self.session.output.refresh().max(0.001) {
            share if share < 0.05 => None,
            share if share < 0.2 => Some(Color::Warn),
            share if share < 0.5 => Some(Color::Bad),
            _ => Some(Color::Worst),
        }
    }

    fn clock_millis(&self, monotonic_us: u64) -> String {
        let millis = self.session.wall.unix_us(monotonic_us) / 1000 % 1000;
        format!("{}.{millis:03}", self.clock(monotonic_us))
    }

    /// The local time of a moment of the monotonic clock.
    fn clock(&self, monotonic_us: u64) -> String {
        let unix = (self.session.wall.unix_us(monotonic_us) / 1_000_000) as libc::time_t;
        // SAFETY: localtime_r fills the struct, for which all zeros are valid too.
        let time = unsafe {
            let mut time = std::mem::zeroed();
            libc::localtime_r(&unix, &mut time);
            time
        };
        format!("{:02}:{:02}:{:02}", time.tm_hour, time.tm_min, time.tm_sec)
    }
}

impl Candle {
    /// Gray only means that it is outside of maps.
    fn bar_style(&self) -> Style {
        match self.stutter_style() {
            _ if self.outside => DIM,
            style => style,
        }
    }

    fn stutter_style(&self) -> Style {
        match self.longest_stay {
            0 => PLAIN,
            // Also right after a break: a column with less time must not lose the color.
            stay => color(stay_color(stay)),
        }
    }
}

/// Whether the session still has each frame since this second.
fn keeps_all(session: &Session, first: u64) -> bool {
    let (Some(oldest), Some((start, _))) = (session.frames.front(), session.span()) else {
        return false;
    };
    oldest.shown / 1_000_000 <= first.max(start)
}

/// All frames of these seconds, or the ones which were kept.
pub fn frames_of(session: &Session, first: u64, seconds: u64) -> Vec<Frame> {
    let (from, to) = (first * 1_000_000, (first + seconds) * 1_000_000);
    if keeps_all(session, first) {
        let start = session.frames.partition_point(|frame| frame.shown < from);
        let frames = session.frames.range(start..);
        return frames.take_while(|f| f.shown < to).copied().collect();
    }
    let mut frames: Vec<Frame> = [&session.seconds, &session.outside_seconds]
        .into_iter()
        .flat_map(|list| &list[list.partition_point(|s| s.time < first)..])
        .filter(|second| second.time < first + seconds)
        .flat_map(|second| second.notable.iter().chain(&second.slowest))
        .copied()
        .collect();
    frames.sort_by_key(|frame| frame.shown);
    frames.dedup();
    frames
}

/// 1st, 2nd, 3rd, 4th, 11th, 21st, …
fn ordinal(n: u64) -> String {
    let suffix = match (n % 10, n % 100) {
        (_, 11..=13) => "th",
        (1, _) => "st",
        (2, _) => "nd",
        (3, _) => "rd",
        _ => "th",
    };
    format!("{}{suffix}", thousands(n))
}

/// Chips clock down near their limit, which is about 95 to 105 °C.
fn hot(temperature: Option<u32>) -> String {
    let hot = temperature.filter(|temperature| *temperature >= 90);
    hot.map_or(String::new(), |hot| format!(", and got {hot} °C hot"))
}

/// What a thread did instead of its work.
fn held_text(held: &Held, up_to: &str) -> String {
    let (thread, ms) = (held.thread(), held.ms);
    match held.why {
        Why::Waited => format!("the {thread} thread waited {up_to}{ms:.2} ms for a CPU"),
        Why::Collected => format!(".NET paused lazer for {up_to}{ms:.2} ms"),
        Why::Slept => {
            format!("the {thread} thread slept {up_to}{ms:.2} ms, probably for a lock or a driver")
        }
        Why::Worked => format!("the {thread} thread worked for {up_to}{ms:.2} ms"),
    }
}

/// Whether the lower clock accounts for most of the time which a step took longer than usual.
fn clock_explains(usual: f32, slow: f32, late_mhz: u32, good_mhz: u32) -> bool {
    let slower = usual * good_mhz as f32 / late_mhz.max(1) as f32;
    slower - usual >= (slow - usual) / 2.
}

fn freeze_reason(frame: &Frame) -> String {
    let steps = frame.steps();
    let gap = frame.gap as f32 / 1000.;
    if frame.full {
        let slow = [
            (UPDATES, "an update took"),
            (DRAWS, "drawing took"),
            (GPU, "the GPU took"),
        ];
        for (step, text) in slow {
            if steps[step] > gap * 0.5 {
                let held = frame.held.filter(|held| held.why != Why::Worked);
                let held = held.map(|held| format!(", {}", held_text(&held, "")));
                return format!("{text} {:.0} ms{}", steps[step], held.unwrap_or_default());
            }
        }
        return "reason unknown: no step was slow".to_owned();
    }
    "reason unknown".to_owned()
}

fn stay_color(stay: u16) -> Color {
    match stay {
        0..=2 => Color::Warn,
        3..=5 => Color::Bad,
        _ => Color::Worst,
    }
}

/// The cells from the bottom to the top.
pub fn candle_cells(latency: &Histogram, usual: f32, heights: Heights, rows: usize) -> Vec<char> {
    if rows == 1 && latency.count() > 0 {
        return vec![FOLDED];
    }
    let halves = rows * 2;
    let mut cells = vec![' '; rows];
    let quantiles = [0., 0.25, 0.75, 1.].map(|share| latency.quantile(share));
    let [Some(min), Some(low), Some(high), Some(max)] = quantiles else {
        return cells;
    };
    let half = |ms: f32| heights.part(ms, halves);
    let is_below = min < heights.bottom;
    let (min, low, high, max) = (half(min), half(low), half(high), half(max));
    // One which is all above the chart would only be an arrow, or float below it. So it starts at what is
    // usual.
    let highest = if max > halves { halves - 4 } else { halves - 1 };
    // A fitted chart leaves those out on purpose, and a long menu would be a wall there.
    let low = if low > highest && heights.bottom == 0. {
        half(usual).min(highest)
    } else {
        low
    };
    let min = min.min(low);
    let high = high.max(low + 1);
    let weight = |i: usize| match i {
        i if (low..high).contains(&i) => 2,
        i if (min..max).contains(&i) => 1,
        _ => 0,
    };
    for (row, cell) in cells.iter_mut().enumerate() {
        *cell = match (weight(row * 2 + 1), weight(row * 2)) {
            (1, 1) => '│',
            (2, 2) => '┃',
            (1, 2) => '╽',
            (2, 1) => '╿',
            (0, 1) => '╷',
            (1, 0) => '╵',
            (0, 2) => '╻',
            (2, 0) => '╹',
            _ => ' ',
        };
    }
    if max > halves {
        cells[rows - 1] = '▲';
    }
    if is_below {
        cells[0] = '▼';
    }
    cells
}

/// The line of the cursor in this row. It ends half a cell before a candle, to not look like a part of it.
fn cursor_cell(cells: &[char], row: usize) -> char {
    let above = cells.get(row + 1).copied().unwrap_or(' ');
    let below = row.checked_sub(1).map_or(' ', |row| cells[row]);
    if "┃│╿╽╹╵".contains(below) {
        '╵'
    } else if "┃│╿╽╻╷".contains(above) {
        '╷'
    } else {
        '┊'
    }
}

fn axis(row: usize, heights: Heights, rows: usize) -> Line {
    let label = match row {
        _ if rows == 1 => return Line::styled(format!("{:>12} │", "frames"), DIM),
        _ if row == rows - 1 => format!("{:.1} ms", heights.top),
        _ if row == heights.row(heights.middle(), rows) => format!("{:.1} ms", heights.middle()),
        0 if heights.bottom > 0. => format!("{:.1} ms", heights.bottom),
        0 => "0".to_owned(),
        _ => return Line::styled(format!("{:>LEFT$}", "│"), DIM),
    };
    Line::styled(format!("{label:>12} ┤"), DIM)
}

/// The title also tells if the chart does not start at 0.
fn titled(what: &str, around: Option<Heights>) -> String {
    let Some(Heights { bottom, top }) = around else {
        return what.to_owned();
    };
    match what.split_once(", from") {
        Some((name, from)) => format!("{name}, only {bottom:.1} to {top:.1} ms, from{from}"),
        None => format!("{what}, only {bottom:.1} to {top:.1} ms"),
    }
}

fn axis_at(ms: f32) -> Line {
    Line::styled(format!("{:>12} ┤", format!("{ms:.1} ms")), DIM)
}

pub fn plural(count: u32, thing: &str) -> String {
    let count_text = thousands(count.into());
    if count == 1 {
        format!("{count_text} {thing}")
    } else {
        format!("{count_text} {thing}s")
    }
}

pub fn thousands(number: u64) -> String {
    let digits = number.to_string();
    let mut out = String::new();
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

/// Older versions of niri do not tell the blanking, and tearing does not wait for it.
fn shown_steps(spread: &Spread) -> usize {
    match spread.steps[BLANKING].max() > 0. {
        true => STEPS,
        false => BLANKING,
    }
}

/// Why VRR made the refresh before this frame longer.
fn stretched_reason(by: u32, step: usize, steps: &[f32; STEPS], usual: &[f32; STEPS]) -> String {
    let by = by as f32 / 1000.;
    let why = match step {
        WAITS_FOR_UPDATE => "the frame came late to niri, but no step was slow".to_owned(),
        NIRI => "niri started late".to_owned(),
        WAITS_FOR_SCREEN => "niri was done in time, but it was shown late".to_owned(),
        _ => {
            let name = match step {
                RENDERS => "niri renders",
                step => STEP_NAMES[step],
            };
            let (ms, usual) = (steps[step], usual[step]);
            format!("\"{name}\" took {ms:.2} ms, usually {usual:.2}")
        }
    };
    format!("{by:.2} ms too long: {why}")
}

/// The name of the desktop in a sentence.
fn desktop(game: &Game) -> String {
    let name = match game.desktop.as_str() {
        "" => "this desktop",
        name => name,
    };
    let x11 = if game.x11 { " on X11" } else { "" };
    format!("{name}{x11}")
}

impl View<'_> {
    /// How many lines of the help have no room.
    pub fn help_scroll(&self) -> usize {
        let count = self.help_lines().len();
        if count <= self.height {
            0
        } else {
            count - self.height.saturating_sub(1).min(count)
        }
    }

    fn help_page(&self, first: usize) -> Vec<Line> {
        let lines = self.help_lines();
        let last = self.help_scroll();
        if last == 0 {
            return lines;
        }
        let (count, first) = (lines.len(), first.min(last));
        let rows = count - last;
        let mut page: Vec<Line> = lines.into_iter().skip(first).take(rows).collect();
        let text = format!(
            "  ↑↓ scroll, {}-{} of {count}   Esc back",
            first + 1,
            first + rows
        );
        page.push(Line::styled(text, DIM));
        page
    }

    fn help_lines(&self) -> Vec<Line> {
        let keys = [
            (
                "← →",
                "pick the column before or after; in single frames, the frame before or after",
            ),
            (
                "↑ ↓",
                "scroll, also with the mouse wheel, Page Up and Page Down; the chart gets smaller first",
            ),
            (
                "+ -",
                "less or more time in a column, from single frames to the whole session",
            ),
            (
                "z",
                "fit the height of the chart to the frames in maps, or show it from 0 again; small differences look big then",
            ),
            ("n N", "the next or previous stutter"),
            (
                "s S",
                "the next or previous frame after a key press with a hit sound",
            ),
            (
                "Enter",
                "single frames: a column for each, and for a refresh without one",
            ),
            (
                "Esc",
                "go back: from single frames to the column, to the whole session, then to the summary",
            ),
            (
                "Tab",
                "the steps, the audio buffer and all settings of the whole session, or only the summary",
            ),
            (
                "d",
                "check the settings of the system and of lazer, as osu-perf doctor does",
            ),
            (
                "?",
                "this page: the keys, and what the chart and the steps mean",
            ),
            ("Ctrl+Q", "quit"),
        ];
        let mut lines = vec![Line::styled("  Keys", BOLD)];
        for (key, text) in keys {
            lines.extend(self.wrapped(Line::plain(format!("  {key:<8}")), "", 10, text, PLAIN));
        }
        lines.push(Line::new());
        lines.push(Line::styled("  The chart", BOLD));
        for (sign, text) in [
            ("┃", "the middle half of the frames"),
            ("│", "all frames"),
            ("▲ ▼", "goes on above or below the chart"),
            (
                "",
                "Lower is faster, shorter is smoother. In color: a frame came late.",
            ),
        ] {
            lines.extend(self.wrapped(Line::plain(format!("  {sign:<8}")), "", 10, text, PLAIN));
        }
        lines.push(Line::new());
        lines.push(Line::styled("  The steps", BOLD));
        for (name, text) in [
            (
                "picture latency",
                "from a mouse move until the monitor starts to show it, on average",
            ),
            (
                COMPOSITOR_VSYNC,
                "your move waits for the next refresh; only tearing or more Hz make it shorter",
            ),
            (
                STEP_NAMES[WAITS_FOR_UPDATE],
                "your move waits for the next frame of lazer; more fps make it shorter",
            ),
            (
                STEP_NAMES[WAITS_FOR_SCREEN],
                "niri is done a bit early, so that no frame comes too late",
            ),
            (
                STEP_NAMES[BLANKING],
                "the pause between two pictures; it depends on the monitor and its mode",
            ),
            (
                "reaches screen middle",
                "the picture is sent line by line: the top shows earlier, the bottom later",
            ),
            (
                "sound latency",
                "from a key press until the sound card plays the hit sound",
            ),
            (
                "on its way over USB",
                "has left the buffer, but is not in the DAC yet: an estimate of the driver, on average",
            ),
            (
                "(Td 0.002ms)",
                "time difference: how far a second measurement of the same time is away, at most",
            ),
            (
                "",
                "Picture: the times of lazer against those of niri. One frame that took long on the way to niri also makes it large. When the frame was shown has only one source, so an error there does not show up.",
            ),
            (
                "",
                "Sound: how full the buffer really was, against the calculated steps. The steps before it have only one source.",
            ),
            ("(Td ?)", "nothing measured it a second time"),
            (
                "",
                "Not included: the mouse, the keyboard, the DAC (the chip that turns the sound into a signal for the headphones) and its own buffer, and the headphones.",
            ),
        ] {
            lines.extend(self.wrapped(Line::plain(format!("  {name:<23}")), "", 25, text, PLAIN));
        }
        lines.push(Line::new());
        lines.push(Line::plain(
            "  The panel records while the game has the focus.",
        ));
        lines.push(Line::plain(
            "  A selection ends when you go back to the game.",
        ));
        lines
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slow_press_fits_the_scale() {
        let mut session = Session::default();
        let buffer = SoundBuffer {
            rate: 44_100,
            period: 8,
            buffer: 16,
            ..SoundBuffer::default()
        };
        session.finish();
        let view = View {
            session: &session,
            selection: None,
            zoomed: false,
            scroll: 0,
            zoom: Zoom::default(),
            fitted: false,
            help: None,
            details: true,
            doctor: None,
            live: false,
            interactive: false,
            last_latency: None,
            width: 150,
            height: 50,
        };
        let draw = |judges: f32| {
            let numbers = |usual, this| Numbers::new(usual, usual, usual).select(Some(this), None);
            let step = |name, usual, this| SoundStep::new(name, numbers(usual, this), "█", PLAIN);
            let steps = vec![
                step("lazer judges the hit", 0.22, judges),
                step("waits for audio thread", 0.03, 0.03),
            ];
            let lines =
                view.sound_waterfall(String::new(), steps, numbers(0.25, judges + 0.03), &buffer);
            lines
                .iter()
                .map(|line| line.render(150, false))
                .collect::<Vec<_>>()
        };
        let usual = draw(0.22);
        let slow = draw(4.69);
        assert!(slow[1].ends_with("5.0 ms"), "{}", slow.join("\n"));
        assert!(!usual[1].ends_with("5.0 ms"));
        for lines in [usual, slow] {
            assert!(!lines.join("\n").contains('▶'), "{}", lines.join("\n"));
            // The last step has a bar of its own.
            assert!(lines.last().unwrap().contains('█'));
        }
    }

    #[test]
    fn the_scroll_bar_is_at_the_end_only_at_the_end() {
        assert_eq!(scroll_mark(0, 0, 40), None);
        for (last, rows) in [(1, 40), (30, 40), (500, 40), (7, 3), (90, 10)] {
            let marks = (0..=last).map(|scroll| scroll_mark(scroll, last, rows).unwrap());
            let marks: Vec<_> = marks.collect();
            assert!(marks.is_sorted_by_key(|mark| mark.start), "{marks:?}");
            assert_eq!(marks[0].start, 0);
            assert_eq!(marks[last].end, rows);
            if rows - marks[0].len() > 2 {
                assert!(
                    marks[1..last]
                        .iter()
                        .all(|mark| mark.start > 0 && mark.end < rows)
                );
            }
        }
    }

    #[test]
    fn the_labels_fit_next_to_a_full_chart() {
        for width in [120, 130, 150, 200] {
            let used = LEFT + candle_columns(width);
            let legend = "  ╱ tearing (great)   ▪ direct (good)   ■ composited (bad)";
            for label in [
                legend.to_owned(),
                LATE_LEGEND.to_owned(),
                format!("  {RISK_LEGEND}"),
            ] {
                assert!(used + label.chars().count() <= width, "{width}: {label}");
            }
        }
    }

    #[test]
    fn one_composited_frame_marks_a_column() {
        assert!(Scanout::of(100, 1, 99, 0) == Some(Scanout::Composited));
        assert!(Scanout::of(100, 0, 51, 0) == Some(Scanout::Torn));
        assert!(Scanout::of(100, 0, 50, 0) == Some(Scanout::Direct));
        assert!(Scanout::of(0, 0, 0, 0).is_none());
        // With Adaptive VSync, one late frame which tore is enough too.
        assert!(Scanout::of(100, 0, 1, 1) == Some(Scanout::TornLate));
        assert!(Scanout::of(100, 1, 1, 1) == Some(Scanout::Composited));
    }
    use crate::input;
    use crate::session::simulate::{Second as Story, Simulation, story};

    #[test]
    fn a_column_without_stutter_says_so() {
        let mut session = Session::default();
        for line in Simulation::default().run(&story("stutter")).lines() {
            session.add(input::parse(line).unwrap().unwrap());
        }
        session.finish();
        let candles = Candles::all(&session, 150, Zoom::default());
        let frame = session.frames.iter().next().unwrap();
        let (mut quiet, mut late) = (0, 0);
        for candle in &candles.list {
            let view = View {
                session: &session,
                selection: Some(Selection {
                    second: candle.first,
                    frame: *frame,
                }),
                zoomed: false,
                scroll: 0,
                zoom: Zoom::default(),
                fitted: false,
                help: None,
                details: true,
                doctor: None,
                live: false,
                interactive: true,
                last_latency: None,
                width: 150,
                height: 50,
            };
            let lines = view.stutter(&candles);
            let text: String = lines.iter().map(|line| line.render(150, false)).collect();
            assert!(!(candle.stay() > 0 && text.contains("no issue")), "{text}");
            quiet += u32::from(text.contains("no issues found"));
            late += u32::from(candle.stay() > 0);
        }
        assert!(quiet > 0 && late > 0, "{quiet} {late}");
    }

    #[test]
    fn the_cursor_ends_before_the_candle() {
        let line = |candle: &str| -> String {
            let cells: Vec<char> = candle.chars().collect();
            let rows = cells.iter().enumerate();
            rows.map(|(row, cell)| match cell {
                ' ' => cursor_cell(&cells, row),
                cell => *cell,
            })
            .collect()
        };
        // From the bottom to the top.
        assert_eq!(line("┃┃┃     "), "┃┃┃╵┊┊┊┊");
        assert_eq!(line("┃┃╻     "), "┃┃╻┊┊┊┊┊");
        assert_eq!(line("    ╻   "), "┊┊┊╷╻┊┊┊");
        assert_eq!(line("    ╹   "), "┊┊┊┊╹╵┊┊");
        assert_eq!(line("  ╻╿│   "), "┊╷╻╿│╵┊┊");
        assert_eq!(line("  │╽╻   "), "┊╷│╽╻┊┊┊");
        assert_eq!(line("  ╵╻    "), "┊┊╵╻┊┊┊┊");
    }

    #[test]
    fn short_counts_fit() {
        let all = [999, 1000, 3321, 9949, 9950, 9999, 147_905].map(short);
        assert_eq!(all, ["999", "1k", "3.3k", "9.9k", "10k", "10k", "148k"]);
    }

    #[test]
    fn late_sound_is_an_issue_of_its_column() {
        let mut session = Session::default();
        for line in Simulation::default().run(&story("xruns")).lines() {
            session.add(input::parse(line).unwrap().unwrap());
        }
        session.finish();
        let candles = Candles::all(&session, 150, Zoom::default());
        let frame = *session.frames.iter().next().unwrap();
        let mut late = 0;
        for candle in &candles.list {
            let first = candle.first;
            let view = View {
                session: &session,
                selection: Some(Selection {
                    second: first,
                    frame,
                }),
                zoomed: false,
                scroll: 0,
                zoom: Zoom::default(),
                fitted: false,
                help: None,
                details: true,
                doctor: None,
                live: false,
                interactive: true,
                last_latency: None,
                width: 150,
                height: 50,
            };
            let lines = view.stutter(&candles);
            let text: String = lines.iter().map(|line| line.render(150, false)).collect();
            if candle.xrun_risk.is_some_and(|risk| risk >= 1.) {
                assert!(!text.contains("no issue"), "{text}");
                late += u32::from(text.contains("written too late"));
            }
        }
        assert!(late > 0);
    }

    #[test]
    fn no_stutter_disappears_with_more_time_in_a_column() {
        // Menus and maps in the same column, with stutter in both.
        let mut seconds = story("smooth");
        for _ in 0..5 {
            seconds.extend([Story::Menu, Story::Good, Story::Good]);
            seconds.extend([Story::Display, Story::Good]);
        }
        let mut session = Session::default();
        for line in Simulation::default().run(&seconds).lines() {
            session.add(input::parse(line).unwrap().unwrap());
        }
        session.finish();
        // A stutter in each menu, as the simulation has none.
        for second in &mut session.outside_seconds {
            second.longest_stay = 7;
            second.lost[Cause::Freeze as usize] = 6;
        }
        let mut both = 0;
        for seconds in [1, 2, 5, 10] {
            let candles = Candles::part(&session, seconds, 0, usize::MAX);
            for candle in &candles.list {
                let of = |list: &[Second]| {
                    let time = candle.first..candle.first + seconds;
                    let list = list.iter().filter(|second| time.contains(&second.time));
                    list.map(|second| second.longest_stay).max().unwrap_or(0)
                };
                let (map, menu) = (of(&session.seconds), of(&session.outside_seconds));
                assert_eq!(candle.stay(), if map > 0 { map } else { menu });
                // The number of a menu never gets the color of a map.
                assert_eq!(
                    candle.is_only_menu(),
                    !candle.outside && map == 0 && menu > 0
                );
                both += u32::from(map > 0 && menu > map);
                assert_eq!(candle.cause().is_some(), map.max(menu) > 0);
            }
        }
        assert!(both > 0);
    }
}
