//! `osu-perf doctor --live`: shows the way of each frame of a game to the screen, and what makes
//! it stutter.

mod background;
mod input;
mod peaks;
mod session;
mod sources;
mod text;
mod view;

use std::fs::{self, File};
use std::io::{self, IsTerminal, Write};
use std::path::PathBuf;
use std::process::{Child, ExitCode};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crossterm::cursor::{Hide, MoveTo, Show};
use crossterm::event::{self, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use crossterm::terminal::{
    BeginSynchronizedUpdate, Clear, ClearType, EndSynchronizedUpdate, EnterAlternateScreen,
    LeaveAlternateScreen,
};
use crossterm::{execute, queue, terminal};
use session::{Frame, Session};
use sources::Watch;
use text::Line;
use view::{Candles, DoctorPage, Selection, View, Zoom};

const USAGE: &str = "\
usage: osu-perf doctor --live [FILE] [--record FILE] [--osu-log FILE] [--app APP_ID] [--print]

Shows how the frames of lazer get to the screen while you play, and what makes it stutter.
Start it, play, then come back to this window: it records while the game has the focus.

  FILE            show a recording instead
  --record FILE   also write what it reads to FILE, to look at it again or to send it
  --osu-log FILE  lazer's frame log (default: $OSU_FRAMEWORK_FRAME_LOG, or the launcher's)
  --app APP_ID    another game instead of lazer
  --print         print the panel once at the end, without keys
  --ready FILE    write to FILE when the panel starts, for scripts

It works on each desktop and with each lazer, but not everywhere with everything:
  the patched niri        the way of each frame. When it runs as another user, sudo asks for a password.
  another desktop         the patched lazer tells about its frames itself, with its frame log and on Wayland.
                          With the official lazer and stable, only the sound, the clocks and the settings.
The output of `niri msg --json render-times` can also come through a pipe.";

pub enum Event {
    Line(String),
    /// The doctor is done.
    Checked,
    /// niri or the recording ended.
    End,
    Key(KeyEvent),
    Resize,
}

#[derive(Default)]
struct Args {
    file: Option<PathBuf>,
    record: Option<PathBuf>,
    osu_log: Option<PathBuf>,
    app: Option<String>,
    print: bool,
    ready: Option<PathBuf>,
}

fn parse_args() -> Result<Option<Args>, String> {
    let mut args = Args::default();
    let mut rest = std::env::args().skip(1);
    while let Some(arg) = rest.next() {
        let mut value = || rest.next().ok_or(format!("{arg} needs a value"));
        match arg.as_str() {
            "-h" | "--help" => return Ok(None),
            "--record" => args.record = Some(value()?.into()),
            "--osu-log" => args.osu_log = Some(value()?.into()),
            "--app" => args.app = Some(value()?),
            "--print" => args.print = true,
            "--ready" => args.ready = Some(value()?.into()),
            option if option.starts_with('-') && option != "-" => {
                return Err(format!("unknown option {option}"));
            }
            _ if args.file.is_none() => args.file = Some(arg.into()),
            _ => return Err(format!("only one FILE, not also {arg}")),
        }
    }
    Ok(Some(args))
}

