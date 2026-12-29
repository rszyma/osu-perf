//! Draws the panel.

use std::cmp::Ordering;
use std::collections::BTreeMap;

use crate::input::{Check, Clocks, Game, SoundBuffer};
use crate::session::{
    Cause, CauseSummary, DRAWS, Frame, GPU, Held, Histogram, KeyPress, LateReason, NIRI,
    PressTimes, RENDERS, STEPS, Second, Session, SoundLevels, Summary, TO_NIRI, UPDATES,
    WAITS_FOR_NIRI, WAITS_FOR_SCREEN, WAITS_FOR_UPDATE, Why, at_least,
};
use crate::text::{self, BLOCK, BOLD, Color, DIM, Line, PLAIN, Style, color};

/// Where the charts start.
const LEFT: usize = 14;
/// The labels to the right of the strips.
const LABELS: usize = 66;
const ROWS: usize = 8;
const WATERFALL: usize = 24;
/// Where the waterfall starts.
const WATERFALL_LEFT: usize = 53;
/// How many columns the steps of all frames have at most.
const SUMMARY: usize = 50;
/// The most columns of a chart. With more, it is hard to see at a glance.
const WIDEST: usize = 120;
/// The fewest columns of the zoomed chart, if the terminal has room for them.
const ZOOM_COLUMNS: usize = 60;

const STEP_NAMES: [&str; STEPS] = [
    "move waits for frame",
    "updates",
    "update waits to draw",
    "CPU prepares",
    "GPU draws",
    "on the way to niri",
    "frame waits for niri",
    "renders",
    "waits for monitor",
];
/// All steps after the GPU, if no niri tells them apart.
const AFTER_GPU: &str = "waits until shown";
const IS_WORK: [bool; STEPS] = [false, true, false, true, true, false, false, true, false];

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
    /// The refreshes of a column in the chart of the frames are 2 to the power of this.
    pub doubled: u32,
    /// The column of the selection before the zoom.
    pub at: Option<usize>,
    /// How many levels closer than that it is.
    pub steps: u32,
}

impl Zoom {
    fn refreshes(&self) -> u32 {
        1 << self.doubled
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
        time / (u64::from(session.output.refresh_us.max(1)) * u64::from(self.refreshes()))
    }

    /// The largest `doubled`, before a column has a second.
    pub fn most_doubled(session: &Session) -> u32 {
        (750_000 / session.output.refresh_us.max(1)).max(1).ilog2()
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
    pub help: bool,
    /// Whether the whole session shows all it knows, and not only the summary.
    pub details: bool,
    pub doctor: Option<DoctorPage>,
    /// Whether there are keys to press.
    pub interactive: bool,
    /// The typical latency when the user played the last time, in milliseconds.
    pub last_latency: Option<f32>,
    pub width: usize,
    pub height: usize,
}

/// How the frames of a column got to the screen. Only direct scanout can tear, so each frame is one of
/// three.
#[derive(Clone, Copy, PartialEq)]
enum Scanout {
    Direct,
    Torn,
    Composited,
}

impl Scanout {
    /// None without frames. Composited is bad, so a single such frame is enough for the mark.
    fn of(frames: u32, composited: u32, torn: u32) -> Option<Self> {
        match (frames, composited) {
            (0, _) => None,
            (_, 0) if torn * 2 > frames => Some(Self::Torn),
            (_, 0) => Some(Self::Direct),
            _ => Some(Self::Composited),
        }
    }

