//! `osu-perf live`: shows the way of each frame of a game to the screen, and what makes
//! it stutter.

mod background;
mod input;
mod offset;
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
usage: osu-perf live [FILE | --last] [--record FILE] [--osu-log FILE] [--app APP_ID] [--print]

Shows how the frames of lazer get to the screen while you play, and what makes it stutter.
Start it, play, then come back to this window: it records while the game has the focus.

  FILE            show a recording instead
  --last          show the last session which the launcher recorded
  --record FILE   also write what it reads to FILE, to look at it again or to send it
  --osu-log FILE  lazer's frame log (default: $OSU_FRAMEWORK_FRAME_LOG, or the launcher's)
  --app APP_ID    another game instead of lazer
  --print         print the panel once at the end, without keys
  --ready FILE    write to FILE when the panel starts, for scripts

It works on each desktop and with each lazer, but not everywhere with everything:
  the patched niri        the way of each frame. When it runs as another user, sudo asks for a password.
  another desktop         lazer with [+log] tells about its frames itself, with the frame log on and on Wayland.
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
    last: bool,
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
            "--last" => args.last = true,
            "--ready" => args.ready = Some(value()?.into()),
            option if option.starts_with('-') && option != "-" => {
                return Err(format!("unknown option {option}"));
            }
            _ if args.file.is_none() => args.file = Some(arg.into()),
            _ => return Err(format!("only one FILE, not also {arg}")),
        }
    }
    if args.last && args.file.is_some() {
        return Err("either FILE or --last, not both".to_owned());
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
    Some(launcher_cache()?.join("frames.jsonl"))
}

fn launcher_cache() -> Option<PathBuf> {
    Some(user_dir("XDG_CACHE_HOME", ".cache")?.join("osu-perf"))
}

fn last_session() -> Result<PathBuf, String> {
    let path = launcher_cache()
        .ok_or("$HOME is not set")?
        .join("last-session.jsonl");
    match path.metadata() {
        Ok(file) if file.len() > 0 => Ok(path),
        _ => Err(format!(
            "there is no last session in {}. The launcher records one with \"Launch with live view\".",
            path.display()
        )),
    }
}

fn user_dir(variable: &str, in_home: &str) -> Option<PathBuf> {
    match std::env::var_os(variable).filter(|dir| !dir.is_empty()) {
        Some(dir) => Some(dir.into()),
        None => Some(PathBuf::from(std::env::var_os("HOME")?).join(in_home)),
    }
}