fn main() -> ExitCode {
    let args = match parse_args() {
        Ok(Some(args)) => args,
        Ok(None) => {
            println!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        Err(error) => {
            eprintln!("osu-perf-live: {error}\n\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    match run(args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("osu-perf-live: {error}");
            ExitCode::FAILURE
        }
    }
}

fn default_osu_log() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("OSU_FRAMEWORK_FRAME_LOG") {
        return Some(path.into());
    }
    Some(user_dir("XDG_CACHE_HOME", ".cache")?.join("osu-perf/frames.jsonl"))
}

fn user_dir(variable: &str, in_home: &str) -> Option<PathBuf> {
    match std::env::var_os(variable).filter(|dir| !dir.is_empty()) {
        Some(dir) => Some(dir.into()),
        None => Some(PathBuf::from(std::env::var_os("HOME")?).join(in_home)),
    }
}

fn run(args: Args) -> Result<(), String> {
    let file = args.file.filter(|file| file.as_os_str() != "-");
    let live = file.is_none();
    let interactive = !args.print && io::stdout().is_terminal();
    let (events, received) = mpsc::channel();

    let niri = Niri::default();
    if let Some(path) = &file {
        let recording = File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
        sources::read_recording(recording, events.clone());
    } else if !io::stdin().is_terminal() {
        sources::read_lines(io::stdin(), events.clone());
    } else {
        sources::follow_frames(niri.0.clone(), events.clone());
    }

    let focused = Arc::new(AtomicBool::new(false));
    let (watch, watched) = mpsc::channel();
    if live {
        if let Some(path) = args.osu_log.or_else(default_osu_log) {
            sources::follow_osu(path, events.clone());
        }
        sources::sample_clocks(focused.clone(), events.clone());
        sources::find_suspects(watched, events.clone());
    } else if let Some(path) = args.osu_log {
        let log = File::open(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        for line in io::read_to_string(log).unwrap_or_default().lines() {
            let _ = events.send(Event::Line(line.to_owned()));
        }
    }
    let record = match &args.record {
        Some(path) => Some(File::create(path).map_err(|e| format!("{}: {e}", path.display()))?),
        None => None,
    };

    // The launcher asks for it, and waits for osu! after the panel.
    let from_launcher = args.ready.is_some();
    let session = Session::new(args.app);
    let mut app = App {
        last_latency: LastLatency::load(),
        session,
        selection: None,
        zoomed: false,
        zoom: Zoom::default(),
        help: false,
        // Without keys to press, all of it.
        details: !interactive,
        doctor: None,
        live,
        checking: false,
        check: false,
        size: (0, 0),
    };
    let mut state = Loop {
        live,
        interactive,
        focused,
        watch,
        newest_wait: 0,
        record,
        checked: false,
        bad_lines: 0,
        last_bad: String::new(),
        ready: args.ready,
        screen: None,
    };
    let result = state.run(&mut app, &events, &received);
    drop(state.screen.take());
    drop(niri);
    result.map_err(|e| e.to_string())?;

    app.session.finish();
    if live {
        save_sound(&app.session);
    }
    app.selection = None;
    app.help = false;
    app.doctor = None;
    if from_launcher && interactive && sources::osu_runs() {
        app.last_latency.update(&app.session, live);
        eprintln!(
            "osu-perf: the live view is closed, but lazer still runs.\n\
             osu-perf: this window waits until you quit lazer, to give the sound card back.\n\
             osu-perf: to open it again: osu-perf doctor --live, in another terminal"
        );
        return Ok(());
    }
    let (width, height) = if interactive {
        terminal::size().unwrap_or((160, 60))
    } else {
        (160, u16::MAX)
    };
    app.size = (width.into(), height.into());
    let has_frames = app.session.has_frames();
    if !has_frames && state.bad_lines > 0 {
        let lines = view::plural(state.bad_lines, "line");
        return Err(format!(
            "could not read {lines}, the last: {}",
            state.last_bad
        ));
    }
    let colors = io::stdout().is_terminal() && std::env::var_os("NO_COLOR").is_none();
    let mut out = String::new();
    for line in app.view(false).draw() {
        out.push_str(&line.render(app.size.0, colors));
        out.push('\n');
    }
    let _ = io::stdout().write_all(out.as_bytes());
    app.last_latency.update(&app.session, live);
    Ok(())
}

/// Tells the launcher how the sound was. A short play says little, unless it crackled.
fn save_sound(session: &Session) {
    #[derive(serde::Serialize)]
    struct Play {
        at: u64,
        card: String,
        #[serde(flatten)]
        sound: session::SoundReport,
    }
    let Some((sound, state)) = session
        .sound_report()
        .filter(|sound| session.is_osu() && (sound.crackles > 0 || sound.seconds >= 30))
        .zip(user_dir("XDG_STATE_HOME", ".local/state"))
    else {
        return;
    };
    let number = session.sound().map_or(0, |sound| sound.buffer.card);
    let card = fs::read_to_string(format!("/proc/asound/card{number}/id")).unwrap_or_default();
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    let play = Play {
        at: now.map_or(0, |now| now.as_secs()),
        card: card.trim().to_owned(),
        sound,
    };
    let directory = state.join("osu-perf-launcher");
    let _ = fs::create_dir_all(&directory);
    let _ = fs::write(
        directory.join("last-sound.json"),
        serde_json::to_string(&play).unwrap_or_default(),
    );
}

/// Stops `niri msg` at the end.
#[derive(Default)]
struct Niri(Arc<Mutex<Option<Child>>>);

impl Drop for Niri {
    fn drop(&mut self) {
        if let Some(child) = &mut *self.0.lock().unwrap() {
            // sudo runs as root. Its niri stops at its next line, as nobody reads it.
            if child.kill().is_ok() {
                let _ = child.wait();
            }
        }
    }
}

/// The alternate screen, which ends also when the panel panics.
struct Screen;

impl Screen {
    fn new(events: mpsc::Sender<Event>) -> io::Result<Self> {
        terminal::enable_raw_mode()?;
        let screen = Self;
        // Before the thread below, which takes all that the terminal sends.
        text::set_light(background::is_light().unwrap_or(false));
        execute!(io::stdout(), EnterAlternateScreen, Hide)?;
        thread::spawn(move || {
            loop {
                let event = match event::read() {
                    Ok(event::Event::Key(key)) if key.kind != KeyEventKind::Release => {
                        Event::Key(key)
                    }
                    Ok(event::Event::Resize(..)) => Event::Resize,
                    Ok(_) => continue,
                    Err(_) => return,
                };
                if events.send(event).is_err() {
                    return;
                }
            }
        });
        Ok(screen)
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        let _ = execute!(io::stdout(), Show, LeaveAlternateScreen);
        let _ = terminal::disable_raw_mode();
    }
}

struct Loop {
    live: bool,
    interactive: bool,
    focused: Arc<AtomicBool>,
    /// To the search for what had the CPU.
    watch: mpsc::Sender<Watch>,
    newest_wait: u64,
    record: Option<File>,
    /// Whether the doctor ran since the game started.
    checked: bool,
    bad_lines: u32,
    /// Such as an error of niri.
    last_bad: String,
    ready: Option<PathBuf>,
    screen: Option<Screen>,
}

impl Loop {
    fn run(
        &mut self,
        app: &mut App,
        events: &mpsc::Sender<Event>,
        received: &mpsc::Receiver<Event>,
    ) -> io::Result<()> {
        const REDRAW: Duration = Duration::from_secs(1);
        const ZOOM_STEP: Duration = Duration::from_millis(60);
        let mut drawn: Option<Instant> = None;
        let mut dirty = false;
        let mut queued = None;
        loop {
            // Without news, there is nothing to draw, so nothing wakes up.
            let wait = match drawn {
                Some(drawn) if dirty => REDRAW.saturating_sub(drawn.elapsed()),
                _ if dirty => Duration::ZERO,
                _ => Duration::from_secs(3600),
            };
            let mut now = false;
            let event = match queued.take() {
                Some(event) => Ok(event),
                None => received.recv_timeout(wait),
            };
            match event {
                Ok(Event::Line(line)) => {
                    let good = self.add_line(app, &line, events);
                    dirty |= good;
                    // sudo asks for the password in this terminal until niri's first line.
                    if good && self.interactive && self.screen.is_none() {
                        self.screen = Some(Screen::new(events.clone())?);
                        if let Some(ready) = self.ready.take() {
                            fs::write(ready, "ready\n")?;
                        }
                    }
                    // Take all there is before drawing.
                    if drawn.is_some_and(|drawn| drawn.elapsed() < REDRAW) || !self.interactive {
                        continue;
                    }
                }
                Ok(Event::End) => {
                    app.session.finish();
                    if !self.interactive || self.screen.is_none() {
                        return Ok(());
                    }
                    now = true;
                }
                Ok(Event::Key(key)) => {
                    // A plain key would be too easy to press by accident while osu! runs.
                    let quit = matches!(key.code, KeyCode::Char('q' | 'c'))
                        && key.modifiers.contains(KeyModifiers::CONTROL);
                    if quit {
                        return Ok(());
                    }
                    let zooms = [
                        KeyCode::Char('+'),
                        KeyCode::Char('='),
                        KeyCode::Char('-'),
                        KeyCode::Enter,
                        KeyCode::Esc,
                    ];
                    let is_chart = app.doctor.is_none() && !app.help;
                    let before = (zooms.contains(&key.code) && is_chart && drawn.is_some())
                        .then(|| (app.level(), app.zoomed, app.zoom));
                    app.press(key.code);
                    if std::mem::take(&mut app.check) {
                        app.run_doctor(events);
                    }
                    // While a key is held, only the last of the waiting presses needs to be drawn.
                    queued = received.try_recv().ok();
                    let level = app.level();
                    if let Some((old, zoomed, zoom)) = before.filter(|before| before.0 != level) {
                        let lines = app.draw_before(zoomed, zoom);
                        // Enter and Esc can skip many levels. With more, one sees only blocks.
                        let whole = (old as f32 / level as f32).clamp(1. / 8., 8.);
                        let from = view::cursor_of(&lines);
                        let to = view::cursor_of(&app.view(true).draw());
                        let shift = from
                            .zip(to)
                            .map_or(0., |(from, to)| to as f32 - from as f32);
                        // In three equal steps, and the last one is the new chart.
                        for step in [1., 2.] {
                            if queued.is_some() {
                                break;
                            }
                            let factor = whole.powf(step / 3.);
                            app.print(&view::stretched(&lines, factor, shift * step / 3.))?;
                            // The next key does not wait for the end.
                            queued = received.recv_timeout(ZOOM_STEP).ok();
                        }
                    }
                    dirty = true;
                    now = !matches!(queued, Some(Event::Key(_)));
                }
                Ok(Event::Resize) => now = true,
                Ok(Event::Checked) => {
                    app.checking = false;
                    now = app.doctor.is_some();
                }
                Err(RecvTimeoutError::Timeout) => now = dirty,
                Err(RecvTimeoutError::Disconnected) => return Ok(()),
            }
            if self.interactive && self.screen.is_some() && (now || drawn.is_none()) {
                app.draw()?;
                drawn = Some(Instant::now());
                dirty = false;
            }
        }
    }

    /// Returns whether the line came from a source.
    fn add_line(&mut self, app: &mut App, line: &str, events: &mpsc::Sender<Event>) -> bool {
        if let Some(record) = &mut self.record {
            let _ = writeln!(record, "{line}");
        }
        match input::parse(line) {
            Ok(Some(input)) => app.session.add(input),
            Ok(None) if line.trim().is_empty() => return false,
            Ok(None) | Err(_) => {
                self.bad_lines += 1;
                self.last_bad = line.chars().filter(|c| !c.is_control()).take(200).collect();
                return false;
            }
        }
        let focused = app.session.focused;
        let was_focused = self.focused.swap(focused, Ordering::Relaxed);
        if focused != was_focused {
            let _ = self.watch.send(Watch::Focused(focused));
        }
        if app.session.newest_wait > self.newest_wait {
            let _ = self.watch.send(Watch::Waited(app.session.newest_wait));
        }
        self.newest_wait = app.session.newest_wait;
        let ended = app.session.ended.take();
        if ended.is_some() || (focused && !was_focused) {
            app.selection = None;
            app.zoomed = false;
            app.zoom = Zoom::default();
            app.doctor = None;
        }
        if let Some(ended) = ended {
            app.last_latency.update(&ended, self.live);
            if self.live {
                save_sound(&ended);
            }
            self.checked = false;
        }
        // Also now, as the terminal can close at any time.
        if self.live && was_focused && !focused {
            save_sound(&app.session);
        }
        if self.live && !focused && !self.checked && app.session.has_played() {
            self.checked = true;
            app.run_doctor(events);
        }
        true
    }
}

struct App {
    session: Session,
    selection: Option<Selection>,
    zoomed: bool,
    zoom: Zoom,
    help: bool,
    details: bool,
    /// The first line of the doctor's page, if it is open.
    doctor: Option<usize>,
    /// Whether the checks tell about now, unlike in a recording.
    live: bool,
    /// Whether the doctor runs.
    checking: bool,
    /// Whether it has to run again.
    check: bool,
    last_latency: LastLatency,
    size: (usize, usize),
}

impl App {
    fn view(&self, interactive: bool) -> View<'_> {
        View {
            session: &self.session,
            selection: self.selection,
            zoomed: self.zoomed,
            zoom: self.zoom,
            help: self.help,
            details: self.details,
            doctor: self.doctor.map(|first| DoctorPage {
                first,
                live: self.live,
                checking: self.checking,
            }),
            interactive,
            last_latency: self.last_latency.of(&self.session),
            width: self.size.0,
            height: self.size.1,
        }
    }

    /// The time of a column, in microseconds.
    fn level(&self) -> u64 {
        if self.zoomed {
            u64::from(self.session.output.refresh_us.max(1)) << self.zoom.doubled
        } else {
            self.shown_candles().seconds * 1_000_000
        }
    }

    /// The panel as it was before the zoom, but with the selection of now.
    fn draw_before(&mut self, zoomed: bool, zoom: Zoom) -> Vec<Line> {
        let now = (self.zoomed, self.zoom);
        (self.zoomed, self.zoom) = (zoomed, zoom);
        let lines = self.view(true).draw();
        (self.zoomed, self.zoom) = now;
        lines
    }

    fn draw(&mut self) -> io::Result<()> {
        let (width, height) = terminal::size()?;
        self.size = (width.into(), height.into());
        self.print(&self.view(true).draw())
    }

    fn print(&self, lines: &[Line]) -> io::Result<()> {
        let colors = std::env::var_os("NO_COLOR").is_none();
        let mut out = io::stdout().lock();
        queue!(out, BeginSynchronizedUpdate, MoveTo(0, 0))?;
        for (row, line) in lines.iter().take(self.size.1).enumerate() {
            // Not after the line: the cursor can still be on its last cell.
            queue!(out, MoveTo(0, row as u16), Clear(ClearType::UntilNewLine))?;
            write!(out, "{}", line.render(self.size.0, colors))?;
        }
        if lines.len() < self.size.1 {
            queue!(
                out,
                MoveTo(0, lines.len() as u16),
                Clear(ClearType::FromCursorDown)
            )?;
        }
        queue!(out, EndSynchronizedUpdate)?;
        out.flush()
    }

    fn run_doctor(&mut self, events: &mpsc::Sender<Event>) {
        if !std::mem::replace(&mut self.checking, true) {
            sources::run_doctor(events.clone());
        }
    }

    /// Scrolls or closes the doctor's page.
    fn press_in_doctor(&mut self, first: usize, key: KeyCode) {
        let page = self.size.1.saturating_sub(view::DOCTOR_FRAME).max(1);
        let last = self.view(true).doctor_lines().len().saturating_sub(page);
        let first = match key {
            KeyCode::Esc | KeyCode::Char('d') => {
                self.doctor = None;
                return;
            }
            KeyCode::Char('r') => {
                self.check = self.live;
                first
            }
            KeyCode::Up | KeyCode::Char('k') => first.min(last).saturating_sub(1),
            KeyCode::Down | KeyCode::Char('j') => first + 1,
            KeyCode::PageUp => first.min(last).saturating_sub(page),
            KeyCode::PageDown | KeyCode::Char(' ') => first + page,
            KeyCode::Home => 0,
            KeyCode::End => last,
            _ => first,
        };
        self.doctor = Some(first.min(last));
    }

    fn press(&mut self, key: KeyCode) {
        if self.help {
            self.help = false;
            return;
        }
        if let Some(first) = self.doctor {
            return self.press_in_doctor(first, key);
        }
        match key {
            KeyCode::Char('d') => {
                self.doctor = Some(0);
                self.check = self.live;
            }
            KeyCode::Char('?') => self.help = true,
            KeyCode::Tab if self.selection.is_none() => self.details = !self.details,
            KeyCode::Left | KeyCode::Char('h') => self.step(-1),
            KeyCode::Right | KeyCode::Char('l') => self.step(1),
            KeyCode::Up | KeyCode::Char('k') if !self.zoomed => self.rank(1),
            KeyCode::Down | KeyCode::Char('j') if !self.zoomed => self.rank(-1),
            KeyCode::Char('n') => self.next_stutter(true),
            KeyCode::Char('N') => self.next_stutter(false),
            KeyCode::Char('s') => self.next_sound(true),
            KeyCode::Char('S') => self.next_sound(false),
            KeyCode::Enter => {
                if self.selection.is_none() {
                    self.step(-1);
                }
                let shown = self.selection.map(|selection| selection.frame);
                if let Some(frame) = shown.filter(|f| self.frame_index(f.shown).is_some()) {
                    self.select(frame);
                    self.zoomed = true;
                    self.zoom.doubled = 0;
                }
            }
            KeyCode::Char('+' | '=') => self.zoom_in(),
            KeyCode::Char('-') => self.zoom_out(),
            KeyCode::Esc if self.zoomed || self.zoom.seconds.is_some() => {
                self.zoomed = false;
                self.zoom = Zoom::default();
            }
            KeyCode::Esc => self.selection = None,
            _ => {}
        }
    }

    /// About half the time in each column, around the selection.
    fn zoom_in(&mut self) {
        if self.selection.is_none() {
            self.step(-1);
        }
        let Some(selection) = self.selection else {
            return;
        };
        if self.zoomed {
            if self.zoom.doubled > 0 {
                self.zoom.doubled -= 1;
                self.zoom.steps += 1;
            }
            return;
        }
        let candles = self.shown_candles();
        if self.zoom.at.is_none() {
            self.zoom.at = candles.column(selection.second);
        }
        let half = |seconds: &&u64| **seconds * 2 <= candles.seconds;
        if let Some(seconds) = Candles::SECONDS.iter().rev().find(half) {
            self.zoom.seconds = Some(*seconds);
            self.zoom.steps += 1;
        } else if self.frame_index(selection.frame.shown).is_some() {
            self.zoomed = true;
            self.zoom.seconds = None;
            self.zoom.doubled = Zoom::most_doubled(&self.session);
            self.zoom.steps += 1;
        } else {
            // Of old seconds, only a few frames are left.
            self.zoom.seconds = self.zoom.seconds.or(Some(1));
        }
    }

    fn zoom_out(&mut self) {
        if self.selection.is_none() {
            return;
        }
        self.zoom.steps = self.zoom.steps.saturating_sub(1);
        let next = if self.zoomed {
            if self.zoom.doubled < Zoom::most_doubled(&self.session) {
                self.zoom.doubled += 1;
                return;
            }
            self.zoomed = false;
            self.zoom.doubled = 0;
            Some(1)
        } else {
            let Some(seconds) = self.zoom.seconds else {
                return;
            };
            let twice = |more: &&u64| **more >= seconds * 2;
            Candles::SECONDS.iter().find(twice).copied()
        };
        let whole = Candles::new(&self.session, view::candle_columns(self.size.0));
        self.zoom.seconds = next.filter(|seconds| *seconds < whole.seconds);
        if self.zoom.seconds.is_none() {
            self.zoom = Zoom::default();
        }
    }

    fn shown_candles(&self) -> Candles {
        let second = self.selection.map(|selection| selection.second);
        Candles::shown(&self.session, self.size.0, self.zoom, second)
    }

    /// Selects the candle before or after, or the frame when zoomed in.
    fn step(&mut self, by: isize) {
        if self.zoomed && self.zoom.doubled > 0 {
            return self.step_frames(by);
        }
        if self.zoomed {
            let index = self.selection.and_then(|s| self.frame_index(s.frame.shown));
            let next = index.and_then(|index| index.checked_add_signed(by));
            if let Some(frame) = next.and_then(|next| self.session.frames.get(next)) {
                self.select(*frame);
            }
            return;
        }
        let candles = Candles::all(&self.session, self.size.0, self.zoom);
        if candles.list.is_empty() {
            return;
        }
        let selected = self.selection.and_then(|s| candles.column(s.second));
        let mut column = match selected {
            Some(column) => column.checked_add_signed(by),
            // After a map, the game is in a menu.
            None => {
                let in_map = candles.list.iter().rposition(|candle| !candle.outside);
                in_map.or(Some(candles.list.len() - 1))
            }
        };
        // Breaks have nothing to look at.
        while let Some(i) = column.filter(|i| *i < candles.list.len()) {
            if !candles.is_empty(i) {
                let frames = candles.frames(&self.session, i, None);
                let frame = view::worst(&self.session, &frames);
                if let Some(frame) = frame {
                    self.select(frame);
                }
                return;
            }
            column = i.checked_add_signed(by);
        }
    }

    /// Selects the worst frame of the column before or after, if a column has several frames.
    fn step_frames(&mut self, by: isize) {
        let index = self.selection.and_then(|s| self.frame_index(s.frame.shown));
        let Some(index) = index else {
            return;
        };
        let bin = |frame: &Frame| self.zoom.bin(&self.session, frame.shown);
        let frames = &self.session.frames;
        let selected = bin(&frames[index]);
        let next = if by > 0 {
            frames.range(index..).find(|frame| bin(frame) != selected)
        } else {
            frames
                .range(..index)
                .rev()
                .find(|frame| bin(frame) != selected)
        };
        let Some(next) = next.map(bin) else {
            return;
        };
        let start = frames.partition_point(|frame| bin(frame) < next);
        let column = frames.range(start..).take_while(|frame| bin(frame) == next);
        let column: Vec<Frame> = column.copied().collect();
        if let Some(frame) = view::worst(&self.session, &column) {
            self.select(frame);
        }
    }

    /// Selects a slower (-1) or faster (1) frame of the same candle. After its slowest frame comes
    /// the fastest of the next candle, so the numbers of the frames go on.
    fn rank(&mut self, by: isize) {
        let Some(selection) = self.selection else {
            return self.step(-1);
        };
        let candles = Candles::all(&self.session, self.size.0, self.zoom);
        let Some(mut column) = candles.column(selection.second) else {
            return;
        };
        let shown = selection.frame.shown;
        let ranked = |column: usize| candles.ranked_frames(&self.session, column, shown);
        let frames = ranked(column);
        let index = frames.iter().position(|frame| frame.shown == shown);
        let next = index.and_then(|index| index.checked_add_signed(by));
        let mut next = next.and_then(|next| frames.get(next)).copied();
        while next.is_none() {
            // Breaks have no frames.
            column = match column.checked_add_signed(-by) {
                Some(column) if column < candles.list.len() => column,
                _ => return,
            };
            let frames = ranked(column);
            next = if by < 0 {
                frames.last()
            } else {
                frames.first()
            }
            .copied();
        }
        if let Some(frame) = next {
            self.select(frame);
        }
    }

    fn next_stutter(&mut self, forward: bool) {
        let mut stutters: Vec<Frame> = self
            .session
            .seconds
            .iter()
            .flat_map(|second| &second.notable)
            .copied()
            .collect();
        if !forward {
            stutters.reverse();
        }
        let selected = self.selection.map(|selection| selection.frame.shown);
        let next = stutters.iter().find(|frame| match selected {
            None => true,
            Some(shown) if forward => frame.shown > shown,
            Some(shown) => frame.shown < shown,
        });
        if let Some(frame) = next {
            self.select(*frame);
            if self.zoomed && self.frame_index(frame.shown).is_none() {
                self.zoomed = false;
                self.zoom = Zoom::default();
            }
        }
    }

    fn next_sound(&mut self, forward: bool) {
        let shown = self.selection.map(|selection| selection.frame.shown);
        if let Some(frame) = self.session.next_sound(shown, forward) {
            self.select(frame);
            self.zoomed = true;
            self.zoom.seconds = None;
        }
    }

    fn select(&mut self, frame: Frame) {
        self.selection = Some(Selection {
            second: frame.shown / 1_000_000,
            frame,
        });
    }

    fn frame_index(&self, shown: u64) -> Option<usize> {
        self.session
            .frames
            .binary_search_by_key(&shown, |frame| frame.shown)
            .ok()
    }
}

/// The typical latency of the session before, at the same refresh rate.
struct LastLatency(Option<(u32, f32)>);

impl LastLatency {
    fn path() -> Option<PathBuf> {
        let state = user_dir("XDG_STATE_HOME", ".local/state")?;
        Some(state.join("osu-perf-launcher/live-latency"))
    }

    fn load() -> Self {
        let text = Self::path().and_then(|path| fs::read_to_string(path).ok());
        Self(text.and_then(|text| {
            // Older versions saved it without the wait for the update, and without the last word.
            let words: Vec<&str> = text.split_whitespace().collect();
            let [refresh, latency, "from-input"] = words[..] else {
                return None;
            };
            Some((refresh.parse().ok()?, latency.parse().ok()?))
        }))
    }

    fn of(&self, session: &Session) -> Option<f32> {
        let (refresh, latency) = self.0?;
        let same = refresh.abs_diff(session.output.refresh_us) < 50;
        (same && Self::counts(session)).then_some(latency)
    }

    /// Whether one number says it all.
    fn counts(session: &Session) -> bool {
        session.rates.len() == 1 && !session.is_mixed() && session.is_osu() && session.full()
    }

    /// Compares the next session with this one, if it was long enough to mean something.
    fn update(&mut self, session: &Session, save: bool) {
        let long = session.seconds.len() >= 30;
        let Some(latency) = session.typical_latency() else {
            return;
        };
        if !long || !Self::counts(session) {
            return;
        }
        self.0 = Some((session.output.refresh_us, latency));
        if let Some(path) = Self::path().filter(|_| save) {
            let _ = path.parent().map(fs::create_dir_all);
            let text = format!("{} {latency:.3} from-input\n", session.output.refresh_us);
            let _ = fs::write(path, text);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::simulate::{Simulation, story};

    #[test]
    fn zooms_from_the_session_to_single_frames_and_back() {
        let mut session = Session::default();
        for line in Simulation::default().run(&story("mixed")).lines() {
            session.add(input::parse(line).unwrap().unwrap());
        }
        session.finish();
        let mut app = App {
            session,
            selection: None,
            zoomed: false,
            zoom: Zoom::default(),
            help: false,
            details: false,
            doctor: None,
            live: false,
            checking: false,
            check: false,
            last_latency: LastLatency(None),
            size: (100, 200),
        };
        let level = |app: &App| match app.zoomed {
            true => (0, 1 << app.zoom.doubled),
            false => (app.shown_candles().seconds, 0),
        };
        app.press(KeyCode::Char('n'));
        let frame = app.selection.unwrap().frame;
        assert!(frame.lost > 0);
        let mut levels = vec![level(&app)];
        loop {
            app.press(KeyCode::Char('+'));
            if levels.last() == Some(&level(&app)) {
                break;
            }
            levels.push(level(&app));
            assert_eq!(app.selection.unwrap().frame.shown, frame.shown);
            // The stutter is there at every level: below the cursor, or in the refresh before.
            let lines = app.view(true).draw();
            let lines: Vec<_> = lines.iter().map(|line| line.render(100, false)).collect();
            let cursor = lines.iter().find_map(|line| line.split_once('▼'));
            let cursor = cursor.unwrap().0.chars().count();
            let row = lines.iter().find(|line| line.starts_with("     stutter │"));
            if let Some(row) = row {
                let cell = row.chars().nth(cursor).unwrap();
                assert!(cell.is_ascii_digit() || cell == '+', "{lines:#?}");
                // With its color, at every level.
                let row = app.view(true).draw().into_iter().map(|line| line.cells());
                let mut row = row.filter(|cells| cells.get(cursor).is_some_and(|c| c.0 == cell));
                assert!(row.any(|cells| cells[cursor].1.color.is_some()));
            }
        }
        assert_eq!(levels.last(), Some(&(0, 1)));
        assert!(levels.windows(2).all(|two| two[0] != two[1]));
        assert!(levels.contains(&(1, 0)) && levels.contains(&(0, 2)));
        for expected in levels.iter().rev().skip(1) {
            app.press(KeyCode::Char('-'));
            assert_eq!(level(&app), *expected);
        }
        app.press(KeyCode::Char('-'));
        assert_eq!(level(&app), levels[0]);

        // With several frames in a column, each step goes to another column, and back.
        for _ in 0..levels.len() - 3 {
            app.press(KeyCode::Char('+'));
        }
        assert!(app.zoomed && app.zoom.doubled > 0);
        let bin = |app: &App| {
            let shown = app.selection.unwrap().frame.shown;
            app.zoom.bin(&app.session, shown)
        };
        let before = bin(&app);
        app.press(KeyCode::Right);
        assert!(bin(&app) > before);
        app.press(KeyCode::Left);
        assert_eq!(bin(&app), before);
        // The sound is the one of the whole column: as many presses as its frames have.
        let mut with_presses = 0;
        for _ in 0..12 {
            app.press(KeyCode::Right);
            let here = bin(&app);
            let frames = app.session.frames.iter();
            let frames = frames.filter(|f| app.zoom.bin(&app.session, f.shown) == here);
            let count: usize = frames.map(|f| app.session.hits_of(f).len()).sum();
            let lines = app.view(true).draw();
            let lines: Vec<_> = lines.iter().map(|line| line.render(200, false)).collect();
            if count > 0 {
                with_presses += 1;
                let title = format!("  Sound of {count} key press");
                assert!(lines.iter().any(|l| l.starts_with(&title)), "{lines:#?}");
            } else {
                assert!(
                    lines
                        .iter()
                        .any(|l| l == "  Sound   no hits in this column")
                );
            }
            assert!(
                lines
                    .iter()
                    .any(|l| l.starts_with("  Audio buffer in this column"))
            );
            let row = lines
                .iter()
                .find(|l| l.starts_with("audio buffer │"))
                .unwrap();
            assert!(
                row.matches(['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'])
                    .count()
                    > 5
            );
        }
        assert!(with_presses > 0);
        app.press(KeyCode::Esc);
        assert!(!app.zoomed && app.zoom.seconds.is_none() && app.selection.is_some());

        // Near the border, the cursor goes to the middle, and back.
        app.zoom = Zoom::default();
        app.selection = None;
        app.press(KeyCode::Right);
        let cursor = |app: &App| view::cursor_of(&app.view(true).draw()).unwrap() as i32 - 14;
        let border = cursor(&app);
        assert!(border > 45, "{border}");
        let (mut at, mut levels) = (border, 0);
        while level(&app) != (0, 1) {
            app.press(KeyCode::Char('+'));
            levels += 1;
            // With seconds, there is nothing after the last one.
            if app.zoomed {
                assert!((cursor(&app) - 33).abs() <= (at - 33).abs());
                at = cursor(&app);
            }
        }
        assert!((at - 33).abs() < 4, "{at}");
        for _ in 0..levels {
            app.press(KeyCode::Char('-'));
        }
        assert_eq!(
            (cursor(&app), level(&app)),
            (border, (app.shown_candles().seconds, 0))
        );

        // In between, only the chart changes, and the cursor stays.
        let lines = app.view(true).draw();
        for factor in [1.3, 0.7] {
            let between = view::stretched(&lines, factor, 0.);
            assert_eq!(between.len(), lines.len());
            let mut changed = 0;
            for (old, new) in lines.iter().zip(&between) {
                let (old, new) = (old.render(300, false), new.render(300, false));
                if new.trim().is_empty() || old == new {
                    continue;
                }
                changed += 1;
                // The texts on the right stay where they are.
                assert_eq!(
                    old.find("  one refresh").is_some(),
                    new.ends_with("  one refresh")
                );
                assert!(old.chars().take(14).eq(new.chars().take(14)));
            }
            assert!(changed > 3, "{changed}");
        }

        // Without the old frames, a second is the end.
        app.session.frames.clear();
        for _ in 0..20 {
            app.press(KeyCode::Char('+'));
        }
        assert_eq!(level(&app), (1, 0));
    }
}