    /// A line, the same line in pieces, and a block on it, which also differ without colors.
    fn look(self) -> (char, Style) {
        match self {
            Self::Direct => ('━', DIM),
            Self::Torn => ('▪', color(Color::Osu)),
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
    /// The largest share of the sound buffer that was used up.
    buffer_used: Option<f32>,
    /// Whether less was left than the card reads ahead.
    read_ahead: bool,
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
        let left = sound.left.max(0);
        self.read_ahead |= sound.reads_ahead > 0 && left <= sound.reads_ahead.into();
        let share = 1. - left as f32 / sound.buffer.max(1) as f32;
        if self.buffer_used.is_none_or(|most| share > most) {
            self.buffer_used = Some(share);
        }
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
            let cell = cell.filter(|(c, _)| *c != '┊' || i as f32 == target);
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

/// What the cells of the row "audio buffer" mean.
const BUFFER_LEGEND: &str = "▇ stayed full (good)   ▁ nearly empty (bad)   x empty (xrun)";

/// A cell of that row, for the largest share of the buffer that was used. It shows what was left.
fn buffer_cell(cut_out: bool, used: f32, too_late: bool) -> (char, Style) {
    let style = match (cut_out, too_late) {
        (true, _) => return ('x', color(Color::Worst)),
        (_, true) => color(Color::Warn),
        _ => PLAIN,
    };
    let left = (1. - used).clamp(0., 1.);
    (bar(((left * 8.).round() as usize).max(1) - 1), style)
}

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

/// A part of the panel. In a small terminal, the parts with the lowest priority go first.
struct Part {
    priority: u8,
    /// How many of its lines are still useful alone.
    least: usize,
    lines: Vec<Line>,
}

/// The scale of a waterfall.
struct Scale {
    /// The milliseconds at its right end.
    end: f32,
    columns: usize,
}

impl Scale {
    fn column(&self, ms: f32) -> usize {
        (ms / self.end * self.columns as f32).round() as usize
    }

    /// Adds the bar of a step, and how much longer the step can take. ▶ if it is longer than the scale.
    fn bar(&self, line: &mut Line, start: f32, typical: f32, slow: f32, cell: &str, style: Style) {
        let columns = self.columns;
        let from = self.column(start).min(columns - 1);
        let to = self.column(start + typical).clamp(from + 1, columns);
        if self.column(start + typical) > columns {
            let from = self.column(start).min(columns);
            line.pad_to(WATERFALL_LEFT + from);
            line.push(cell.repeat(columns - from), style);
            line.push("▶", style);
            return;
        }
        line.pad_to(WATERFALL_LEFT + from);
        line.push(cell.repeat(to - from), style);
        let longest = self.column(start + slow);
        line.push("━".repeat(longest.min(columns).saturating_sub(to)), style);
        if longest > columns {
            line.push("▶", style);
        }
    }
}

/// A step of a key press on its way to the sound card, in milliseconds.
struct SoundStep {
    name: &'static str,
    typical: f32,
    /// The slowest 1 %, or this press if `exact`.
    other: f32,
    exact: bool,
    /// Not measured, but known from the settings of the sound card.
    calculated: bool,
    cell: &'static str,
    style: Style,
}

impl SoundStep {
    fn new(name: &'static str, typical: f32, other: f32, cell: &'static str, style: Style) -> Self {
        Self {
            name,
            typical,
            other,
            exact: false,
            calculated: false,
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
    let mut steps = [
        SoundStep::new("waits for next write", period / 2., period, "░", DIM),
        SoundStep::new("waits in the buffer", room, room, "░", DIM),
    ];
    for step in &mut steps {
        step.calculated = true;
    }
    steps
}

impl View<'_> {
    fn candles(&self) -> Candles {
        let second = self.selection.map(|selection| selection.second);
        Candles::shown(self.session, self.width, self.zoom, second)
    }

    pub fn draw(&self) -> Vec<Line> {
        let session = self.session;
        if self.help {
            return help();
        }
        if let Some(page) = self.doctor {
            return self.doctor_page(page);
        }
        let part = |priority, lines: Vec<Line>| Part {
            priority,
            least: lines.len(),
            lines,
        };
        // More than the parts whose length depends on the column, so that it is there for all columns or none.
        const BUFFER: u8 = 7;
        let mut parts = vec![part(9, self.header())];
        let in_map = session.summary.frames > 0;
        if !in_map && self.selection.is_none() {
            parts.push(part(9, self.waiting()));
            // What the menus tell already.
            if session.outside.frames > 0 && !session.niri_too_old {
                let candles = self.candles();
                parts.push(part(8, [self.path(), self.chart(&candles)].concat()));
                parts.push(part(BUFFER, self.summary()));
                if self.details {
                    parts.push(part(BUFFER, self.buffer(None)));
                }
                parts.push(part(3, self.settings(!self.is_report())));
            } else if session.without_niri.is_some() && session.app.is_some() {
                parts.push(part(BUFFER, self.buffer(None)));
                parts.push(part(4, self.sound_steps()));
                parts.push(part(3, self.settings(false)));
            }
        } else if let (true, Some(selection)) = (self.zoomed, self.selection) {
            parts.push(part(8, [self.path(), self.zoom(&selection)].concat()));
            parts.push(part(6, self.steps(&selection)));
            parts.push(part(4, self.sound_of(&selection)));
            parts.push(part(BUFFER, self.buffer(Some(&selection))));
        } else {
            let candles = self.candles();
            parts.push(part(8, [self.path(), self.chart(&candles)].concat()));
            // The steps belong to the selection. Without one, the causes say more.
            let (steps, causes) = if self.selection.is_some() {
                (6, 5)
            } else {
                (5, 6)
            };
            // The largest cause and its tip come first.
            parts.push(Part {
                least: 3,
                ..part(causes, self.padded_stutter(&candles))
            });
            // First all about the picture, then all about the sound.
            if let Some(selection) = &self.selection {
                parts.push(part(steps, self.steps(selection)));
                parts.push(part(4, self.sound_of(selection)));
                parts.push(part(BUFFER, self.buffer(Some(selection))));
            } else {
                parts.push(part(BUFFER, self.summary()));
                parts.push(part(4, self.regular_peaks().into_iter().collect()));
                parts.push(part(5, self.settings(!self.is_report())));
                if self.details {
                    parts.push(part(3, self.outside().into_iter().collect()));
                    parts.push(part(steps, self.all_steps()));
                    parts.push(part(4, self.sound_steps()));
                    parts.push(part(BUFFER, self.buffer(None)));
                }
            }
        }
        if self.selection.is_none()
            && (self.details || !in_map && !session.has_frames())
            && let Some(at) = parts.iter().rposition(|part| part.priority == BUFFER)
        {
            parts.insert(at + 1, part(BUFFER, self.background_buffer()));
        }
        if self.interactive {
            parts.push(part(9, vec![self.keys()]));
        }

        parts.retain(|part| !part.lines.is_empty());
        let height = |parts: &[Part]| {
            let lines: usize = parts.iter().map(|part| part.lines.len()).sum();
            lines + parts.len() - 1
        };
        let missing = height(&parts).saturating_sub(self.height);
        while height(&parts) > self.height {
            let Some(least) = (0..parts.len()).min_by_key(|i| parts[*i].priority) else {
                break;
            };
            if parts[least].priority >= 8 {
                break;
            }
            let over = height(&parts) - self.height;
            let part = &mut parts[least];
            if part.lines.len() >= part.least + over {
                part.lines.truncate(part.lines.len() - over);
                break;
            }
            parts.remove(least);
        }
        if self.interactive
            && missing > 0
            && height(&parts) < self.height
            && let Some(keys) = parts.last_mut()
        {
            let text = format!("  not everything fits: make the terminal {missing} rows higher");
            keys.lines.insert(0, Line::styled(text, color(Color::Tip)));
        }
        let mut lines = Vec::new();
        for (i, part) in parts.into_iter().enumerate() {
            if i > 0 {
                lines.push(Line::new());
            }
            lines.extend(part.lines);
        }
        lines
    }

    fn doctor_page(&self, page: DoctorPage) -> Vec<Line> {
        let checks = self.session.results();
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
        let checks = self.session.results();
        let mut lines = Vec::new();
        if self.session.has_frames() || self.session.sound().is_some() {
            lines = self.settings(false);
            lines.push(Line::new());
        }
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
                if !section.is_empty() {
                    lines.push(Line::new());
                }
                section = &check.section;
                lines.push(Line::styled(format!("  {section}"), BOLD));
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
                    lines.push(Line::plain(format!("{:INDENT$}{text}", "")));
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
            None => "osu-perf doctor --live",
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
        lines.push(self.headline());
        if session.counts_menus() && session.summary.lost > 0 {
            let text =
                "Menus and loading count too, as this lazer does not tell when it is in a map.";
            lines.push(Line::plain(text));
        }

        if let Some(latency) = session.typical_latency().filter(|_| self.is_report()) {
            let place = self.in_gameplay();
            let mut line = Line::plain(format!("Typical latency{place}: "));
            line.push(format!("{latency:.2} ms"), self.compared(latency));
            let other = session.steps_with(!session.summary.is_tearing());
            if let Some(other) = other.filter(|_| session.is_mixed()) {
                let other: f32 = other.iter().sum();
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
                let text = format!(" In the session before: {last:.2} ms.");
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
            lines.push(Line::styled(text, color(Color::Tip)));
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

    /// The time of a refresh, of the same frames as the typical steps. In milliseconds.
    fn typical_refresh(&self) -> f32 {
        let session = self.session;
        let summary = match session.summary.frames {
            0 => &session.outside,
            _ => &session.summary,
        };
        summary.refresh().unwrap_or(session.output.refresh())
    }

    /// The monitor draws from top to bottom, also with tearing, so a spot waits for half a refresh on
    /// average. In milliseconds. A guess of the refresh is too long if the game is slow.
    fn monitor_draws(&self) -> Option<f32> {
        let is_known = self.session.full() && !self.session.output.guessed;
        is_known.then(|| self.typical_refresh() / 2.)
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

    /// The largest step with VSync, and nothing in lazer or niri is slow then.
    fn explain_wait(&self, wait: f32) -> Vec<Line> {
        let between = wait * 2.;
        let text = match self.frames_per_refresh(wait) {
            Ordering::Equal => format!(
                "lazer already has your move, but the monitor takes one frame per refresh ({between:.2} ms), \
                 so it shows in the next one, on average {wait:.2} later. This is the cost of VSync, not a fault. \
                 Only tearing or a faster monitor makes it shorter."
            ),
            Ordering::Greater => format!(
                "lazer already has your move, but it shows in the next frame, on average {wait:.2} later. \
                 The patched lazer starts a frame at once for a key press, so keys hardly wait."
            ),
            Ordering::Less => format!(
                "lazer already has your move, but it shows a new frame only every {between:.2} ms, \
                 so it shows in the next one, on average {wait:.2} later. More fps make it shorter."
            ),
        };
        self.explain_step(STEP_NAMES[WAITS_FOR_UPDATE], &text)
    }

    fn explain_step(&self, name: &str, what: &str) -> Vec<Line> {
        let indent = 5 + name.len() + 2;
        let columns = self.width.min(118).saturating_sub(indent);
        let lines = text::wrap(what, columns).into_iter().enumerate();
        let lines = lines.map(|(i, text)| {
            let name = if i == 0 {
                format!("{name}:")
            } else {
                String::new()
            };
            let left = indent - 5;
            Line::styled(format!("     {name:<left$}{text}"), DIM)
        });
        lines.collect()
    }

    /// The color of the latency, if it is not like in the session before.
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
                (session.steps_with(true), " with tearing"),
                (session.steps_with(false), " without tearing"),
            ]
        } else {
            vec![(session.typical_steps(), "")]
        };
        for (i, (steps, mode)) in modes.into_iter().enumerate() {
            let Some(steps) = steps else {
                continue;
            };
            let latency: f32 = steps.iter().sum();
            let draws = self.monitor_draws();
            let about = if draws.is_some() { "≈" } else { "" };
            let mut line = row(if i == 0 { "Picture" } else { "" });
            let seen = latency + draws.unwrap_or(0.);
            line.push(format!("{about}{seen:.2} ms"), self.compared(latency));
            let refresh = self.typical_refresh();
            let is_vsync = self.frames_per_refresh(steps[WAITS_FOR_UPDATE]).is_eq();
            let text = match (session.full(), draws) {
                (true, Some(_)) => " until visible",
                (true, None) => " until the monitor gets it",
                (false, _) => " from when a frame is ready",
            };
            line.push(text, PLAIN);
            line.push(mode, PLAIN);
            if mode.is_empty() && session.full() && is_vsync && latency <= refresh {
                let hz = 1000. / refresh;
                line.push(format!(": good for VSync at {hz:.0} Hz"), PLAIN);
            }
            if let Some(last) = self.last_latency {
                let last = last + draws.unwrap_or(0.);
                line.push(format!("   before: {about}{last:.2}"), DIM);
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
        } else if let Some((steps, _)) = self.press_steps(&session.press_times, buffer) {
            let sum = |steps: &[SoundStep]| steps.iter().map(|step| step.typical).sum::<f32>();
            // The last two are the ones of the card.
            let (before, card) = steps.split_at(steps.len() - card_steps(buffer).len());
            let (before, card) = (sum(before), sum(card));
            let who = match session.press_times.through_niri.count() {
                0 => "lazer",
                _ => "lazer and niri",
            };
            let total = before + card;
            let text = format!("{total:.2} ms   {who} {before:.2}, buffer {card:.2}");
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
                line.push("   in the background: worst ", DIM);
                let (text, style) = closeness(buffer, levels.lowest);
                line.push(text, style);
            }
            lines.push(line);
        }
        lines
    }

    /// What the numbers are about, if the log tells menus and gameplay apart.
    fn in_gameplay(&self) -> &'static str {
        match self.session.outside.frames {
            0 => "",
            _ => " during gameplay",
        }
    }

    fn headline(&self) -> Line {
        let summary = &self.session.summary;
        let share = summary.lost as f32 / summary.refreshes.max(1) as f32;
        let late = |second: &&Second| second.stutters > 0 && !second.only_after_break;
        let late = self.session.seconds.iter().filter(late).count();
        let seconds = self.session.seconds.len();
        let freeze = &summary.causes[Cause::Freeze as usize];

        let (word, style, text) = if summary.lost == 0 {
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
                _ => format!("{} came late.", plural(summary.count, "frame")),
            };
            ("MOSTLY SMOOTH", Color::Warn, text)
        } else {
            let main = summary.sorted().first().map(|(cause, _)| *cause);
            let main = match main {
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
                let text = format!("{share:.0} of 100 refreshes are lost. Main cause: {main}.");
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
        Line::styled(word, style).with(format!("{}   {text}", self.in_gameplay()), PLAIN)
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
            return [Some(Line::plain(text)), self.outside()]
                .into_iter()
                .flatten()
                .collect();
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
                "The patched lazer can tell it: pick it in osu-perf, and start it with the live view.".to_owned(),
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
                names[2] = format!("{} frames per column", self.zoom.refreshes());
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
        if current > 0 {
            line.push("     ", PLAIN);
            line.push(" Esc ", BLOCK);
            line.push(" back", PLAIN);
        }
        vec![line, Line::new()]
    }

    fn chart(&self, candles: &Candles) -> Vec<Line> {
        let session = self.session;
        // The user can change the mode in between, and each column has the line of its own.
        let refreshes_us = candles.list.iter().map(|candle| candle.refresh_us);
        let slowest = refreshes_us.clone().max();
        let refresh = slowest.map_or(session.output.refresh(), |us| us as f32 / 1000.);
        let from = if session.full() {
            "  Latency, from an input to the screen"
        } else {
            "  Latency, from when a frame is ready to the screen"
        };
        let seconds = plural(candles.seconds as u32, "second");
        let frames = candles.list.iter().map(|candle| candle.frames).max();
        let frames = thousands(frames.unwrap_or(0).into());
        let text = format!("   one column is {seconds}, up to {frames} frames combined");
        let mut lines = vec![Line::styled(from, BOLD).with(text, DIM)];
        // On the right of the chart, above and below the line of one refresh.
        let mut symbols = [
            "▲ off the chart",
            "│ fastest to slowest",
            "┃ half of the frames",
        ]
        .into_iter();
        let is_gray = candles.list.iter().any(|c| c.outside && c.frames > 0);
        let mut cursor = Line::new();
        let selected = self.selection.and_then(|s| candles.column(s.second));
        if let Some(column) = selected {
            let first = candles.list[column].first;
            let from = self.clock(first * 1_000_000);
            let to = self.clock((first + candles.seconds) * 1_000_000);
            cursor.pad_to(LEFT + column);
            let frames = plural(candles.list[column].frames, "frame");
            cursor.push(format!("▼ {from} to {to}, {frames} combined"), BOLD);
        }
        lines.push(cursor);

        let mut refreshes = 1;
        while session.typical_latency().unwrap_or(0.) > 1.2 * refresh * refreshes as f32 {
            refreshes *= 2;
        }
        let top = 2. * refresh * refreshes as f32;
        let columns: Vec<_> = candles.list.iter().map(|c| c.cells(top)).collect();
        let colors: Vec<_> = candles.list.iter().map(|c| c.bar_style()).collect();
        let row_of = |us: u32| {
            let ms = us as f32 / 1000. * refreshes as f32;
            ((ms / top * ROWS as f32).round() as usize).max(1) - 1
        };
        let hz = |us: u32| (1e6 / us.max(1) as f32).round() as u32;
        let modes: BTreeMap<u32, u32> = refreshes_us.map(|us| (hz(us), us)).collect();
        let what = match refreshes {
            1 => "one refresh".to_owned(),
            n => format!("{n} refreshes"),
        };
        for row in (0..ROWS).rev() {
            let here: Vec<_> = modes.iter().filter(|(_, us)| row_of(**us) == row).collect();
            let mut line = match here.first() {
                Some((_, us)) => axis_at(**us as f32 / 1000. * refreshes as f32),
                None => axis(row, top),
            };
            for (i, (cells, style)) in columns.iter().zip(&colors).enumerate() {
                match cells[row] {
                    ' ' if selected == Some(i) => line.push("┊", BOLD),
                    ' ' if row_of(candles.list[i].refresh_us) == row => line.push("┄", DIM),
                    cell => line.push(cell, *style),
                }
            }
            if !here.is_empty() {
                let rates: Vec<_> = here.iter().map(|(hz, _)| format!("{hz} Hz")).collect();
                let text = match modes.len() {
                    1 => format!("  {what}"),
                    _ => format!("  {what} at {}", rates.join(" and ")),
                };
                line.push(text, DIM);
            } else if LEFT + candles.list.len() + LABELS <= self.width
                && let Some(symbol) = match row {
                    1 if is_gray => Some("gray: outside of maps, not counted"),
                    _ if row >= ROWS / 2 => symbols.next(),
                    // Some space around the line of one refresh.
                    _ => None,
                }
            {
                line.push(format!("  {symbol}"), DIM);
            }
            lines.push(line);
        }
        let count = candles.list.len();
        lines.push(Line::styled(
            format!("{:>LEFT$}{}", "┼", "─".repeat(count)),
            DIM,
        ));

        let strip = |name: &str, label: &str, cell: &dyn Fn(&Candle) -> (char, Style)| {
            let mut line = Line::plain(format!("{name:>12} │"));
            for candle in &candles.list {
                let (cell, style) = if candle.frames == 0 {
                    (' ', PLAIN)
                } else {
                    cell(candle)
                };
                // The sound matters as much outside of maps.
                let dim = candle.outside && name != "audio buffer";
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
        lines.push(strip("cause", "first letter of a line below", &|candle| {
            let letter = candle.cause().and_then(|cause| cause.name().chars().next());
            let counts = !candle.is_only_menu() && !candle.only_after_break;
            let style = if counts { PLAIN } else { DIM };
            (letter.unwrap_or(' '), style)
        }));
        if self.shows_scanout() {
            let columns = candles.list.iter().map(|candle| {
                let scanout = Scanout::of(candle.frames, candle.composited, candle.torn);
                (scanout, candle.outside)
            });
            lines.push(self.scanout_line(columns));
        }
        if self.session.sound().is_some() {
            lines.push(strip(
                "audio buffer",
                BUFFER_LEGEND,
                &|candle| match candle.buffer_used {
                    None if candle.cut_outs == 0 => (' ', PLAIN),
                    used => {
                        let used = used.unwrap_or(1.);
                        buffer_cell(candle.cut_outs > 0, used, candle.read_ahead)
                    }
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

    /// The row for columns, and whether each is outside of maps.
    fn scanout_line(&self, columns: impl Iterator<Item = (Option<Scanout>, bool)>) -> Line {
        let mut line = Line::plain(format!("{:>12} │", "scanout"));
        for (column, outside) in columns {
            let (mark, style) = column.map_or((' ', PLAIN), Scanout::look);
            // A composited frame is easy to miss, so it stands out there too.
            let dim = outside && column != Some(Scanout::Composited);
            line.push(mark, if dim { DIM } else { style });
        }
        let label = if self.knows_torn() {
            "  ━ direct (good)   ▪ tearing (good)   ■ composited (bad)"
        } else {
            "  ━ direct (good)   ■ composited (bad)"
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
            if new && LEFT + i >= line.width() + gap {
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
                    n => format!("{n} came late"),
                }
            );
            let mut line = Line::styled("  This column", BOLD).with(format!("   {text}"), PLAIN);
            if candle.outside {
                line.push(", outside of maps: not counted", DIM);
            }
            if candle.cut_outs > 0 {
                let cuts = plural(candle.cut_outs, "time");
                let text = format!(", the sound cut out {}{cuts}", at_least(candle.cut_outs));
                line.push(text, color(Color::Worst));
            }
            lines.push(line);
            if candle.stay() == 0 && candle.cut_outs == 0 && !candle.outside {
                let text = match candle.frames {
                    0 => "no frames here",
                    1 => "no issue found in this frame",
                    _ => "no issues found, the steps of the slowest frame are below",
                };
                lines.push(Line::styled(format!("  └─ {text}"), DIM));
            }
            &of_candle
        } else {
            let summary = &self.session.summary;
            let refreshes = thousands(summary.refreshes);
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
            line.push(format!("{:<15}", cause.name()), BOLD);
            line.push(text, PLAIN);
            lines.push(line);
            if let Some(tip) = tip.filter(|_| !tip_shown) {
                tip_shown = true;
                let mut line = Line::plain(if last { "   " } else { "  │" });
                line.pad_to(12);
                line.push(format!("💡 {tip}"), color(Color::Tip));
                lines.push(line);
            }
        }
        lines
    }

    /// A step which takes longer at a regular distance. It hides in all other numbers.
    fn regular_peaks(&self) -> Option<Line> {
        let (step, rhythm) = self.session.regular_peaks()?;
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
        } else {
            "this can be the beat of the song, a timer, the driver or another program"
        };
        let (name, extra) = (STEP_NAMES[step], rhythm.extra);
        let text = format!("💡 often every {often}, \"{name}\" takes {extra:.1} ms longer: {why}");
        let line = Line::styled("  Regular peaks", BOLD).with("   ", PLAIN);
        Some(line.with(text, color(Color::Tip)))
    }

    /// What happened outside of maps, which no other number contains.
    fn outside(&self) -> Option<Line> {
        let outside = &self.session.outside;
        if outside.frames == 0 {
            return None;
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
        Some(Line::styled("  Outside of maps", BOLD).with(format!("   {text}"), PLAIN))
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
        let normal = self.session.typical_steps().unwrap_or_default();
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
                (text, self.interactive.then(|| tip.to_owned()))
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

    /// The steps of all frames, one after the other, and how much longer each one can take.
    fn all_steps(&self) -> Vec<Line> {
        let session = self.session;
        let spread = session.typical_spread();
        let Some(typical) = session.typical_steps() else {
            return Vec::new();
        };
        let full = session.full();
        // A typical time is an average, and few frames can be slower than it.
        let slow = |histogram: &Histogram, typical: f32| {
            let slow = histogram.quantile(0.99).unwrap_or(typical);
            slow.max(typical)
        };
        let first = if full { 0 } else { NIRI };
        let sum = |range: std::ops::Range<usize>| typical[range].iter().sum::<f32>();
        let total = sum(first..STEPS);

        let mut rows = Vec::new();
        if full {
            rows.push(("", "input to monitor", total, &spread.total, None));
            rows.push(("├─ ", "lazer", sum(0..TO_NIRI), &spread.osu, None));
        } else {
            rows.push(("", "ready to monitor", total, &spread.niri, None));
        }
        for i in first..STEPS {
            if session.without_niri.is_some() && i >= TO_NIRI {
                if i == WAITS_FOR_SCREEN {
                    rows.push(("└─ ", AFTER_GPU, typical[i], &spread.steps[i], Some(i)));
                }
                continue;
            }
            if full && i == NIRI {
                rows.push((
                    "└─ ",
                    "niri (desktop)",
                    sum(NIRI..STEPS),
                    &spread.niri,
                    None,
                ));
            }
            let last = i == STEPS - 1 || i == TO_NIRI - 1;
            let prefix = match (full, i < TO_NIRI, last) {
                _ if i == TO_NIRI => "├─ ",
                (false, _, false) => "├─ ",
                (false, _, true) => "└─ ",
                (true, true, false) => "│  ├─ ",
                (true, true, true) => "│  └─ ",
                (true, false, false) => "   ├─ ",
                (true, false, true) => "   └─ ",
            };
            rows.push((prefix, STEP_NAMES[i], typical[i], &spread.steps[i], Some(i)));
        }

        let columns = self.width.saturating_sub(WATERFALL_LEFT + 2);
        let columns = columns.clamp(WATERFALL, SUMMARY);
        let start = |step: Option<usize>| step.map_or(0., |i| sum(first..i));
        let ends = rows
            .iter()
            .filter(|(prefix, .., step)| prefix.is_empty() || step.is_some())
            .map(|(_, _, typical, spread, step)| start(*step) + slow(spread, *typical));
        // So that a few freezes do not make everything else tiny.
        let end = ends.fold(total, f32::max).min(total * 2.5).max(0.01);
        let scale = Scale { end, columns };

        let which = match (session.is_mixed(), session.summary.is_tearing()) {
            (false, _) => "all frames",
            (true, true) => "the frames with tearing",
            (true, false) => "the frames without tearing",
        };
        // The names of the columns are between the legend and the bars, which look alike.
        let mut lines = vec![
            Line::styled(format!("  Steps of {which}, ms"), BOLD)
                .with("   ━ longer in the slowest 1 %", DIM),
            Line::styled(format!("  {:<26}{}", "", number_names("slowest 1 %")), DIM),
        ];
        for (prefix, name, typical, spread, step) in rows {
            let slow = slow(spread, typical);
            let mut line = self.step_line(prefix, name, typical, Some(slow));
            let (cell, style) = match step {
                None if prefix.is_empty() => ("█", PLAIN),
                None => {
                    lines.push(line);
                    continue;
                }
                Some(i) if !IS_WORK[i] => ("░", DIM),
                Some(i) if i < NIRI => ("█", color(Color::Osu)),
                Some(_) => ("█", color(Color::Niri)),
            };
            scale.bar(&mut line, start(step), typical, slow, cell, style);
            lines.push(line);
        }
        if full {
            if let Some(draws) = self.monitor_draws() {
                for (name, ms, style) in [
                    ("+ monitor draws it", draws, PLAIN),
                    ("= time until visible", total + draws, BOLD),
                ] {
                    let ms = format!("≈{ms:.2}");
                    lines.push(Line::styled(format!("  {name:<26}{ms:>6}"), style));
                }
            }
            lines.extend(self.explain_wait(typical[WAITS_FOR_UPDATE]));
            if self.monitor_draws().is_some() {
                let text = "from top to bottom in about one refresh, also with tearing. \
                    This is the average, and comes on top of the wait above.";
                lines.extend(self.explain_step("monitor draws it", text));
            }
        }
        lines
    }

    /// The steps of the selected frame.
    fn steps(&self, selection: &Selection) -> Vec<Line> {
        let session = self.session;
        let full = session.full();
        let frame = selection.frame;
        let Some(typical) = session.typical_steps_for(&frame) else {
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
        let notes_below = self.width < WATERFALL_LEFT + WATERFALL + 4 + NOTE;
        let notes = self.notes(&frame, &typical);
        let notes_fit = !notes_below
            && notes
                .iter()
                .flatten()
                .all(|note| WATERFALL_LEFT + WATERFALL + 4 + note.chars().count() <= self.width);

        let mut lines = vec![
            Line::styled("  Steps of a frame, ms", BOLD).with(format!("   {which}"), DIM),
            Line::styled(format!("  {:<26}{}", "", number_names("this frame")), DIM),
        ];
        let sum = |steps: &[f32], from: usize| steps[from..].iter().sum::<f32>();
        let first = if full { 0 } else { NIRI };
        let shown_total = known
            .then(|| sum(&steps, 0))
            .or((!full).then(|| sum(&steps, NIRI)));
        let root = if full {
            "input to monitor"
        } else {
            "ready to monitor"
        };
        lines.push(self.step_line("", root, sum(&typical, first), shown_total));

        let mut below = Line::new();
        let total = sum(&steps, if known { 0 } else { NIRI }).max(0.01);
        let mut start = 0.;
        let mut column = 0;
        let without_niri = session.without_niri.is_some();
        for i in first..STEPS {
            if without_niri && (TO_NIRI..WAITS_FOR_SCREEN).contains(&i) {
                continue;
            }
            if full && (i == WAITS_FOR_UPDATE || i == NIRI) {
                let end = if i == NIRI { STEPS } else { TO_NIRI };
                let (prefix, name) = if i == WAITS_FOR_UPDATE {
                    ("├─ ", "lazer")
                } else {
                    ("└─ ", "niri (desktop)")
                };
                let typical: f32 = typical[i..end].iter().sum();
                let this = steps[i..end].iter().sum();
                let this = (known || i == NIRI).then_some(this);
                lines.push(self.step_line(prefix, name, typical, this));
            }
            let last = i == STEPS - 1 || i == TO_NIRI - 1;
            let branch = if last { "└─ " } else { "├─ " };
            let prefix = match (full, i < TO_NIRI) {
                _ if i == TO_NIRI => "├─ ".to_owned(),
                (false, _) => branch.to_owned(),
                (true, true) => format!("│  {branch}"),
                (true, false) => format!("   {branch}"),
            };
            let this = (known || i >= NIRI).then_some(steps[i]);
            let (prefix, name) = if without_niri && i >= NIRI {
                ("└─ ".to_owned(), AFTER_GPU)
            } else {
                (prefix, STEP_NAMES[i])
            };
            let mut line = self.step_line(&prefix, name, typical[i], this);
            if this.is_some() {
                let scale = WATERFALL as f32 / total;
                let from = ((start * scale).round() as usize).max(column);
                start += steps[i];
                // Each step gets at least one cell, also when that moves the ones after it.
                let left = STEPS - 1 - i;
                let from = from.min(WATERFALL - 1 - left);
                column = ((start * scale).round() as usize)
                    .max(from + 1)
                    .min(WATERFALL - left);
                line.pad_to(WATERFALL_LEFT + from);
                let (cell, style) = match (IS_WORK[i], i < NIRI) {
                    (false, _) => ("░", DIM),
                    (true, true) => ("█", color(Color::Osu)),
                    (true, false) => ("█", color(Color::Niri)),
                };
                line.push(cell.repeat(column - from), style);
            }
            if let Some(note) = &notes[i] {
                if notes_fit {
                    line.pad_to(WATERFALL_LEFT + WATERFALL + 2);
                    line.push(format!("← {note}"), DIM);
                } else {
                    let gap = if below.width() == 0 { "  " } else { "; " };
                    below.push(format!("{gap}{}: ", STEP_NAMES[i]), PLAIN);
                    below.push(note, DIM);
                }
            }
            lines.push(line);
        }
        if notes_below || below.width() > 0 {
            lines.push(below);
        }

        lines.push(Line::new());
        let gap = (frame.gap > 0).then_some(frame.gap as f32 / 1000.);
        let mut line = self.step_line("", "since the frame before", frame.refresh(), gap);
        if frame.cause == Some(Cause::Freeze) {
            line.push(format!("   ← {}", freeze_reason(&frame)), DIM);
        }
        lines.push(line);
        lines
    }

    /// Which frame of its candle it is, by its latency. A bare number would look like its place in time.
    fn rank(&self, selection: &Selection) -> Option<String> {
        if self.zoomed {
            return None;
        }
        let candles = self.candles();
        let column = candles.column(selection.second)?;
        let candle = &candles.list[column];
        let shown = selection.frame.shown;
        let frames = candles.ranked_frames(self.session, column, shown);
        let index = frames.iter().position(|frame| frame.shown == shown)?;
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

    fn step_line(&self, prefix: &str, name: &str, typical: f32, this: Option<f32>) -> Line {
        let name = format!("{prefix}{name}");
        let style = if prefix.is_empty() { BOLD } else { PLAIN };
        let mut line = Line::styled(format!("  {name:<26}"), style);
        line.push(format!("{typical:>6.2}"), PLAIN);
        match this {
            Some(this) => {
                let style = self.severity(this - typical).map_or(PLAIN, color);
                line.push(format!("{this:>9.2}{:7}", ""), style);
            }
            None => line.push(format!("{:>9}{:7}", "?", ""), DIM),
        }
        line
    }

    /// Why a step was slow in this frame.
    fn notes(&self, frame: &Frame, typical: &[f32; STEPS]) -> [Option<String>; STEPS] {
        let refresh = frame.refresh();
        let steps = frame.steps();
        let slow = |i: usize| steps[i] - typical[i] > refresh * 0.05;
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
            let explains = clock_explains(typical[step], steps[step], now as u32, usual as u32);
            (now as f32 <= usual as f32 * 0.85 && explains)
                .then(|| (thousands(now), thousands(usual)))
        };

        let mut notes = [const { None }; STEPS];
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
            let held = self.session.held_in(frame, step, typical);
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

    fn zoom(&self, selection: &Selection) -> Vec<Line> {
        let session = self.session;
        let full = session.full();
        let refresh = selection.frame.refresh();
        // As wide as the chart of the session, so that they match, but not tiny after a short one.
        let of_session = Candles::new(session, candle_columns(self.width)).list.len();
        let room = self.width.saturating_sub(LEFT + 14).max(20);
        let columns = of_session.max(ZOOM_COLUMNS).min(room);
        let center = self.zoom.place(columns);
        let selected = selection.frame.shown as i64;
        let refreshes_each = self.zoom.refreshes();
        let single = refreshes_each == 1;
        let unit = i64::from(match single {
            true => selection.frame.refresh_us.max(1),
            false => session.output.refresh_us.max(1) * refreshes_each,
        });
        let column_of = |time: i64| {
            let distance = if single {
                ((time - selected) as f64 / unit as f64).round() as i64
            } else {
                time.div_euclid(unit) - selected.div_euclid(unit)
            };
            distance + center as i64
        };

        let mut cells: Vec<Vec<Frame>> = vec![Vec::new(); columns];
        // The refreshes which had to show the frame before them again.
        let mut late = vec![false; columns];
        let mut filled = 0;
        let from = (selected - (center as i64 + 1) * unit).max(0) as u64;
        let start = session.frames.partition_point(|frame| frame.shown < from);
        for frame in session.frames.range(start..) {
            let column = column_of(frame.shown as i64);
            // Without a gap, there is a break before the frame, and nothing is known about it.
            let known = if frame.gap > 0 { filled } else { column };
            for i in known.max(0)..column.min(columns as i64) {
                late[i as usize] = true;
            }
            filled = column + 1;
            if column >= columns as i64 {
                break;
            }
            if column >= 0 {
                cells[column as usize].push(*frame);
            }
        }
        let frames_in = cells;
        let cells: Vec<Option<Frame>> = frames_in.iter().map(|f| worst(session, f)).collect();

        let what = if full {
            "  Latency of each frame, from an input to the screen"
        } else {
            "  Latency of each frame, from when it is ready to the screen"
        };
        let text = if single {
            format!("   one column is one refresh, {refresh:.2} ms")
        } else {
            let ms = unit as f32 / 1000.;
            format!("   one column is {refreshes_each} refreshes, {ms:.0} ms, with the worst frame")
        };
        let mut lines = vec![Line::styled(what, BOLD).with(text, DIM)];
        let mut cursor = Line::new();
        cursor.pad_to(LEFT + center);
        let at = self.clock_millis(selection.frame.shown);
        cursor.push(format!("▼ {at}"), BOLD);
        lines.push(cursor);

        let mut refreshes = 1;
        while session.typical_latency().unwrap_or(0.) > 1.2 * refresh * refreshes as f32 {
            refreshes *= 2;
        }
        let top = 2. * refresh * refreshes as f32;
        for row in (0..ROWS).rev() {
            let mut line = axis(row, top);
            for (i, frame) in cells.iter().enumerate() {
                let halves = frame.map_or(0, |frame| {
                    let height = frame.latency(full) / top * (ROWS * 2) as f32;
                    (height.round() as usize).max(1)
                });
                let cell = match halves {
                    n if n > ROWS * 2 && row == ROWS - 1 => "▲",
                    n if n >= row * 2 + 2 => "┃",
                    n if n > row * 2 => "╻",
                    _ if i == center => "┊",
                    _ if row == ROWS / 2 - 1 => {
                        line.push("┄", DIM);
                        continue;
                    }
                    _ => " ",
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
            if row == ROWS / 2 - 1 {
                let text = match refreshes {
                    1 => "  one refresh".to_owned(),
                    n => format!("  {n} refreshes"),
                };
                line.push(text, DIM);
            }
            lines.push(line);
        }
        // Marks at round times, which move with the frames.
        let wall = session.wall.unix_us(selection.frame.shown) as i64;
        let steps =
            [10, 20, 50, 100, 200, 500, 1000, 2000, 5000, 10_000, 15_000].map(|ms| ms * 1000);
        // Far enough apart for their times.
        let step = steps.into_iter().find(|step| *step >= 15 * unit);
        let step = step.unwrap_or(5_000_000);
        let first = (wall - center as i64 * unit).div_euclid(step) + 1;
        let marks: Vec<(usize, u64)> = (first..)
            .map(|i| selected + i * step - wall)
            .map(|time| (column_of(time).max(0) as usize, time as u64))
            .take_while(|(column, _)| *column < columns)
            .collect();
        let mut line = Line::styled(format!("{:>LEFT$}", "┼"), DIM);
        for i in 0..columns {
            let mark = marks.iter().any(|(column, _)| *column == i);
            line.push(if mark { "┬" } else { "─" }, DIM);
        }
        lines.push(line);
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
                let scanout = Scanout::of(frames.len() as u32, composited as u32, torn as u32);
                (scanout, false)
            });
            lines.push(self.scanout_line(columns));
        }

        if let Some(sound) = session.sound() {
            let size = sound.buffer.ms(sound.buffer.buffer.into()).max(0.01);
            let mut line = Line::plain(format!("{:>12} │", "audio buffer"));
            for (i, frames) in frames_in.iter().enumerate() {
                // One sample is about a second, so many columns can have the same.
                let from = i as i64 - center as i64;
                let from = if single {
                    selected + from * unit
                } else {
                    (selected.div_euclid(unit) + from) * unit
                };
                let range = from.max(0) as u64..(from + unit).max(0) as u64;
                // Not in breaks. A late frame is no break, and the sound goes on.
                let played = !frames.is_empty() || late[i];
                let levels = sound.levels_in(range).filter(|_| played);
                let Some(levels) = levels else {
                    line.push(" ", PLAIN);
                    continue;
                };
                let too_late = needs(&sound.buffer).is_some_and(|needs| levels.lowest <= needs);
                let used = 1. - levels.lowest / size;
                let (cell, style) = buffer_cell(levels.cut_outs > 0, used, too_late);
                line.push(cell, style);
            }
            let legend = format!("  {BUFFER_LEGEND}");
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
        if selection.is_none() && buffer.too_tight() && !buffer.shared {
            let tip = format!("       → {}", buffer.next_step_text());
            lines.push(Line::styled(tip, color(Color::Tip)));
        }
        lines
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
        if let Some((text, style)) = verdict {
            title.push(format!("   {text}"), style);
        }

        let columns = self.width.saturating_sub(WATERFALL_LEFT + 2);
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
        let wide = mark.zip(ahead_text.as_ref()).is_none_or(|(mark, text)| {
            WATERFALL_LEFT + mark + 1 + text.chars().count() <= self.width
        });
        let legend = Line::plain("▇").with(" sound   ░ free", DIM);
        let mut names = Line::plain("  ");
        if !wide {
            names.append(legend.clone());
            names.push("   ", DIM);
        }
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
        names.pad_to(WATERFALL_LEFT);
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
                line.pad_to(WATERFALL_LEFT - 3);
                line.push("-", DIM);
                lines.push(line);
                continue;
            };
            let ran_out = left <= 0.;
            let too_much = needs.is_some_and(|needs| left <= needs);
            let used = (size - left).max(0.);
            let (text, style) = closeness(buffer, left);
            line.pad_to(WATERFALL_LEFT - 2 - text.len());
            line.push(text, style);
            line.pad_to(WATERFALL_LEFT);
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
            let at = WATERFALL_LEFT + mark;
            let text = "▲ deadline";
            let length = text.chars().count();
            let why = ": past it, the sound can crackle";
            if at + length <= self.width {
                if let Some(period) = period.filter(|period| period.chars().count() < mark) {
                    deadline.pad_to(WATERFALL_LEFT);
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
            if wide {
                ahead.pad_to(WATERFALL_LEFT);
                ahead.append(legend);
                ahead.pad_to(at);
            }
        } else {
            let text = if buffer.tells_when_dry {
                "     no deadline: USB tells each time it is empty"
            } else {
                "     how much the card needs is not known"
            };
            deadline.push(text, DIM);
            if let Some(period) = period {
                deadline.pad_to(WATERFALL_LEFT);
                deadline.push(period, DIM);
            }
            ahead.pad_to(WATERFALL_LEFT);
            ahead.append(legend);
        }
        lines.push(deadline);
        if let Some(text) = ahead_text {
            let end = WATERFALL_LEFT + mark.unwrap_or_default() + 1;
            // In a narrow terminal, it ends below the deadline.
            ahead.pad_to(end.saturating_sub(text.chars().count() + 1).min(end - 1));
            ahead.push("▇", color(Color::Card));
            ahead.push(text, DIM);
        }
        lines.push(ahead);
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
        let title = format!("  Sound of {count} key presses, ms");
        let mut lines = Vec::new();
        match self.press_steps(&session.press_times, &sound.buffer) {
            Some((steps, slowest)) => {
                lines.extend(self.sound_waterfall(title, steps, Some(slowest), &sound.buffer));
            }
            None => {
                lines = self.presses();
                if !lines.is_empty() {
                    lines.push(Line::new());
                }
                let steps = card_steps(&sound.buffer).into();
                let title = "  Sound, ms".to_owned();
                lines.extend(self.sound_waterfall(title, steps, None, &sound.buffer));
            }
        }
        lines.extend(self.sound_notes());
        lines
    }

    /// The same for the key presses of the selected column, or of the selected frame. It is always as
    /// high as with a press, so that what is below does not move.
    fn sound_of(&self, selection: &Selection) -> Vec<Line> {
        let mut lines = self.sound_of_selection(selection);
        if !lines.is_empty() {
            let height = self.sound_steps().len() + usize::from(self.zoomed);
            lines.resize(height.max(lines.len()), Line::new());
        }
        lines
    }

    /// The time of the selected column in the chart of the frames, if a column has several.
    fn bin_range(&self, selection: &Selection) -> std::ops::Range<u64> {
        let refresh = u64::from(self.session.output.refresh_us.max(1));
        let unit = refresh * u64::from(self.zoom.refreshes());
        let bin = self.zoom.bin(self.session, selection.frame.shown);
        bin * unit..(bin + 1) * unit
    }

    fn sound_of_selection(&self, selection: &Selection) -> Vec<Line> {
        let session = self.session;
        let times = &session.press_times;
        let sound = session.sound().filter(|sound| !sound.buffer.shared);
        let Some(sound) = sound.filter(|_| times.to_sound.count() > 0) else {
            return Vec::new();
        };
        let buffer = &sound.buffer;
        if self.zoomed && self.zoom.doubled == 0 {
            let hits = session.hits_of(&selection.frame);
            let to_sound =
                |(press, (judge, start)): &(KeyPress, (u32, u32))| press.to_update + judge + start;
            let Some((press, (judge, start))) = hits.iter().copied().max_by_key(to_sound) else {
                let text = "   no hit right before this frame, press s for the next one";
                return vec![Line::styled("  Sound of a key press", BOLD).with(text, DIM)];
            };
            let mut which = format!("at {}", self.clock_millis(press.arrived));
            if hits.len() > 1 {
                which = format!("the slowest of {}, {which}", hits.len());
            }
            let Some((mut steps, _)) = self.press_steps(times, buffer) else {
                return Vec::new();
            };
            let ms = |us: u32| us as f32 / 1000.;
            let delay = steps.iter().find(|step| step.name == "Key delay");
            let delay = delay.map_or(0., |step| step.typical);
            // Without the time of niri, its step says nothing here.
            steps.retain(|step| step.name != "through niri" || press.through_niri.is_some());
            for step in &mut steps {
                step.other = match step.name {
                    "through niri" => ms(press.through_niri.unwrap_or(0)),
                    "Key delay" => delay.min(ms(press.to_update)),
                    "waits for update" => (ms(press.to_update) - delay).max(0.),
                    "press to update" => ms(press.to_update),
                    "lazer judges it" => ms(judge),
                    "audio thread starts" => ms(start),
                    _ => step.typical,
                };
                step.exact = true;
            }
            let title = "  Sound of a key press, ms".to_owned();
            let mut lines = self.sound_waterfall(title, steps, None, buffer);
            let half = buffer.ms(buffer.period.into()) / 2.;
            let text = format!(
                "     {which}. The two waits for the sound card are calculated, and can differ by {half:.2} ms"
            );
            lines.push(Line::styled(text, DIM));
            return lines;
        }

        let presses: Vec<KeyPress> = if self.zoomed {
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
        let times = PressTimes::of(&presses);
        let count = times.to_sound.count();
        match self.press_steps(&times, buffer) {
            Some((steps, slowest)) => {
                let presses = if count == 1 { "press" } else { "presses" };
                let title = format!("  Sound of {count} key {presses} in this column, ms");
                self.sound_waterfall(title, steps, Some(slowest), buffer)
            }
            None => {
                let text = "   no hits in this column";
                vec![Line::styled("  Sound", BOLD).with(text, DIM)]
            }
        }
    }

    /// The steps from the key press to the sound card, and the slowest 1 % of all together.
    fn press_steps(
        &self,
        times: &PressTimes,
        buffer: &SoundBuffer,
    ) -> Option<(Vec<SoundStep>, f32)> {
        let slow = |histogram: &Histogram| histogram.quantile(0.99).unwrap_or(0.);
        let press = times.to_update.quantile(0.5)?;
        let judge = times.judges.quantile(0.5)?;
        let start = times.starts_sound.quantile(0.5)?;
        let both = times.to_sound.quantile(0.5)?;
        let mut steps = Vec::new();
        // Only the patched niri tells when a key was pressed.
        let (niri, slow_niri) = match times.through_niri.quantile(0.5) {
            Some(niri) => (niri, slow(&times.through_niri).max(niri)),
            None => (0., 0.),
        };
        if slow_niri > 0. {
            let style = color(Color::Niri);
            steps.push(SoundStep::new("through niri", niri, slow_niri, "█", style));
        }
        let slow_press = slow(&times.to_update).max(press);
        let clocks = self.session.latest_clocks();
        let delay = clocks.and_then(|clocks| clocks.click_delay_ms);
        match delay.filter(|delay| *delay > 0. && *delay <= press) {
            Some(delay) => {
                steps.push(SoundStep::new("Key delay", delay, delay, "░", DIM));
                let (rest, slow) = (press - delay, slow_press - delay);
                steps.push(SoundStep::new("waits for update", rest, slow, "░", DIM));
            }
            None => steps.push(SoundStep::new(
                "press to update",
                press,
                slow_press,
                "░",
                DIM,
            )),
        }
        let osu = color(Color::Osu);
        let slow_judge = slow(&times.judges).max(judge);
        steps.push(SoundStep::new(
            "lazer judges it",
            judge,
            slow_judge,
            "█",
            osu,
        ));
        let slow_start = slow(&times.starts_sound).max(start);
        steps.push(SoundStep::new(
            "audio thread starts",
            start,
            slow_start,
            "█",
            osu,
        ));
        steps.extend(card_steps(buffer));
        // They are rarely slow at the same time.
        let period = buffer.ms(buffer.period.into());
        let slow_osu = slow(&times.to_sound) + period / 2.;
        let slow_osu = slow_osu.max(both + period).max(both + slow_niri) + niri;
        Some((steps, slow_osu + buffer.ms(buffer.room())))
    }

    /// The end of the scale of the steps, in milliseconds. It is the same for all columns and frames, so
    /// that they can be compared, except for a press which would not fit.
    fn sound_scale(&self, buffer: &SoundBuffer) -> f32 {
        let session = self.press_steps(&self.session.press_times, buffer);
        let end = match session {
            Some((steps, slowest)) => {
                let typical: f32 = steps.iter().map(|step| step.typical).sum();
                slowest.clamp(typical, typical * 2.5)
            }
            None => card_steps(buffer).iter().map(|step| step.other).sum(),
        };
        (end * 2.).ceil().max(1.) / 2.
    }

    /// With the slowest 1 % of all steps together, if they are not of one press.
    fn sound_waterfall(
        &self,
        title: String,
        steps: Vec<SoundStep>,
        slowest: Option<f32>,
        buffer: &SoundBuffer,
    ) -> Vec<Line> {
        let one_press = steps.iter().any(|step| step.exact);
        let root = if steps.len() > card_steps(buffer).len() {
            "press to sound card"
        } else {
            "played to sound card"
        };
        let mut legend = String::new();
        if !one_press {
            legend += "   ━ longer in the slowest 1 %   ▶ off the scale";
        }
        legend += "   ≈ calculated";
        let other = if one_press {
            "this press"
        } else {
            "slowest 1 %"
        };
        let columns = self.width.saturating_sub(WATERFALL_LEFT + 2);
        let mut end = self.sound_scale(buffer);
        if one_press {
            // One slow step would push all steps after it off the scale.
            let total: f32 = steps.iter().map(|step| step.other).sum();
            end = end.max((total * 2.).ceil() / 2.);
        }
        let scale = Scale {
            end,
            columns: columns.clamp(WATERFALL, SUMMARY),
        };
        let mut names = format!("  {:<26}{}   ", "", number_names(other));
        let end = format!("{:.1} ms", scale.end);
        names += &format!("0{end:>0$}", scale.columns - 1);
        let mut lines = vec![
            Line::styled(title, BOLD).with(legend, DIM),
            Line::styled(names, DIM),
        ];

        let typical: f32 = steps.iter().map(|step| step.typical).sum();
        let others: f32 = steps.iter().map(|step| step.other).sum();
        let other = if one_press {
            others
        } else {
            slowest.unwrap_or(others).max(typical)
        };
        // The bars are the press, or what is typical and the slowest after it.
        let total = if one_press { other } else { typical };
        let mut line = self.step_line("", root, typical, Some(other));
        scale.bar(&mut line, 0., total, other, "█", PLAIN);
        lines.push(line);
        let mut start = 0.;
        let last = steps.len() - 1;
        for (i, step) in steps.into_iter().enumerate() {
            let prefix = if i == last { "└─ " } else { "├─ " };
            let mut line = if step.calculated {
                let name = format!("{prefix}{}", step.name);
                let [typical, other] = [step.typical, step.other].map(|ms| format!("≈{ms:.2}"));
                Line::plain(format!("  {name:<26}{typical:>6}{other:>9}{:7}", ""))
            } else {
                self.step_line(prefix, step.name, step.typical, Some(step.other))
            };
            let length = if one_press { step.other } else { step.typical };
            scale.bar(&mut line, start, length, step.other, step.cell, step.style);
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
        let card = ["the sound chip", "the headphones"].map(|part| Some(part.to_owned()));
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
        let (Some(typical), Some(slowest)) = (presses.quantile(0.5), self.session.slowest_press)
        else {
            return Vec::new();
        };
        let count = thousands(presses.count().into());
        let head = format!("  {:<26}", format!("Key presses, {count}, in ms"));
        let mut lines = vec![
            Line::styled(head, BOLD).with(number_names("slowest"), DIM),
            self.step_line("", "press to update", typical, Some(slowest)),
        ];
        let clocks = self.session.latest_clocks();
        let delay = clocks.and_then(|clocks| clocks.click_delay_ms);
        // Mouse buttons have no delay, so presses can also be faster than it.
        if let Some(delay) = delay.filter(|delay| *delay > 0. && *delay <= typical) {
            lines.push(self.step_line("├─ ", "Key delay", delay, Some(delay)));
            let rest = self.step_line(
                "└─ ",
                "waits for update",
                typical - delay,
                Some((slowest - delay).max(0.)),
            );
            lines.push(rest);
        }
        lines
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
            if !session.full() && session.has_frames() {
                let text = if session.is_stable() {
                    "unknown: only the patched lazer tells them"
                } else {
                    "unknown: only the patched lazer tells them, with Frame log on"
                };
                items.push(("steps", text.to_owned(), true));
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
        let summary = match session.summary.frames {
            0 => &session.outside,
            _ => &session.summary,
        };
        let scanout = match summary.composited {
            0 => "all frames direct scanout".to_owned(),
            drawn => {
                let why = if session.is_on_other_gpu(summary) {
                    "\nprobably because lazer runs on another GPU than the monitor"
                } else {
                    ""
                };
                format!("{} composited{why}", plural(drawn, "frame"))
            }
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
                session.drawn_too_early().is_some() || session.is_on_other_gpu(summary),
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
            text += &match sound.ran_out {
                0 => format!(
                    "drained by up to {:.2} ms",
                    buffer.ms(buffer.buffer.into()) - sound.left
                ),
                n => format!(
                    "{}, cut out {}{}",
                    sound.crackles_text(),
                    at_least(n),
                    plural(n, "time")
                ),
            };
            if buffer.too_tight() {
                let ahead = buffer.ms(buffer.reads_ahead.into());
                text +=
                    &format!("\nit can crackle all the time: the card reads {ahead:.2} ms ahead");
            }
            let bad = sound.ran_out > 0 || buffer.too_tight();
            let causes = session.delays_sound();
            if bad && !buffer.too_tight() && !causes.is_empty() {
                let names: Vec<_> = causes.iter().map(|(name, _)| &name[..]).collect();
                text += &format!(
                    "\nfix these warnings of the doctor first: {}",
                    names.join(", ")
                );
            } else if bad && !buffer.shared {
                text += &format!("\n{}", buffer.next_step_text());
            }
            items.push(("sound", text, bad));
        }
        if session.on_battery {
            let text = "on battery, so the CPU and the GPU can be slower";
            items.push(("power", text.to_owned(), true));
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
        let checks = session.results();
        if !checks.is_empty() && self.doctor.is_none() {
            let warned = |check: &&Check| check.status == "warn" && !check.hint.is_empty();
            match checks.iter().filter(warned).count() as u32 {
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
            for (row, text) in text.lines().enumerate() {
                let start = if row == 0 {
                    format!("  {branch} {name:<9}")
                } else {
                    format!("  {below}{:14}", "")
                };
                let mut line = Line::plain(start);
                match (tip, row) {
                    (true, 0) => line.push(format!("💡 {text}"), color(Color::Tip)),
                    (true, _) => line.push(text, color(Color::Tip)),
                    (false, _) => line.push(text, PLAIN),
                }
                lines.push(line);
            }
        }
        lines
    }

    fn keys(&self) -> Line {
        let text = if !self.session.has_frames() {
            "  d doctor   Ctrl+Q quit"
        } else if self.zoomed {
            "  ←→ frame   +- zoom   n next stutter   s next hit sound   Esc back to the column   d doctor   ? all keys   Ctrl+Q quit"
        } else if self.selection.is_some() {
            "  ←→ column   ↑↓ frame in it   +- zoom   n next stutter   Enter frames   Esc back to the whole session   d doctor   ? keys   Ctrl+Q quit"
        } else {
            let details = if self.details { "less" } else { "details" };
            let text = format!(
                "  ←→ pick a column   +- zoom   n next stutter   Enter frames   Tab {details}   d doctor and settings   ? keys   Ctrl+Q quit"
            );
            return Line::styled(text, DIM);
        };
        Line::styled(text, DIM)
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
    /// The cells from the bottom to the top.
    fn cells(&self, top: f32) -> [char; ROWS] {
        const HALVES: usize = ROWS * 2;
        let mut cells = [' '; ROWS];
        let quantiles = [0., 0.25, 0.75, 1.].map(|share| self.latency.quantile(share));
        let [Some(min), Some(low), Some(high), Some(max)] = quantiles else {
            return cells;
        };
        let half = |ms: f32| (ms / top * HALVES as f32).round() as usize;
        let (min, low, high, max) = (half(min), half(low), half(high), half(max));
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
        if max > HALVES {
            cells[ROWS - 1] = '▲';
        }
        cells
    }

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

/// Above the two numbers of a step. The names start where the numbers start, as they are longer.
fn number_names(other: &str) -> String {
    format!("  {:<9}{other:<11}", "typical")
}

fn axis(row: usize, top: f32) -> Line {
    let label = match row {
        _ if row == ROWS - 1 => format!("{top:.1} ms"),
        _ if row == ROWS / 2 - 1 => format!("{:.1} ms", top / 2.),
        0 => "0".to_owned(),
        _ => return Line::styled(format!("{:>LEFT$}", "│"), DIM),
    };
    Line::styled(format!("{label:>12} ┤"), DIM)
}

fn axis_at(ms: f32) -> Line {
    Line::styled(format!("{:>12} ┤", format!("{ms:.1} ms")), DIM)
}

fn bar(level: usize) -> char {
    ['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'][level.min(7)]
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

/// The name of the desktop in a sentence.
fn desktop(game: &Game) -> String {
    let name = match game.desktop.as_str() {
        "" => "this desktop",
        name => name,
    };
    let x11 = if game.x11 { " on X11" } else { "" };
    format!("{name}{x11}")
}

fn help() -> Vec<Line> {
    let keys = [
        (
            "← →",
            "pick the column before or after; in single frames, the frame before or after",
        ),
        (
            "↑ ↓",
            "a faster or slower frame, then on to the previous or next column",
        ),
        (
            "+ -",
            "less or more time in a column, from single frames to the whole session",
        ),
        ("n N", "the next or previous stutter"),
        (
            "s S",
            "the next or previous frame after a key press with a hit sound",
        ),
        ("Enter", "single frames: one column is one refresh"),
        (
            "Esc",
            "go back: from single frames to the column, then to the whole session",
        ),
        (
            "Tab",
            "the steps and the audio buffer of the whole session, or only the summary",
        ),
        (
            "d",
            "check the settings of the system and of lazer, as osu-perf doctor does",
        ),
        ("?", "this page: the keys, and how to read the chart"),
        ("Ctrl+Q", "quit"),
    ];
    let mut lines = vec![Line::styled("  Keys", BOLD)];
    for (key, text) in keys {
        lines.push(Line::plain(format!("  {key:<8}{text}")));
    }
    lines.push(Line::new());
    lines.push(Line::styled("  The chart", BOLD));
    for (sign, text) in [
        (
            "┃",
            "the middle half of the frames: how the game feels most of the time",
        ),
        ("│", "from the fastest to the slowest frame"),
        (
            "",
            "Good: short thick bars at the same height, with hardly any thin lines.",
        ),
        (
            "",
            "Long thin lines in most columns: something disturbs the game again and again.",
        ),
        (
            "",
            "Tall thick bars: the latency changes all the time, which feels uneven.",
        ),
        (
            "",
            "Bars which move up and stay there: clocks, heat or the compositor changed.",
        ),
        (
            "",
            "Most of these have a fix: press d. Only a number in the row stutter is a late frame.",
        ),
    ] {
        lines.push(Line::plain(format!("  {sign:<8}{text}")));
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
            zoom: Zoom::default(),
            help: false,
            details: true,
            doctor: None,
            interactive: false,
            last_latency: None,
            width: 150,
            height: 50,
        };
        let draw = |judges: f32| {
            let step = |name, typical, other| SoundStep {
                exact: true,
                ..SoundStep::new(name, typical, other, "█", PLAIN)
            };
            let steps = vec![
                step("lazer judges it", 0.22, judges),
                step("audio thread starts", 0.03, 0.03),
            ];
            let lines = view.sound_waterfall(String::new(), steps, None, &buffer);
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
    fn the_labels_fit_next_to_a_full_chart() {
        for width in [120, 130, 150, 200] {
            let used = LEFT + candle_columns(width);
            let legend = "  ━ direct (good)   ▪ tearing (good)   ■ composited (bad)";
            for label in [legend.to_owned(), format!("  {BUFFER_LEGEND}")] {
                assert!(used + label.chars().count() <= width, "{width}: {label}");
            }
        }
    }

    #[test]
    fn one_composited_frame_marks_a_column() {
        assert!(Scanout::of(100, 1, 99) == Some(Scanout::Composited));
        assert!(Scanout::of(100, 0, 51) == Some(Scanout::Torn));
        assert!(Scanout::of(100, 0, 50) == Some(Scanout::Direct));
        assert!(Scanout::of(0, 0, 0).is_none());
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
                zoom: Zoom::default(),
                help: false,
                details: true,
                doctor: None,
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