fn run(args: Args) -> Result<(), String> {
    let file = match args.last {
        true => Some(last_session()?),
        false => args.file.filter(|file| file.as_os_str() != "-"),
    };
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
        scroll: 0,
        built: view::Built::default(),
        bar: None,
        zoom: Zoom::default(),
        fitted: false,
        help: None,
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
    app.help = None;
    app.doctor = None;
    if from_launcher && interactive && sources::osu_runs() {
        app.last_latency.update(&app.session, live);
        eprintln!(
            "osu-perf: the live view is closed, but lazer still runs.\n\
             osu-perf: this window waits until you quit lazer, to give the sound card back.\n\
             osu-perf: to open it again: osu-perf live, in another terminal"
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
            if !matches!(event, Ok(Event::Key(_)) | Err(_)) {
                app.built = view::Built::default();
            }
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
                    let is_chart = app.doctor.is_none() && app.help.is_none();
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
                        let new = app.view(true).draw();
                        // In three equal steps, and the last one is the new chart.
                        for step in [1., 2.] {
                            if queued.is_some() || !view::has_height(&new) {
                                break;
                            }
                            app.print(&view::between(&lines, &new, whole, step / 3.))?;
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
            app.scroll = 0;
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

/// Terminals send only a few arrow keys for each step of the wheel.
const SCROLL_ROWS: usize = 2;
const SCROLL_KEYS: [KeyCode; 9] = [
    KeyCode::Up,
    KeyCode::Char('k'),
    KeyCode::Down,
    KeyCode::Char('j'),
    KeyCode::PageUp,
    KeyCode::PageDown,
    KeyCode::Char(' '),
    KeyCode::Home,
    KeyCode::End,
];

/// The first line after one of the `SCROLL_KEYS`.
fn scrolled(key: KeyCode, first: usize, last: usize, page: usize) -> usize {
    let first = first.min(last);
    let first = match key {
        KeyCode::Up | KeyCode::Char('k') => first.saturating_sub(SCROLL_ROWS),
        KeyCode::Down | KeyCode::Char('j') => first + SCROLL_ROWS,
        KeyCode::PageUp => first.saturating_sub(page),
        KeyCode::PageDown | KeyCode::Char(' ') => first + page,
        KeyCode::Home => 0,
        _ => last,
    };
    first.min(last)
}

struct App {
    session: Session,
    selection: Option<Selection>,
    zoomed: bool,
    zoom: Zoom,
    fitted: bool,
    /// The first line of the page with the keys, if it is open.
    help: Option<usize>,
    details: bool,
    scroll: usize,
    /// Empty again after everything but scrolling.
    built: view::Built,
    /// The rows with the mark of the scroll bar.
    bar: Option<std::ops::Range<usize>>,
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
            scroll: self.scroll,
            zoom: self.zoom,
            fitted: self.fitted,
            help: self.help,
            details: self.details,
            doctor: self.doctor.map(|first| DoctorPage {
                first,
                live: self.live,
                checking: self.checking,
            }),
            live: self.live,
            interactive,
            last_latency: self.last_latency.of(&self.session),
            width: self.size.0,
            height: self.size.1,
        }
    }

    /// The time of a column, in microseconds.
    fn level(&self) -> u64 {
        if self.zoomed {
            self.zoom.column_us(&self.session)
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
        // The scroll bar needs a column, and one before it.
        let size = (usize::from(width).saturating_sub(2), height.into());
        if self.size != size {
            self.size = size;
            self.built = view::Built::default();
        }
        let mut built = std::mem::take(&mut self.built);
        let view = self.view(true);
        let lines = view.draw_with(&mut built);
        let (scroll, last) = match self.doctor {
            _ if self.help.is_some() => (self.help.unwrap_or(0), view.help_scroll()),
            Some(first) => {
                let page = self.size.1.saturating_sub(view::DOCTOR_FRAME).max(1);
                (first, view.doctor_lines().len().saturating_sub(page))
            }
            None => (self.scroll, view.scroll_range(&mut built).0),
        };
        self.built = built;
        // Not next to the keys.
        let rows = lines.len().min(self.size.1).saturating_sub(2);
        self.bar = view::scroll_mark(scroll, last, rows);
        self.print(&lines)
    }

    fn print(&self, lines: &[Line]) -> io::Result<()> {
        let colors = std::env::var_os("NO_COLOR").is_none();
        let mut out = io::stdout().lock();
        queue!(out, BeginSynchronizedUpdate, MoveTo(0, 0))?;
        for (row, line) in lines.iter().take(self.size.1).enumerate() {
            // Not after the line: the cursor can still be on its last cell.
            queue!(out, MoveTo(0, row as u16), Clear(ClearType::UntilNewLine))?;
            write!(out, "{}", line.render(self.size.0, colors))?;
            // Only the mark, thin and gray, as a whole bar draws the eye away from the chart.
            if self.bar.as_ref().is_some_and(|mark| mark.contains(&row)) {
                let bar = Line::styled("│", text::DIM);
                queue!(out, MoveTo(self.size.0 as u16 + 1, row as u16))?;
                write!(out, "{}", bar.render(1, colors))?;
            }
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
            KeyCode::Up | KeyCode::Char('k') => first.min(last).saturating_sub(SCROLL_ROWS),
            KeyCode::Down | KeyCode::Char('j') => first + SCROLL_ROWS,
            KeyCode::PageUp => first.min(last).saturating_sub(page),
            KeyCode::PageDown | KeyCode::Char(' ') => first + page,
            KeyCode::Home => 0,
            KeyCode::End => last,
            _ => first,
        };
        self.doctor = Some(first.min(last));
    }

    fn press(&mut self, key: KeyCode) {
        if let Some(first) = self.help {
            self.help = SCROLL_KEYS.contains(&key).then(|| {
                let last = self.view(true).help_scroll();
                scrolled(key, first, last, self.size.1.saturating_sub(2).max(1))
            });
            return;
        }
        if let Some(first) = self.doctor {
            return self.press_in_doctor(first, key);
        }
        if self.scroll(key) {
            return;
        }
        self.built = view::Built::default();
        let had = (self.selection.is_some(), self.details);
        self.press_in_chart(key);
        // The summary has too few lines to be scrolled.
        let closed = had.0 && self.selection.is_none() && !self.details;
        if closed || self.details != had.1 {
            self.scroll = 0;
        }
    }

    /// Whether the key scrolls.
    fn scroll(&mut self, key: KeyCode) -> bool {
        if !SCROLL_KEYS.contains(&key) {
            return false;
        }
        let mut built = std::mem::take(&mut self.built);
        let (last, rows) = self.view(true).scroll_range(&mut built);
        self.built = built;
        let page = rows.saturating_sub(1).max(1);
        self.scroll = scrolled(key, self.scroll, last, page);
        true
    }

    fn press_in_chart(&mut self, key: KeyCode) {
        match key {
            KeyCode::Char('d') => {
                self.doctor = Some(0);
                self.check = self.live;
            }
            KeyCode::Char('?') => self.help = Some(0),
            KeyCode::Tab if self.selection.is_none() => self.details = !self.details,
            KeyCode::Left | KeyCode::Char('h') => self.step(-1),
            KeyCode::Right | KeyCode::Char('l') => self.step(1),
            KeyCode::Char('z') => self.fitted = !self.fitted,
            KeyCode::Char('n') => self.next_stutter(true),
            KeyCode::Char('N') => self.next_stutter(false),
            KeyCode::Char('s') => self.next_sound(true),
            KeyCode::Char('S') => self.next_sound(false),
            KeyCode::Enter => {
                if self.selection.is_none() {
                    self.step(-1);
                }
                let shown = self.selection.map(|selection| selection.frame);
                if let Some(frame) = shown.filter(|f| self.session.index_of(f).is_some()) {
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
            KeyCode::Esc if self.selection.is_some() => self.selection = None,
            KeyCode::Esc => self.details = false,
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
        } else if self.session.index_of(&selection.frame).is_some() {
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
            let index = self.selection.and_then(|s| self.session.index_of(&s.frame));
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
        let index = self.selection.and_then(|s| self.session.index_of(&s.frame));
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
            if self.zoomed && self.session.index_of(frame).is_none() {
                self.zoomed = false;
                self.zoom = Zoom::default();
            }
        }
    }

    fn next_sound(&mut self, forward: bool) {
        let from = self.selection.as_ref().map(|selection| &selection.frame);
        if let Some(frame) = self.session.next_sound(from, forward) {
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
}

/// The refresh and the median latency of the last sessions: one without tearing, and one with it.
/// Their latencies are too different to compare.
#[derive(Default)]
struct LastLatency([Option<(u32, f32)>; 2]);

impl LastLatency {
    const MODES: [&str; 2] = ["vsync", "tearing"];

    fn path() -> Option<PathBuf> {
        let state = user_dir("XDG_STATE_HOME", ".local/state")?;
        Some(state.join("osu-perf-launcher/live-latency"))
    }

    fn load() -> Self {
        let text = Self::path().and_then(|path| fs::read_to_string(path).ok());
        text.map(|text| Self::parse(&text)).unwrap_or_default()
    }

    fn parse(text: &str) -> Self {
        let mut last = Self::default();
        for line in text.lines() {
            // Older versions saved it without the mode, or without the wait for the update.
            let words: Vec<&str> = line.split_whitespace().collect();
            let [refresh, latency, "from-input", mode] = words[..] else {
                continue;
            };
            let mode = Self::MODES.iter().position(|name| *name == mode);
            if let (Some(mode), Ok(refresh), Ok(latency)) = (mode, refresh.parse(), latency.parse())
            {
                last.0[mode] = Some((refresh, latency));
            }
        }
        last
    }

    fn text(&self) -> String {
        let modes = Self::MODES.iter().zip(self.0);
        let lines = modes.filter_map(|(mode, last)| {
            let (refresh, latency) = last?;
            Some(format!("{refresh} {latency:.3} from-input {mode}\n"))
        });
        lines.collect()
    }

    fn of(&self, session: &Session) -> Option<f32> {
        let (refresh, latency) = self.0[usize::from(session.summary.is_tearing())]?;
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
        let Some(latency) = session.median_latency() else {
            return;
        };
        if !long || !Self::counts(session) {
            return;
        }
        let mode = usize::from(session.summary.is_tearing());
        self.0[mode] = Some((session.output.refresh_us, latency));
        if let Some(path) = Self::path().filter(|_| save) {
            let _ = path.parent().map(fs::create_dir_all);
            let _ = fs::write(path, self.text());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::simulate::{Simulation, story};

    fn app(recording: &str) -> App {
        let mut session = Session::default();
        for line in recording.lines() {
            session.add(input::parse(line).unwrap().unwrap());
        }
        session.finish();
        App {
            session,
            selection: None,
            zoomed: false,
            scroll: 0,
            built: view::Built::default(),
            bar: None,
            zoom: Zoom::default(),
            fitted: false,
            help: None,
            details: false,
            doctor: None,
            live: false,
            checking: false,
            check: false,
            last_latency: LastLatency::default(),
            size: (100, 200),
        }
    }

    #[test]
    fn scrolls_the_help() {
        let mut app = app(&Simulation::default().run(&story("smooth")));
        let text = |app: &App| {
            let lines = app.view(true).draw();
            assert!(lines.len() <= app.size.1);
            let lines = lines.into_iter().map(|line| line.render(100, false));
            lines.collect::<Vec<_>>().join("\n")
        };
        app.press(KeyCode::Char('?'));
        let whole = text(&app);
        assert!(whole.contains("  Keys"), "{whole}");
        assert!(whole.contains("reaches screen middle"), "{whole}");
        assert!(!whole.contains("↑↓ scroll"), "{whole}");
        app.press(KeyCode::Down);
        assert_eq!(text(&app), whole);
        app.size.1 = 20;
        assert!(text(&app).contains("↑↓ scroll, 1-19 of "));
        app.press(KeyCode::End);
        let end = text(&app);
        assert!(
            end.contains("A selection ends") && !end.contains("  Keys"),
            "{end}"
        );
        app.press(KeyCode::Esc);
        assert!(app.help.is_none() && app.scroll == 0);
    }

    #[test]
    fn compares_only_sessions_of_the_same_kind() {
        let mut session = app(&Simulation::default().run(&story("smooth"))).session;
        let refresh = session.output.refresh_us;
        let text =
            format!("{refresh} 9.000 from-input vsync\n{refresh} 3.000 from-input tearing\n");
        let last = LastLatency::parse(&text);
        assert_eq!(last.text(), text);
        assert_eq!(last.of(&session), Some(9.));
        session.summary.torn = Some(session.summary.frames);
        assert_eq!(last.of(&session), Some(3.));
        // It does not tell the mode.
        let old = LastLatency::parse(&format!("{refresh} 3.000 from-input\n"));
        assert_eq!(old.of(&session), None);
    }

    #[test]
    fn does_not_blame_vsync_for_a_late_frame() {
        let mut app = app(&Simulation::default().run(&story("mixed")));
        let row = |app: &App| {
            let lines = app.view(true).draw();
            let mut lines = lines.iter().map(|line| line.render(400, false));
            lines
                .find(|line| {
                    line.starts_with("  ├─ waits for") || line.starts_with("  ├─ compositor")
                })
                .unwrap()
        };
        let usual = app.session.median_steps().unwrap()[0];
        let frames = app.session.frames.clone();
        let frames = || frames.iter().filter(|frame| frame.full && frame.in_map);
        let late = frames().find(|frame| frame.steps()[0] > usual * 1.8);
        app.select(*late.unwrap());
        app.zoomed = true;
        assert!(row(&app).contains("waits for next frame"), "{}", row(&app));
        let normal = frames().find(|frame| (frame.steps()[0] - usual).abs() < 0.1);
        app.select(*normal.unwrap());
        assert!(row(&app).contains("compositor VSync"), "{}", row(&app));
    }

    #[test]
    fn keeps_the_candles_until_single_frames() {
        let mut app = app(&Simulation::default().run(&story("smooth")));
        // As with tearing: many frames in a refresh.
        let first = app.session.frames[0].shown;
        for (i, frame) in app.session.frames.iter_mut().enumerate() {
            (frame.shown, frame.gap) = (first + i as u64 * 700, 700);
            frame.torn = Some(true);
        }
        app.session.summary.torn = Some(app.session.summary.frames);
        app.session.set_gaps(700);
        assert_eq!(
            view::Zoom::unit(&app.session),
            app.session.output.refresh_us / 4
        );
        app.select(app.session.frames[2000]);
        app.zoomed = true;
        app.zoom.doubled = view::Zoom::most_doubled(&app.session);
        loop {
            let lines = app.view(true).draw();
            let lines: Vec<_> = lines.iter().map(|line| line.render(400, false)).collect();
            let text = lines.join("\n");
            let is_single = app.zoom.doubled == 0;
            assert_eq!(text.contains(" combined"), !is_single, "{text}");
            // The median is 6.5 ms, which would need more than two refreshes.
            assert!(text.contains("one refresh"), "{text}");
            if is_single {
                break;
            }
            app.press(KeyCode::Char('+'));
        }
    }

    #[test]
    fn fits_the_height_to_the_frames_in_maps() {
        let mut app = app(&Simulation::default().run(&story("menus")));
        let draw = |app: &App| {
            let lines = app.view(true).draw();
            let lines = lines.into_iter().map(|line| line.render(400, false));
            lines.collect::<Vec<_>>().join("\n")
        };
        let from_zero = draw(&app);
        assert!(from_zero.contains("0 ┤") && !from_zero.contains(", only "));
        for zoomed in [false, true] {
            if zoomed {
                app.select(app.session.frames[2000]);
                app.zoomed = true;
            }
            app.press(KeyCode::Char('z'));
            let text = draw(&app);
            assert!(
                text.contains("Picture latency") && text.contains(", only "),
                "{text}"
            );
            assert!(!text.contains("  0 ┤"), "{text}");
            app.press(KeyCode::Char('z'));
            assert!(!draw(&app).contains(", only "));
        }
        app.press(KeyCode::Esc);
        app.press(KeyCode::Esc);
        assert_eq!(draw(&app), from_zero);
    }

    #[test]
    fn a_long_menu_does_not_leave_the_fitted_chart() {
        let all = |from: u32, count: u32| (0..count).map(|i| from + i % 900).collect();
        let (map, menu) = (all(5450, 900), all(7200, 900));
        let columns = |maps: usize, menus: usize| {
            let maps = std::iter::repeat_n((&map, true), maps);
            let all = maps.chain(std::iter::repeat_n((&menu, false), menus));
            view::Heights::around(&all.collect::<Vec<_>>())
        };
        let heights = columns(3, 105).unwrap();
        assert!(heights.bottom <= 5.45 && heights.top >= 8., "{heights:?}");
        assert!(!view::candle_cells(&menu, 7.6, heights, 8).contains(&'▲'));
        let heights = columns(3, 1).unwrap();
        let cells = view::candle_cells(&menu, 7.6, heights, 8);
        assert_eq!(cells.iter().collect::<String>(), "       ▲", "no wall");
        // A short one does not change the scale.
        assert_eq!(columns(3, 1), columns(3, 0));
        assert_eq!(columns(0, 0), None);
    }

    #[test]
    fn a_freeze_does_not_flatten_the_fitted_chart() {
        let ms = |ms: f32| (ms * 1000.) as u32;
        let fast = |i: u32| ms(2.6 + (i % 20) as f32 / 10.);
        let usual = (0..5000).map(fast).collect();
        let freeze = (0..5000).map(fast).chain([ms(511.)]).collect();
        // Far fewer frames than the others, but as wide in the chart.
        let slow = (0..20).map(|_| ms(6.)).collect();
        let mut columns = vec![(&usual, true); 40];
        columns.push((&freeze, true));
        columns.extend([(&slow, true); 4]);
        let heights = view::Heights::around(&columns).unwrap();
        assert!(
            heights.bottom >= 2. && (6. ..8.).contains(&heights.top),
            "{heights:?}"
        );
        let cells = view::candle_cells(&freeze, 4., heights, 8);
        assert!(cells[7] == '▲' && !cells.contains(&'▼'), "{cells:?}");
        let below = [ms(1.)].into_iter().collect();
        assert_eq!(view::candle_cells(&below, 4., heights, 8)[0], '▼');
    }

    #[test]
    fn fits_the_chart_to_the_latency_with_tearing() {
        let mut app = app(&Simulation::default().run(&story("smooth")));
        app.session.output.refresh_us = 22_237;
        for second in &mut app.session.seconds {
            second.refresh_us = 22_237;
        }
        for frame in &mut app.session.frames {
            frame.refresh_us = 22_237;
        }
        let axis = |app: &App| {
            let lines = app.view(true).draw();
            let mut lines = lines.iter().map(|line| line.render(400, false));
            let top = lines.find(|line| line.contains(" ms ┤")).unwrap();
            let has_refresh = lines.any(|line| line.ends_with("  one refresh"));
            (
                top.split(" ms").next().unwrap().trim().to_owned(),
                has_refresh,
            )
        };
        assert_eq!(axis(&app), ("44.5".to_owned(), true));
        app.session.summary.torn = Some(app.session.summary.frames);
        assert_eq!(axis(&app), ("20.0".to_owned(), false));
        app.select(app.session.frames[2000]);
        app.zoomed = true;
        for doubled in [0, 3] {
            app.zoom.doubled = doubled;
            assert_eq!(axis(&app), ("20.0".to_owned(), false));
        }
    }

    #[test]
    fn scrolls_what_has_no_room() {
        let mut app = app(&Simulation::default().run(&story("mixed")));
        let draw = |app: &App| -> Vec<String> {
            let lines = app.view(true).draw();
            lines.iter().map(|line| line.render(400, false)).collect()
        };
        app.press(KeyCode::Tab);
        for height in [60, 24, 10] {
            app.press(KeyCode::Home);
            app.size = (150, u16::MAX.into());
            let all = draw(&app);
            app.size = (150, height);
            let mut seen = draw(&app);
            for _ in 0..all.len() {
                let lines = draw(&app);
                assert_eq!(lines.len(), height);
                assert!(lines[height - 1].contains("↑↓ scroll, "), "{lines:#?}");
                assert!(lines[height - 1].contains("Ctrl+Q quit"), "{lines:#?}");
                seen.extend(lines);
                app.press(KeyCode::Down);
            }
            let missing: Vec<_> = all[..all.len() - 1]
                .iter()
                .filter(|line| !seen.contains(line))
                .collect();
            assert!(missing.is_empty(), "{height}: {missing:#?}");
            // The chart is as small as it can be, if it did not scroll away.
            let chart = |app: &App| {
                let lines = draw(app);
                lines
                    .iter()
                    .filter(|line| matches!(line.chars().nth(13), Some('┤' | '│')))
                    .count()
            };
            if height == 60 {
                let small = chart(&app);
                let lines = draw(&app);
                let dots = lines
                    .iter()
                    .find(|line| line.starts_with("      frames │▮"));
                let dots = dots.unwrap_or_else(|| panic!("{lines:#?}"));
                assert!(!lines.iter().any(|line| line.contains("┼─")), "{lines:#?}");
                assert!(!dots.contains(['▲', '╹', '╻', '┃']), "{dots}");
                assert!(
                    !lines.iter().any(|line| line.contains(" ms ┤")),
                    "{lines:#?}"
                );
                app.press(KeyCode::Home);
                assert_eq!(chart(&app), small + 7);
                assert!(draw(&app).iter().any(|line| line.contains("┼─")));
                app.press(KeyCode::Down);
                assert_eq!(chart(&app), small + 7 - SCROLL_ROWS);
                app.press(KeyCode::End);
            }
            let last = app.scroll;
            app.press(KeyCode::Down);
            assert_eq!(app.scroll, last);
            app.press(KeyCode::PageUp);
            assert!(app.scroll < last);
        }
        // It stays where it is, except in the summary.
        let scroll = app.scroll;
        assert!(scroll > 0);
        for key in [
            KeyCode::Left,
            KeyCode::Left,
            KeyCode::Char('n'),
            KeyCode::Esc,
        ] {
            app.press(key);
            assert_eq!(app.scroll, scroll, "{key:?}");
        }
        assert!(app.details && app.selection.is_none());
        app.press(KeyCode::Esc);
        assert!(!app.details && app.scroll == 0);
        app.size = (150, 24);
        app.press(KeyCode::Left);
        app.press(KeyCode::PageDown);
        assert!(app.scroll > 0);
        app.press(KeyCode::Esc);
        assert!(app.selection.is_none() && app.scroll == 0);
    }

    #[test]
    fn the_cursor_does_not_touch_the_candle() {
        let mut seen = 0;
        for name in ["mixed", "smooth", "menus"] {
            let mut app = app(&Simulation::default().run(&story(name)));
            app.size = (150, 60);
            for key in "hhh+h+h+h+h+h+h+h+h-h-h-h-h-hhh".chars() {
                app.press(KeyCode::Char(key));
                let lines = app.view(true).draw();
                let lines = lines.iter().map(|line| line.render(400, false));
                let rows = lines.filter(|line| matches!(line.chars().nth(13), Some('┤' | '│')));
                let rows: Vec<Vec<char>> = rows.map(|line| line.chars().collect()).collect();
                for (above, below) in rows.iter().zip(&rows[1..]).take(7) {
                    for (above, below) in above.iter().zip(below).skip(14) {
                        seen += usize::from(*above == '┊');
                        let touch = (*above == '┊' && "┃│╿╽╹".contains(*below))
                            || (*below == '┊' && "┃│╿╽╻".contains(*above));
                        assert!(!touch, "{name} {key}: {above} on {below}");
                    }
                }
            }
        }
        assert!(seen > 100, "{seen}");
    }

    #[test]
    fn the_cursor_changes_no_candle() {
        for name in ["mixed", "smooth", "menus"] {
            let mut app = app(&Simulation::default().run(&story(name)));
            app.size = (150, 60);
            let chart = |app: &App| -> Vec<Vec<char>> {
                let lines = app.view(true).draw();
                let lines = lines.iter().map(|line| line.render(400, false));
                let rows = lines.filter(|line| matches!(line.chars().nth(13), Some('┤' | '│')));
                let rows = rows.take(8).map(|line| line.chars().skip(14).collect());
                rows.collect()
            };
            let without = chart(&app);
            for _ in 0..40 {
                app.press(KeyCode::Left);
                for (row, plain) in chart(&app).iter().zip(&without) {
                    for (cell, plain) in row.iter().zip(plain) {
                        let is_empty = matches!(plain, ' ' | '┄');
                        assert!(cell == plain || (is_empty && "┊╵╷".contains(*cell)));
                    }
                }
            }
        }
    }

    #[test]
    fn stays_folded_at_each_zoom() {
        for height in [30, 45, 60] {
            let mut app = app(&Simulation::default().run(&story("mixed")));
            app.size = (150, height);
            app.press(KeyCode::Left);
            app.press(KeyCode::End);
            let scroll = app.scroll;
            assert!(scroll > 0, "{height}");
            let is_folded = |app: &App| {
                let lines = app.view(true).draw();
                let mut lines = lines.iter().map(|line| line.render(400, false));
                lines.any(|line| line.starts_with("      frames │"))
            };
            assert!(is_folded(&app), "{height}");
            let mut levels = 0;
            for key in ['+', '-'] {
                for _ in 0..20 {
                    let before = app.zoom.steps;
                    app.press(KeyCode::Char(key));
                    levels += usize::from(app.zoom.steps != before);
                    assert_eq!(app.scroll, scroll);
                    assert!(is_folded(&app), "{height} {key} {}", app.zoom.steps);
                }
            }
            assert!(levels > 6, "{levels}");
            app.press(KeyCode::Enter);
            assert!(app.zoomed && app.scroll == scroll && is_folded(&app));
            app.press(KeyCode::Home);
            assert!(app.scroll == 0 && !is_folded(&app));
        }
    }

    #[test]
    fn draws_the_same_from_what_is_built() {
        let mut app = app(&Simulation::default().run(&story("mixed")));
        app.size = (150, 45);
        let keys = [
            KeyCode::Tab,
            KeyCode::Down,
            KeyCode::PageDown,
            KeyCode::Left,
            KeyCode::Up,
            KeyCode::Char('n'),
            KeyCode::Down,
            KeyCode::Enter,
            KeyCode::Down,
            KeyCode::Right,
            KeyCode::Char('-'),
            KeyCode::Up,
            KeyCode::Esc,
            KeyCode::Esc,
            KeyCode::End,
            KeyCode::Esc,
        ];
        for key in keys.into_iter().cycle().take(60) {
            app.press(key);
            let render = |lines: Vec<Line>| -> Vec<String> {
                lines.iter().map(|line| line.render(150, true)).collect()
            };
            let mut built = std::mem::take(&mut app.built);
            let fast = render(app.view(true).draw_with(&mut built));
            app.built = built;
            assert_eq!(fast, render(app.view(true).draw()), "{key:?}");
        }
    }

    #[test]
    fn compares_a_column_and_a_frame_with_the_session() {
        let mut app = app(&Simulation::default().run(&story("mixed")));
        let frames = &app.session.frames;
        let slow = frames
            .iter()
            .max_by_key(|frame| frame.latency_us(true))
            .copied();
        app.select(slow.unwrap());
        let find = |app: &App, name: &str| {
            let lines = app.view(true).draw();
            let mut lines = lines.iter().map(|line| line.render(400, false));
            let line = lines.find(|line| line.contains(name));
            line.unwrap_or_else(|| panic!("no {name}"))
        };
        let numbers = |line: &str| -> Vec<f32> {
            let words = line.split_whitespace().filter_map(|word| {
                let word = word.trim_start_matches('≈');
                word.contains('.').then(|| word.parse().ok())?
            });
            words.collect()
        };
        let names = find(&app, "column max");
        assert!(names.trim_start().starts_with("session ~"), "{names}");
        let (_, count) = names.split_once("slow of ").unwrap();
        let count: usize = count.split_whitespace().next().unwrap().parse().unwrap();
        assert!(count > 100, "{names}");
        let total = find(&app, "  picture latency ");
        let slow = total
            .split_whitespace()
            .rev()
            .find_map(|word| word.parse::<usize>().ok());
        assert_eq!(slow, Some(1), "{total}");
        let [session, max] = numbers(&total)[..] else {
            panic!("not two numbers: {total}");
        };
        let slowest = app.selection.as_ref().unwrap().frame.latency_us(true) as f32 / 1000.;
        assert!(
            session < max && (max - slowest).abs() < 0.01,
            "{total} {slowest}"
        );

        app.press(KeyCode::Enter);
        app.zoom.doubled = 0;
        let names = find(&app, "session ~    this frame");
        assert!(!names.contains("slow of"), "{names}");
        for row in [
            "  picture latency ",
            "GPU draws ",
            "since the frame before ",
        ] {
            let line = find(&app, row);
            assert_eq!(numbers(&line).len(), 2, "{line}");
        }
    }

    #[test]
    fn has_the_edges_while_it_zooms_out() {
        let mut app = app(&Simulation::default().run(&story("smooth")));
        app.select(app.session.frames[app.session.frames.len() / 2]);
        app.zoomed = true;
        for _ in 0..3 {
            let (old, zoom, level) = (app.view(true).draw(), app.zoom, app.level());
            app.press(KeyCode::Char('-'));
            assert!(app.zoomed && app.zoom.doubled > zoom.doubled);
            let new = app.view(true).draw();
            let whole = level as f32 / app.level() as f32;
            for part in [1. / 3., 2. / 3.] {
                let lines = view::between(&old, &new, whole, part);
                assert_eq!(lines.len(), new.len());
                let row = |lines: &[Line]| -> Vec<char> {
                    let mut rows = lines.iter().map(|line| line.render(400, false));
                    let row = rows.find(|row| row.starts_with("     scanout │"));
                    row.unwrap().chars().skip(14).take(60).collect()
                };
                assert!(row(&new).iter().all(|cell| *cell == '▪'), "{:?}", row(&new));
                assert_eq!(row(&lines), row(&new));
            }
        }
    }

    #[test]
    fn fits_in_narrow_terminals() {
        let mut app = app(&Simulation::default().run(&story("mixed")));
        for width in [80, 100, 120] {
            app.size = (width, 200);
            for key in "n+++++++++++-?".chars() {
                app.press(KeyCode::Char(key));
                for line in app.view(true).draw() {
                    let text = line.render(400, false);
                    assert!(line.width() <= width, "{width}, {key}: {text}");
                }
            }
            app.press(KeyCode::Esc);
            app.press(KeyCode::Esc);
        }
    }

    #[test]
    fn wraps_the_causes_of_stutter() {
        let mut app = app(&Simulation::default().run(&story("mixed")));
        app.size = (80, 200);
        let lines = app.view(true).draw();
        let lines: Vec<_> = lines.iter().map(|line| line.render(400, false)).collect();
        let start = lines.iter().position(|line| line.starts_with("  Stutter "));
        let causes = lines[start.unwrap()..].iter();
        let causes: Vec<_> = causes.take_while(|line| !line.is_empty()).collect();
        assert!(causes.len() > 3, "{causes:#?}");
        assert!(
            causes.iter().all(|line| text::width(line) <= 80),
            "{causes:#?}"
        );
    }

    #[test]
    fn walks_over_frames_shown_at_the_same_time() {
        let mut app = app(&Simulation::default().run(&story("smooth")));
        for i in [50, 51, 70] {
            app.session.frames[i + 1].shown = app.session.frames[i].shown;
        }
        app.select(app.session.frames[40]);
        app.zoomed = true;
        let index = |app: &App| {
            let frame = app.selection.unwrap().frame;
            app.session.index_of(&frame).unwrap()
        };
        for expected in 41..80 {
            app.press(KeyCode::Right);
            assert_eq!(index(&app), expected);
        }
        for expected in (40..79).rev() {
            app.press(KeyCode::Left);
            assert_eq!(index(&app), expected);
        }
    }

    #[test]
    fn zooms_from_the_session_to_single_frames_and_back() {
        let mut app = app(&Simulation::default().run(&story("mixed")));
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
                let title = "  Steps of a key press, ms";
                assert!(lines.iter().any(|l| l.starts_with(title)), "{lines:#?}");
                let of = format!("the slowest of {count} in this column");
                assert_eq!(
                    lines.iter().any(|l| l.contains(&of)),
                    count > 1,
                    "{lines:#?}"
                );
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
                .find(|l| l.starts_with("   xrun risk │"))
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

        // The whole chart of the single frames moves with the selection, also with several frames in a
        // refresh (tearing), and with an uneven time between them (VRR).
        let rows = |app: &App| -> (usize, Vec<Vec<char>>) {
            let lines = app.view(true).draw();
            let lines: Vec<_> = lines.iter().map(|line| line.render(100, false)).collect();
            let at = lines.iter().position(|line| line.contains('▼')).unwrap();
            let cursor = lines[at].chars().position(|c| c == '▼').unwrap();
            let is_row = |line: &&String| line.contains(['┤', '│']);
            let rows = lines[at + 1..at + 14].iter().filter(is_row);
            let rows = rows.map(|line| line.chars().chain([' '; 100]).skip(14).take(60).collect());
            (cursor - 14, rows.collect())
        };
        let original = app.session.frames.clone();
        let earlier = (app.selection, app.zoomed, app.zoom);
        for (number, times) in [
            &[5555][..],
            &[990, 1070, 910, 1010],
            &[180, 2900],
            &[5900, 7300, 6100, 9000],
        ]
        .into_iter()
        .enumerate()
        {
            let mut shown = original[0].shown;
            app.session.frames = original.iter().copied().collect();
            for (i, frame) in app.session.frames.iter_mut().enumerate() {
                // Now and then, a frame is late.
                let late = if i % 23 == 0 { 3 * 5555 } else { 0 };
                shown += times[i % times.len()] + late;
                (frame.shown, frame.refresh_us) = (shown, 5555);
                frame.torn = Some(number > 0);
            }
            app.select(app.session.frames[2000]);
            (app.zoomed, app.zoom) = (true, Zoom::default());
            let mut distances = 0;
            for _ in 0..60 {
                let before = app.selection.unwrap().frame.shown;
                let (cursor, old) = rows(&app);
                app.press(KeyCode::Right);
                let after = app.selection.unwrap().frame.shown;
                let by = (((after - before) as f64 / 5555.).round() as usize).max(1);
                distances += by;
                let (same_cursor, new) = rows(&app);
                assert_eq!(cursor, same_cursor);
                for (old, new) in old.iter().zip(&new) {
                    for i in (0..60 - by).filter(|i| *i != cursor && i + by != cursor) {
                        assert_eq!(
                            old[i + by],
                            new[i],
                            "{times:?} column {i}\n{old:?}\n{new:?}"
                        );
                    }
                }
                app.press(KeyCode::Left);
                assert_eq!(rows(&app).1, old);
                app.press(KeyCode::Right);
            }
            assert!(distances > 60, "some frames are late");
        }
        app.session.frames = original;
        (app.selection, app.zoomed, app.zoom) = earlier;

        // Without the old frames, a second is the end.
        app.session.frames.clear();
        for _ in 0..20 {
            app.press(KeyCode::Char('+'));
        }
        assert_eq!(level(&app), (1, 0));
    }
}
