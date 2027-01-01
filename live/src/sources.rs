//! Threads which send the lines of each source.

use std::collections::{HashMap, VecDeque};
use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::Event;
use crate::input::{
    self, BassWrites, Clocks, Game, Input, MonitorGpu, SoundBuffer, Suspect, SuspectsLine, System,
    VideoMemory,
};

/// Starts `niri msg`, which prints a line per second. Its errors come as lines too.
///
/// When niri runs as another user, only that user can open its socket, so sudo asks for a password.
fn start_niri() -> io::Result<Child> {
    let mut command = if std::env::var_os("NIRI_SOCKET").is_some() {
        let mut command = Command::new("sh");
        command.args(["-c", "exec niri msg --json render-times 2>&1"]);
        command
    } else {
        let user = other_niri().ok_or_else(|| {
            io::Error::new(io::ErrorKind::NotFound, "no niri runs on this computer")
        })?;
        eprintln!(
            "niri runs as another user (uid {user}). sudo can ask for your password, to read its frames."
        );
        let script = r#"for NIRI_SOCKET in "/run/user/$1"/niri.*.sock; do
            export NIRI_SOCKET
            exec "$2" msg --json render-times 2>&1
        done"#;
        let mut command = Command::new("sudo");
        command.args(["-u", &format!("#{user}"), "sh", "-c", script, "sh"]);
        command.arg(user.to_string()).arg(find_niri());
        command
    };
    command.stdin(Stdio::null()).stdout(Stdio::piped()).spawn()
}

/// Sends the lines of niri. If there is none, or if it does not tell about its frames, follows the game
/// itself: the panel then takes the frames from osu!'s log.
pub fn follow_frames(child: Arc<Mutex<Option<Child>>>, events: Sender<Event>) {
    thread::spawn(move || {
        let mut good = false;
        if let Ok(mut niri) = start_niri() {
            let output = niri.stdout.take().expect("stdout is a pipe");
            *child.lock().unwrap() = Some(niri);
            for line in BufReader::new(output).split(b'\n') {
                let Ok(line) = line else { break };
                let line = String::from_utf8_lossy(&line).into_owned();
                if !good {
                    match input::parse(&line) {
                        Ok(Some(Input::Niri(outputs))) if outputs.is_empty() => continue,
                        Ok(Some(Input::Niri(outputs))) => {
                            good = outputs.values().any(|output| output.monotonic_us > 0);
                            if !good {
                                break;
                            }
                        }
                        // Such as an error, as other versions of niri do not know the command.
                        _ => {
                            eprintln!("{line}");
                            continue;
                        }
                    }
                }
                if events.send(Event::Line(line)).is_err() {
                    return;
                }
            }
            if !good && let Some(mut niri) = child.lock().unwrap().take() {
                let _ = niri.kill();
                let _ = niri.wait();
            }
        }
        if good {
            let _ = events.send(Event::End);
        } else {
            follow_game(&events);
        }
    });
}

fn follow_game(events: &Sender<Event>) {
    let variable = |name| std::env::var(name).unwrap_or_default();
    // Such as ubuntu:GNOME.
    let desktop = variable("XDG_CURRENT_DESKTOP");
    let desktop = desktop.rsplit(':').next().unwrap_or_default().to_owned();
    let x11 = variable("WAYLAND_DISPLAY").is_empty() && !variable("DISPLAY").is_empty();
    let mut last = None;
    let mut pid = None;
    loop {
        pid = pid.filter(|pid| is_osu(*pid)).or_else(find_osu);
        let stable = pid.is_some_and(|pid| game_of(Path::new("/proc"), pid) == Some(Osu::Stable));
        // Without the game, one line is enough.
        if pid.is_some() || last != Some(pid) {
            let now = SystemTime::now().duration_since(UNIX_EPOCH);
            let game = Game {
                monotonic_us: monotonic_us(),
                unix_us: now.map_or(0, |now| now.as_micros() as u64),
                pid,
                stable,
                desktop: desktop.clone(),
                x11,
            };
            if events.send(Event::Line(game.to_line())).is_err() {
                return;
            }
        }
        last = Some(pid);
        thread::sleep(Duration::from_secs(if pid.is_some() { 1 } else { 2 }));
    }
}

/// Sends the lines of a recording. A frame log alone gets the line which tells that there is no niri.
pub fn read_recording(recording: File, events: Sender<Event>) {
    let mut recording = BufReader::new(recording);
    let mut lines = Vec::new();
    for line in recording.by_ref().lines().take(50) {
        let Ok(line) = line else { break };
        lines.push(line);
    }
    let of_log =
        |line: &String| line.starts_with("{\"version\":") || line.starts_with("{\"time\":");
    if lines.iter().all(of_log)
        && let Some(game) = lines.first().and_then(|line| Game::from_header(line))
    {
        lines.insert(0, game.to_line());
    }
    let mut start = lines.join("\n");
    start.push('\n');
    read_lines(io::Cursor::new(start).chain(recording), events);
}

/// The user of a running niri.
fn other_niri() -> Option<u32> {
    let mut processes = fs::read_dir("/proc").ok()?.flatten();
    processes.find_map(|entry| {
        let is_niri = read(&entry.path().join("comm")).as_deref() == Some("niri");
        is_niri
            .then(|| entry.metadata().ok())?
            .map(|data| data.uid())
    })
}

/// sudo can have another PATH.
fn find_niri() -> PathBuf {
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&path)
        .map(|dir| dir.join("niri"))
        .find(|niri| niri.is_file())
        .unwrap_or_else(|| "niri".into())
}

/// Sends the lines of niri, or of a recording.
pub fn read_lines(source: impl Read + Send + 'static, events: Sender<Event>) {
    thread::spawn(move || {
        for line in BufReader::new(source).split(b'\n') {
            let Ok(line) = line else { break };
            let line = String::from_utf8_lossy(&line).into_owned();
            if events.send(Event::Line(line)).is_err() {
                return;
            }
        }
        let _ = events.send(Event::End);
    });
}

/// Follows osu!'s frame log, also when osu! starts again and truncates it.
pub fn follow_osu(path: PathBuf, events: Sender<Event>) {
    thread::spawn(move || {
        let mut position = None;
        loop {
            if let Ok(lines) = read_new(&path, &mut position) {
                for line in lines {
                    if events.send(Event::Line(line)).is_err() {
                        return;
                    }
                }
            }
            thread::sleep(Duration::from_secs(1));
        }
    });
}

/// The complete lines after `position`. The first time, only the ones of the last seconds, and none if
/// osu! does not write the file now: it can be from a session before, and this osu! may not write one.
fn read_new(path: &Path, position: &mut Option<(u64, Vec<u8>)>) -> io::Result<Vec<String>> {
    const RECENT: u64 = 200_000;
    // osu! writes a line about every second.
    const OLD: Duration = Duration::from_secs(5);
    let mut file = File::open(path)?;
    let metadata = file.metadata()?;
    let len = metadata.len();
    // A new log can be as long as the old one was, but its first line has another time.
    let mut head = Vec::new();
    file.by_ref().take(100).read_to_end(&mut head)?;
    if position.is_none() && metadata.modified()?.elapsed().is_ok_and(|age| age > OLD) {
        *position = Some((len, head));
        return Ok(Vec::new());
    }
    let mut in_line = false;
    let start = match position {
        Some((position, old)) if *position <= len && head.starts_with(old) => *position,
        Some(_) => 0,
        None => {
            in_line = len > RECENT;
            len.saturating_sub(RECENT)
        }
    };
    file.seek(SeekFrom::Start(start))?;
    let mut reader = BufReader::new(file);
    let mut position_now = start;
    let mut lines = Vec::new();
    loop {
        let mut line = Vec::new();
        let read = reader.read_until(b'\n', &mut line)?;
        if line.last() != Some(&b'\n') {
            break;
        }
        position_now += read as u64;
        if !std::mem::take(&mut in_line) {
            lines.push(String::from_utf8_lossy(&line).trim_end().to_owned());
        }
    }
    *position = Some((position_now, head));
    Ok(lines)
}

/// Samples the clocks about once per second while the game has the focus, and only its sound card while
/// it does not. The time shifts by a few milliseconds, so that the samples do not all come at the same
/// time after a frame.
pub fn sample_clocks(focused: Arc<AtomicBool>, events: Sender<Event>) {
    thread::spawn(move || {
        let mut gpus = Gpus::new(Path::new("/sys/class/drm"));
        let mut pid = None;
        let mut sound = SoundProbe::default();
        let mut bass = BassProbe::default();
        let mut background = true;
        // The game whose system was told, and how often its driver was looked for.
        let (mut told, mut looked) = (None, 0);
        for shift in (0..8).cycle() {
            let next = Instant::now() + Duration::from_millis(1000 + 3 * shift);
            while Instant::now() < next {
                thread::sleep(sound.pause());
                sound.watch();
            }
            let was_background = background;
            background = !focused.load(Ordering::Relaxed);
            // What was left before belongs to the other one.
            if background != was_background {
                sound = SoundProbe::default();
            }
            pid = pid.filter(|pid| is_osu(*pid));
            // Looking for the game costs more, so not all the time while it does not run.
            if background && pid.is_none() {
                sound = SoundProbe::default();
                continue;
            }
            pid = pid.or_else(find_osu);
            if let Some(game) = pid.filter(|_| pid != told) {
                let system = read_system(Path::new("/"), game);
                looked += 1;
                // The game loads Mesa a moment after it starts. Not every driver is Mesa.
                if system.mesa.is_some() || looked >= 15 {
                    (told, looked) = (pid, 0);
                    if events.send(Event::Line(system.to_line())).is_err() {
                        return;
                    }
                }
            }
            let mut sound = sound.sample(Path::new("/proc/asound"), |card, device, thread| {
                pid.is_some_and(|pid| plays_on(pid, card, device, thread))
            });
            // The sound server has a buffer of its own.
            let own = sound.as_mut().filter(|sound| !sound.shared);
            if let Some((sound, path)) = own.zip(BassProbe::path()) {
                sound.bass = bass.sample(&path, sound);
            } else {
                bass = BassProbe::default();
            }
            let clocks = if background {
                let video_memory = gpus.used().0.and_then(video_memory);
                if sound.is_none() && video_memory.is_none() {
                    continue;
                }
                Clocks {
                    monotonic_us: monotonic_us(),
                    background,
                    sound,
                    video_memory,
                    ..Clocks::default()
                }
            } else {
                gpus.follow(Path::new("/proc"), pid);
                Clocks {
                    sound,
                    ..read_clocks(pid, &gpus)
                }
            };
            let line = clocks.to_line();
            if events.send(Event::Line(line)).is_err() {
                return;
            }
        }
    });
}

/// Tells the search for suspects what the game does.
pub enum Watch {
    Focused(bool),
    /// A frame shown at this time was late, because a thread of the game waited for a CPU.
    Waited(u64),
}

/// How long each thread ran so far, in nanoseconds, in how many turns, and its process.
type Turns = HashMap<u32, (u64, u64, u32)>;

/// Finds what had long turns on a CPU around the time of late frames. The kernel only counts the turns,
/// so this can name something that was not on the CPU which the game waited for.
///
/// It reads the counters of all threads, which takes a while, so only when there is a reason.
pub fn find_suspects(watched: Receiver<Watch>, events: Sender<Event>) {
    const PAUSE: Duration = Duration::from_secs(10);
    const LONGEST: u64 = 60_000_000;
    thread::spawn(move || {
        // SAFETY: it only changes the priority of this thread.
        unsafe { libc::setpriority(libc::PRIO_PROCESS, 0, 19) };
        let proc = Path::new("/proc");
        let mut readings: VecDeque<(u64, Turns)> = VecDeque::new();
        // After the first late frame, there can be more, which need a reading from shortly before.
        let mut armed = false;
        loop {
            let watch = if armed {
                watched.recv_timeout(PAUSE)
            } else {
                watched.recv().map_err(|_| RecvTimeoutError::Disconnected)
            };
            let waited = match watch {
                Ok(Watch::Focused(focused)) => {
                    armed = false;
                    readings.clear();
                    if !focused {
                        continue;
                    }
                    None
                }
                Ok(Watch::Waited(time)) => {
                    armed = true;
                    Some(time)
                }
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => return,
            };
            let now = (monotonic_us(), read_turns(proc));
            let before = waited.and_then(|waited| {
                let mut before = readings.iter().rev();
                before.find(|(time, _)| *time < waited && now.0 - time < LONGEST)
            });
            if let Some((_, before)) = before {
                let suspects = suspects(proc, before, &now.1);
                let line = serde_json::to_string(&SuspectsLine { suspects }).unwrap_or_default();
                if events.send(Event::Line(line)).is_err() {
                    return;
                }
            }
            readings.push_back(now);
            if readings.len() > 3 {
                readings.pop_front();
            }
        }
    });
}

/// Without the threads of the game and of this program.
fn read_turns(proc: &Path) -> Turns {
    let number = |entry: fs::DirEntry| entry.file_name().to_str()?.parse::<u32>().ok();
    let list = |path: PathBuf| fs::read_dir(path).into_iter().flatten().flatten();
    let mut turns = Turns::new();
    for pid in list(proc.to_owned()).filter_map(number) {
        let process = proc.join(pid.to_string());
        if pid == std::process::id() || game_of(proc, pid).is_some() {
            continue;
        }
        for thread in list(process.join("task")).filter_map(number) {
            let stat = read(&process.join(format!("task/{thread}/schedstat")));
            let numbers = stat.map(|stat| {
                let numbers = stat.split(' ').filter_map(|number| number.parse().ok());
                numbers.collect::<Vec<u64>>()
            });
            if let Some([ran, _, count]) = numbers.as_deref() {
                turns.insert(thread, (*ran, *count, pid));
            }
        }
    }
    turns
}

/// The two with the longest turns between two readings.
fn suspects(proc: &Path, before: &Turns, now: &Turns) -> Vec<Suspect> {
    const LONG: u64 = 300;
    let mut long: Vec<(u64, u32)> = now
        .iter()
        .filter_map(|(thread, (ran, count, pid))| {
            let (ran_before, count_before, _) = before.get(thread)?;
            let ns = ran
                .saturating_sub(*ran_before)
                .checked_div(count.saturating_sub(*count_before))?;
            (ns / 1000 >= LONG).then_some((ns / 1000, *pid))
        })
        .collect();
    long.sort_unstable_by(|a, b| b.cmp(a));
    let mut suspects: Vec<Suspect> = Vec::new();
    for (turn_us, pid) in long {
        let process = proc.join(pid.to_string());
        let Some(name) = read(&process.join("comm")) else {
            continue;
        };
        // Workers of the kernel tell what they worked for last: kworker/u29:1-rtw_tx_wq.
        let work = name.strip_prefix("kworker/").and_then(|worker| {
            let (_, work) = worker.split_once(['-', '+'])?;
            Some(work.to_owned())
        });
        let suspect = Suspect {
            name: work.unwrap_or(name),
            kernel: read(&process.join("cmdline")).is_some_and(|command| command.is_empty()),
            turn_us,
        };
        if suspects.iter().all(|other| other.name != suspect.name) {
            suspects.push(suspect);
        }
        if suspects.len() == 2 {
            break;
        }
    }
    suspects
}

/// Runs the checks of the doctor. They take a while, so not while the game has the focus.
/// `Event::Checked` comes after their result, also if there is none.
pub fn run_doctor(events: Sender<Event>) {
    let Some(doctor) = std::env::var_os("OSU_PERF_DOCTOR") else {
        let _ = events.send(Event::Checked);
        return;
    };
    thread::spawn(move || {
        let output = Command::new(doctor)
            .arg("--json")
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output();
        if let Ok(output) = output {
            let line = String::from_utf8_lossy(&output.stdout).trim().to_owned();
            let _ = events.send(Event::Line(line));
        }
        let _ = events.send(Event::Checked);
    });
}

fn read_system(root: &Path, pid: u32) -> System {
    let read = |path: &str| read(&root.join(path));
    let options = read("proc/cmdline").unwrap_or_default();
    let options = options.split_whitespace().filter(|option| {
        ["amdgpu.", "nvidia", "preempt="]
            .iter()
            .any(|start| option.starts_with(start))
    });
    let maps = read(&format!("proc/{pid}/maps")).unwrap_or_default();
    // Since Mesa 24.2, such as libgallium-26.1.0.so.
    let mesa = maps.split_once("/libgallium-");
    let mesa = mesa.and_then(|(_, rest)| rest.split_once(".so"));
    System {
        kernel: read("proc/sys/kernel/osrelease"),
        kernel_options: options.map(str::to_owned).collect(),
        mesa: mesa.map(|(version, _)| version.to_owned()),
        nvidia: read("sys/module/nvidia/version"),
    }
}

fn read_clocks(pid: Option<u32>, gpus: &Gpus) -> Clocks {
    let (gpu, monitor) = gpus.used();
    let cpus = pid.map(game_cpus).unwrap_or_default();
    let cpufreq = |cpu: u32, file: &str| {
        read(Path::new(&format!(
            "/sys/devices/system/cpu/cpu{cpu}/cpufreq/{file}"
        )))
    };
    let mhz: Vec<u32> = cpus
        .iter()
        .filter_map(|cpu| cpufreq(*cpu, "scaling_cur_freq")?.parse::<u32>().ok())
        .map(|khz| khz / 1000)
        .collect();
    let any = cpus.first().copied().unwrap_or(0);
    let mhz_now = gpu.and_then(gpu_mhz);
    let gpu_level = gpu.and_then(|gpu| read(&gpu.join("device/power_dpm_force_performance_level")));
    Clocks {
        monotonic_us: monotonic_us(),
        background: false,
        cpu_mhz: (!mhz.is_empty()).then(|| mhz.iter().sum::<u32>() / mhz.len() as u32),
        cpu_driver: cpufreq(any, "scaling_driver"),
        governor: cpufreq(any, "scaling_governor"),
        energy_preference: cpufreq(any, "energy_performance_preference"),
        gpu_mhz: mhz_now.filter(|mhz| *mhz > 0),
        gpu_asleep: mhz_now.filter(|_| gpu_level.is_some()).map(|mhz| mhz == 0),
        gpu_device: gpu.and_then(pci_name),
        gpu_memory_mhz: gpu.and_then(gpu_memory_mhz),
        video_memory: gpu.and_then(video_memory),
        cpu_temperature: cpu_temperature(Path::new("/sys/class/hwmon")),
        on_battery: on_battery(Path::new("/sys/class/power_supply")),
        gpu_temperature: gpu.and_then(gpu_temperature),
        gpu_level,
        monitor_gpu: monitor.map(|gpu| MonitorGpu {
            device: pci_name(gpu),
            mhz: gpu_mhz(gpu),
            temperature: gpu_temperature(gpu),
        }),
        click_delay_ms: pid.and_then(click_delay),
        sound: None,
    }
}

/// Follows the sound card which plays.
#[derive(Default)]
struct SoundProbe {
    playing: Option<Playing>,
    /// How often the sound started again since the last sample.
    cuts: u32,
    /// The least that was left since then.
    left: Option<i64>,
    /// What was left each time it looked, times how long it waited before, and these times together.
    looks: (f32, f32),
    /// The same for what is on its way over USB.
    over_usb: f32,
    last_cut: Option<Instant>,
}

/// A device which plays, or is about to.
struct Playing {
    sound: SoundBuffer,
    status: PathBuf,
    /// When the sound started, or when it stopped if it does not run.
    started: String,
    state: String,
    usb: bool,
}

impl SoundProbe {
    /// None the first time, as the kernel tells the least that was left since the last time someone
    /// asked. `is_game` gets a card, a device and the thread which opened it.
    fn sample(
        &mut self,
        root: &Path,
        is_game: impl Fn(u32, u32, u32) -> bool,
    ) -> Option<SoundBuffer> {
        self.watch();
        let mut playing = playing_devices(root, is_game);
        // After the sound cut out, osu! prepares the card before it plays again. When the sound server
        // prepares one, it has nothing to play.
        let same = |now: &Playing| {
            let last = self.playing.as_ref();
            last.is_some_and(|last| last.status == now.status)
        };
        playing.retain(|now| now.state != "PREPARED" || same(now) && !now.sound.shared);
        // Without an own card, osu! plays through the sound server.
        playing.sort_by_key(|now| (now.sound.shared, now.sound.card, now.sound.device));
        let Some(mut now) = playing.into_iter().next() else {
            *self = SoundProbe::default();
            return None;
        };
        if !same(&now) {
            *self = SoundProbe {
                playing: Some(now),
                ..SoundProbe::default()
            };
            return None;
        }
        if let Some(last) = &self.playing {
            now.started.clone_from(&last.started);
        }
        let mut sound = now.sound.clone();
        sound.cuts = std::mem::take(&mut self.cuts);
        sound.left = self.left.take().unwrap_or(sound.buffer.into());
        let (sum, weight) = std::mem::take(&mut self.looks);
        let over_usb = std::mem::take(&mut self.over_usb);
        let average = |sum: f32| (weight > 0.).then(|| (sum / weight * 10.).round() / 10.);
        sound.average = average(sum);
        sound.over_usb = average(over_usb).filter(|_| now.usb);
        self.playing = Some(now);
        Some(sound)
    }

    /// How long to wait until the next `watch`. A single cut is always found, but those which follow
    /// each other quickly only if it looks often.
    fn pause(&self) -> Duration {
        let crackles = self
            .last_cut
            .is_some_and(|cut| cut.elapsed() < Duration::from_secs(1));
        Duration::from_millis(if crackles { 2 } else { 50 })
    }

    /// Counts when the sound started again.
    fn watch(&mut self) {
        let weight = self.pause().as_secs_f32();
        let Some(playing) = &mut self.playing else {
            return;
        };
        let Some(status) = read(&playing.status) else {
            return;
        };
        // After a cut, the time is first the one of the stop. The cut counts when it plays again.
        if field(&status, "state").as_deref() != Some("RUNNING") {
            return;
        }
        if let Some(started) = field(&status, "trigger_time")
            && started != playing.started
        {
            self.cuts += 1;
            self.last_cut = Some(Instant::now());
            playing.started = started;
        }
        let left = |name: &str| {
            let free = field(&status, name)?.parse::<i64>().ok()?;
            Some(i64::from(playing.sound.buffer) - free)
        };
        if let Some(now) = left("avail") {
            self.looks.0 += now.max(0) as f32 * weight;
            self.looks.1 += weight;
            // The delay is what is left in the buffer and what is on its way.
            let delay = field(&status, "delay").and_then(|delay| delay.parse::<i64>().ok());
            self.over_usb += delay.map_or(0, |delay| (delay - now).max(0)) as f32 * weight;
        }
        if let Some(left) = left("avail_max") {
            self.left = Some(self.left.map_or(left, |least| least.min(left)));
        }
    }
}

/// Reads what alsaforce writes with ALSAFORCE_TIMES: `struct times` in nix/alsaforce/times.patch.
#[derive(Default)]
struct BassProbe {
    /// The process, and how many of its writes are known.
    seen: Option<(u32, u64)>,
}

#[derive(Clone, Copy)]
struct Write {
    start: u64,
    took: u32,
    cpu: u32,
    room: u32,
}

impl BassProbe {
    const HEAD: usize = 64;
    const ENTRY: usize = 24;

    fn path() -> Option<PathBuf> {
        let given = std::env::var_os("ALSAFORCE_TIMES").map(PathBuf::from);
        let runtime =
            || Some(Path::new(&std::env::var_os("XDG_RUNTIME_DIR")?).join("osu-perf-sound-times"));
        given.or_else(runtime)
    }

    /// The writes since the last call. None the first time.
    fn sample(&mut self, path: &Path, sound: &SoundBuffer) -> Option<BassWrites> {
        let bytes = fs::read(path).ok()?;
        let u32_at = |at: usize| Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?));
        let u64_at = |at: usize| Some(u64::from_le_bytes(bytes.get(at..at + 8)?.try_into().ok()?));
        let count = u64::from(u32_at(16)?);
        if !bytes.starts_with(b"alsatime") || u32_at(8)? != 1 || u32_at(20)? as usize != Self::ENTRY
        {
            return None;
        }
        let (pid, written) = (u32_at(12)?, u64_at(24)?);
        let (last, seen) = self.seen.replace((pid, written))?;
        if last != pid || seen > written {
            return None;
        }
        // The oldest ones can be overwritten while this reads. One more tells about the pause before.
        let first = seen
            .saturating_sub(1)
            .max(written.saturating_sub(count * 3 / 4));
        let entries = (first..written).map(|i| {
            let at = Self::HEAD + (i % count) as usize * Self::ENTRY;
            Some(Write {
                start: u64_at(at)?,
                took: u32_at(at + 8)?,
                cpu: u32_at(at + 12)?,
                room: u32_at(at + 16)?,
            })
        });
        worst_write(&entries.collect::<Option<Vec<_>>>()?, sound)
    }
}

fn worst_write(writes: &[Write], sound: &SoundBuffer) -> Option<BassWrites> {
    let ms = |ns: u64| ns as f32 / 1e6;
    let period = sound.ms(sound.period.into());
    let all = writes.windows(2).map(|pair| {
        let (before, write) = (pair[0], pair[1]);
        let late = if write.room >= sound.buffer {
            // The sound cut out, so the buffer does not tell how late it was.
            let ended = before.start + u64::from(before.took);
            ms(write.start.saturating_sub(ended)) - period
        } else {
            sound.ms(write.room.into()) - period
        };
        BassWrites {
            usual: 0.,
            late: late.max(0.),
            mixed: ms(write.took.into()),
            on_cpu: ms(write.cpu.into()),
            to_card: None,
        }
    });
    let all: Vec<_> = all.collect();
    let usual = all.iter().map(|write| write.mixed).sum::<f32>() / all.len() as f32;
    let took = |write: &BassWrites| write.late + write.mixed;
    let worst = all.into_iter().max_by(|a, b| took(a).total_cmp(&took(b)))?;
    Some(BassWrites {
        usual,
        to_card: to_card(writes, sound),
        ..worst
    })
}

/// A sound can start at any time between two writes. The next one takes it, and what is in the buffer
/// then plays first.
fn to_card(writes: &[Write], sound: &SoundBuffer) -> Option<f32> {
    let (mut sum, mut time) = (0., 0.);
    for pair in writes.windows(2) {
        // After a cut, the buffer does not tell when it plays again.
        if pair[1].room >= sound.buffer {
            continue;
        }
        let gap = pair[1].start.saturating_sub(pair[0].start) as f64 / 1e6;
        let left = f64::from(sound.ms(i64::from(sound.buffer - pair[1].room)));
        sum += gap * (gap / 2. + left);
        time += gap;
    }
    (time > 0.).then(|| (sum / time) as f32)
}

fn field(text: &str, name: &str) -> Option<String> {
    text.lines().find_map(|line| {
        let (field, value) = line.split_once(':')?;
        (field.trim() == name).then(|| value.trim().to_owned())
    })
}

fn playing_devices(root: &Path, is_game: impl Fn(u32, u32, u32) -> bool) -> Vec<Playing> {
    // There are also links to the cards, with their names.
    let numbered = |dir: &Path, before: &str, after: &str| -> Vec<(u32, PathBuf)> {
        let entries = fs::read_dir(dir).into_iter().flatten().flatten();
        entries
            .filter_map(|entry| {
                let name = entry.file_name().into_string().ok()?;
                let number = name.strip_prefix(before)?.strip_suffix(after)?;
                Some((number.parse().ok()?, entry.path()))
            })
            .collect()
    };
    let number = |text: &str, name: &str| -> Option<u32> {
        field(text, name)?.split(' ').next()?.parse().ok()
    };
    let mut playing = Vec::new();
    for (card, path) in numbered(root, "card", "") {
        for (device, path) in numbered(&path, "pcm", "p") {
            for (_, path) in numbered(&path, "sub", "") {
                let device = || {
                    let status = read(&path.join("status"))?;
                    let params = read(&path.join("hw_params"))?;
                    let state = field(&status, "state")?;
                    if !matches!(&state[..], "RUNNING" | "XRUN" | "PREPARED") {
                        return None;
                    }
                    let thread = number(&status, "owner_pid").unwrap_or(0);
                    let sound = SoundBuffer {
                        card,
                        device,
                        shared: !is_game(card, device, thread),
                        rate: number(&params, "rate")?,
                        period: number(&params, "period_size")?,
                        buffer: number(&params, "buffer_size")?,
                        reads_ahead: reads_ahead(Path::new(&format!(
                            "/sys/class/sound/card{card}/device"
                        ))),
                        tells_when_dry: tells_when_dry(&root.join(format!("card{card}")), device),
                        ..SoundBuffer::default()
                    };
                    Some(Playing {
                        sound,
                        status: path.join("status"),
                        started: field(&status, "trigger_time")?,
                        state,
                        usb: is_usb(&root.join(format!("card{card}"))),
                    })
                };
                playing.extend(device());
            }
        }
    }
    playing
}

/// How many samples the card reads before it plays them, or 0 if that is unknown. The controllers with
/// AZX_DCAPS_PRESET_AMD_SB in the kernel (sound/hda/controllers/intel.c, AMD_FIFO_SIZE). The kernel calls
/// that a workaround. One such card crackled with 32 samples left after each period, and not with 48.
fn reads_ahead(device: &Path) -> u32 {
    let id = |name: &str| read(&device.join(name)).unwrap_or_default();
    let amd = id("vendor").trim() == "0x1022";
    if amd && matches!(id("device").trim(), "0x1457" | "0x1487" | "0x15e3") {
        32
    } else {
        0
    }
}

fn is_usb(card: &Path) -> bool {
    card.join("usbid").exists()
}

/// Whether the driver stops the sound each time that the card gets nothing to play. The one for USB does
/// when no packet is on its way (snd_complete_urb in sound/usb/endpoint.c), but not with implicit feedback.
fn tells_when_dry(card: &Path, device: u32) -> bool {
    let stream = read(&card.join(format!("stream{device}"))).unwrap_or_default();
    is_usb(card) && !stream.contains("Implicit Feedback Mode: Yes")
}

/// Whether the process has this sound card open.
fn plays_on(pid: u32, card: u32, device: u32, thread: u32) -> bool {
    if Path::new(&format!("/proc/{pid}/task/{thread}")).exists() {
        return true;
    }
    let file = PathBuf::from(format!("/dev/snd/pcmC{card}D{device}p"));
    let files = fs::read_dir(format!("/proc/{pid}/fd"))
        .into_iter()
        .flatten();
    files
        .flatten()
        .any(|entry| fs::read_link(entry.path()).is_ok_and(|link| link == file))
}

/// Whether the computer runs from its battery, if it has one.
fn on_battery(supplies: &Path) -> Option<bool> {
    let mut found = None;
    for supply in fs::read_dir(supplies).ok()?.flatten() {
        let file = |name: &str| read(&supply.path().join(name));
        // The batteries of mice and headsets have the scope "Device".
        if file("type").as_deref() == Some("Battery") && file("scope").as_deref() != Some("Device")
        {
            let discharging = file("status").as_deref() == Some("Discharging");
            found = Some(found == Some(true) || discharging);
        }
    }
    found
}

fn cpu_temperature(monitors: &Path) -> Option<u32> {
    let is_cpu = |name: &str| matches!(name, "k10temp" | "zenpower" | "coretemp");
    temperature_in(monitors, is_cpu)
}

/// The first temperature, which is the one of the whole chip, of the first such monitor, in °C.
fn temperature_in(monitors: &Path, wanted: impl Fn(&str) -> bool) -> Option<u32> {
    let monitors = fs::read_dir(monitors).ok()?.flatten();
    monitors
        .filter(|monitor| read(&monitor.path().join("name")).is_some_and(|name| wanted(&name)))
        .find_map(|monitor| {
            read(&monitor.path().join("temp1_input"))?
                .parse::<u32>()
                .ok()
        })
        .map(|millidegrees| millidegrees / 1000)
}

fn monotonic_us() -> u64 {
    let mut time = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: clock_gettime only writes the struct.
    unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut time) };
    time.tv_sec as u64 * 1_000_000 + time.tv_nsec as u64 / 1000
}

fn read(path: &Path) -> Option<String> {
    let text = fs::read_to_string(path).ok()?;
    Some(text.trim().to_owned())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Osu {
    Stable,
    Lazer,
}

/// The doctor does the same (`game_of`).
fn game_of(proc: &Path, pid: u32) -> Option<Osu> {
    let process = proc.join(pid.to_string());
    let name = read(&process.join("comm"))?.to_lowercase();
    let command = fs::read(process.join("cmdline")).unwrap_or_default();
    let command = String::from_utf8_lossy(&command).to_lowercase();
    let mut args = command
        .split('\0')
        .map(|arg| arg.rsplit(['/', '\\']).next().unwrap_or_default());
    let program = args.next().unwrap_or_default();
    let is = |wanted| name == wanted || program == wanted;
    // Wine names the process after the program, and also puts its path first in the arguments.
    if is("osu!.exe") {
        return Some(Osu::Stable);
    }
    // The AppImage, Flatpak and Nix run a program "osu!". The package osu-lazer of the AUR runs
    // `dotnet osu!.dll`.
    let lazer = is("osu!") || program == "dotnet" && args.any(|arg| arg == "osu!.dll");
    lazer.then_some(Osu::Lazer)
}

fn is_osu(pid: u32) -> bool {
    game_of(Path::new("/proc"), pid).is_some()
}

pub fn osu_runs() -> bool {
    find_osu().is_some()
}

fn find_osu() -> Option<u32> {
    find_osu_in(Path::new("/proc"))
}

/// Lazer if both run. A script which starts the game, or its updater, can have the same name, but not
/// as many threads.
fn find_osu_in(proc: &Path) -> Option<u32> {
    let threads =
        |pid: u32| fs::read_dir(proc.join(format!("{pid}/task"))).map_or(0, Iterator::count);
    let processes = fs::read_dir(proc).ok()?.flatten();
    processes
        .filter_map(|entry| entry.file_name().to_str()?.parse().ok())
        .filter_map(|pid| Some((game_of(proc, pid)?, threads(pid), pid)))
        .max()
        .map(|(_, _, pid)| pid)
}

/// The CPUs which ran the Update and Draw threads last. Stable does both on its main thread.
fn game_cpus(pid: u32) -> Vec<u32> {
    let Ok(tasks) = fs::read_dir(format!("/proc/{pid}/task")) else {
        return Vec::new();
    };
    let cpu = |task: &Path| {
        let stat = read(&task.join("stat"))?;
        // The name, in parentheses, can have spaces. The state, field 3, comes after it, and
        // the CPU is field 39.
        let (_, fields) = stat.rsplit_once(") ")?;
        fields.split(' ').nth(36)?.parse().ok()
    };
    let cpus: Vec<u32> = tasks
        .flatten()
        .filter_map(|task| {
            let name = read(&task.path().join("comm"))?;
            let draws = name.starts_with("Update (") || name.starts_with("Draw (");
            draws.then(|| cpu(&task.path()))?
        })
        .collect();
    if cpus.is_empty() {
        return cpu(Path::new(&format!("/proc/{pid}")))
            .into_iter()
            .collect();
    }
    cpus
}

fn click_delay(pid: u32) -> Option<f32> {
    let environment = fs::read(format!("/proc/{pid}/environ")).ok()?;
    environment.split(|byte| *byte == 0).find_map(|variable| {
        let variable = std::str::from_utf8(variable).ok()?;
        let delay = variable.strip_prefix("OSU_FRAMEWORK_KEY_DELAY=")?;
        delay.parse().ok()
    })
}

/// The GPUs which osu! and the monitor use.
struct Gpus {
    cards: Vec<PathBuf>,
    /// The first one is the one to use if the GPU of the game is unknown.
    with_monitor: Vec<PathBuf>,
    game: Option<PathBuf>,
    pid: Option<u32>,
    /// How often to look again. amdgpu can hold up the game for a moment while it is asked, so this
    /// ends as soon as the answer is clear.
    tries: u32,
}

impl Gpus {
    const TRIES: u32 = 10;
    /// Programs also open the GPUs which they do not use, for a short time.
    const CLEAR: u64 = 100_000_000;

    fn new(drm: &Path) -> Self {
        let entries = fs::read_dir(drm).into_iter().flatten().flatten();
        let is_card = |name: &str| {
            let number = name.strip_prefix("card");
            number.is_some_and(|number| number.parse::<u32>().is_ok())
        };
        let cards = entries.filter(|entry| entry.file_name().to_str().is_some_and(is_card));
        Self {
            cards: cards.map(|entry| entry.path()).collect(),
            with_monitor: gpus_with_monitor(drm),
            game: None,
            pid: None,
            tries: 0,
        }
    }

    /// Finds the GPU of the game, if there is more than one.
    fn follow(&mut self, proc: &Path, pid: Option<u32>) {
        if self.pid != pid {
            self.pid = pid;
            self.game = None;
            self.tries = Self::TRIES;
        }
        let Some(pid) = pid.filter(|_| self.tries > 0 && self.cards.len() > 1) else {
            return;
        };
        self.tries -= 1;
        let process = proc.join(pid.to_string());
        if let Some((device, time)) = busiest_gpu(&process) {
            let is_it = |card: &&PathBuf| pci_name(card).as_ref() == Some(&device);
            self.game = self.cards.iter().find(is_it).cloned();
            if time >= Self::CLEAR {
                self.tries = 0;
            }
        } else if uses_nvidia(&process) {
            let is_nvidia = |card: &&PathBuf| {
                read(&card.join("device/vendor")).is_some_and(|vendor| vendor == "0x10de")
            };
            self.game = self.cards.iter().find(is_nvidia).cloned();
        }
    }

    /// The GPU of the game, or the one with the monitor if that is unknown, and the one with the
    /// monitor if it is another one.
    fn used(&self) -> (Option<&Path>, Option<&Path>) {
        let monitor = self.with_monitor.first().map(PathBuf::as_path);
        match self.game.as_deref() {
            // With a monitor on both, it is unknown which one shows the game.
            Some(game) if self.with_monitor.iter().any(|card| card == game) => (Some(game), None),
            Some(game) => (Some(game), monitor),
            // Not the numbers of another GPU for the first seconds.
            None if self.tries > 0 && self.pid.is_some() && self.cards.len() > 1 => (None, None),
            None => (monitor, None),
        }
    }
}

/// The PCI name of the GPU which worked the most for the process, and for how many nanoseconds.
/// See drm-usage-stats.rst in the kernel. NVIDIA's own driver does not tell.
fn busiest_gpu(process: &Path) -> Option<(String, u64)> {
    // The process can have the same client open several times.
    let mut clients: HashMap<(String, String), u64> = HashMap::new();
    for entry in fs::read_dir(process.join("fd")).ok()?.flatten() {
        let is_gpu = fs::read_link(entry.path()).is_ok_and(|file| file.starts_with("/dev/dri"));
        let info = is_gpu.then(|| read(&process.join("fdinfo").join(entry.file_name())));
        let Some(info) = info.flatten() else {
            continue;
        };
        let (mut device, mut client, mut time) = (None, String::new(), 0);
        for line in info.lines() {
            let Some((key, value)) = line.split_once(':') else {
                continue;
            };
            let value = value.trim();
            let number = || value.split(' ').next()?.parse::<u64>().ok();
            if key == "drm-pdev" {
                device = Some(value.to_owned());
            } else if key == "drm-client-id" {
                client = value.to_owned();
            } else if key.starts_with("drm-engine-") && value.ends_with(" ns") {
                time += number().unwrap_or(0);
            } else if key.starts_with("drm-cycles-") {
                // xe has only these, about 50 ns each.
                time += number().unwrap_or(0) * 50;
            }
        }
        if let Some(device) = device {
            clients.insert((device, client), time);
        }
    }
    let mut times: HashMap<String, u64> = HashMap::new();
    for ((device, _), time) in clients {
        *times.entry(device).or_default() += time;
    }
    let used = times.into_iter().filter(|(_, time)| *time > 0);
    used.max_by_key(|(_, time)| *time)
}

/// Whether the process has a GPU open through NVIDIA's own driver.
fn uses_nvidia(process: &Path) -> bool {
    let files = fs::read_dir(process.join("fd")).into_iter().flatten();
    files.flatten().any(|entry| {
        let file = fs::read_link(entry.path()).unwrap_or_default();
        let number = file
            .to_str()
            .and_then(|file| file.strip_prefix("/dev/nvidia"));
        number.is_some_and(|number| number.parse::<u32>().is_ok())
    })
}

/// The cards with a monitor, first those whose clock can be read.
fn gpus_with_monitor(drm: &Path) -> Vec<PathBuf> {
    let entries = fs::read_dir(drm).into_iter().flatten().flatten();
    let cards = entries.filter_map(|entry| {
        let name = entry.file_name().into_string().ok()?;
        let (card, _) = name.split_once('-')?;
        let enabled = read(&entry.path().join("enabled"))? == "enabled";
        // NVIDIA's driver can keep "enabled" without a screen.
        let unplugged =
            read(&entry.path().join("status")).is_some_and(|status| status == "disconnected");
        (enabled && !unplugged).then(|| drm.join(card))
    });
    let mut cards: Vec<_> = cards.collect();
    cards.sort_by_key(|card| gpu_mhz(card).is_none());
    cards
}

fn pci_name(card: &Path) -> Option<String> {
    let device = fs::canonicalize(card.join("device")).ok()?;
    Some(device.file_name()?.to_str()?.to_owned())
}

/// 0 while the GPU sleeps.
fn gpu_mhz(card: &Path) -> Option<u32> {
    // i915 and xe, in MHz.
    for file in [
        "gt/gt0/rps_act_freq_mhz",
        "gt_act_freq_mhz",
        "device/tile0/gt0/freq0/act_freq",
    ] {
        if let Some(mhz) = read(&card.join(file)) {
            return mhz.parse().ok();
        }
    }
    // amdgpu, in Hz.
    let monitors = fs::read_dir(card.join("device/hwmon")).ok()?.flatten();
    let mut clocks = monitors.filter_map(|monitor| read(&monitor.path().join("freq1_input")));
    let hz: u64 = clocks.next()?.parse().ok()?;
    Some((hz / 1_000_000) as u32)
}

fn gpu_temperature(card: &Path) -> Option<u32> {
    temperature_in(&card.join("device/hwmon"), |_| true)
}

/// amdgpu only.
fn gpu_memory_mhz(card: &Path) -> Option<u32> {
    current_level(&read(&card.join("device/pp_dpm_mclk"))?)
}

/// amdgpu only.
fn video_memory(card: &Path) -> Option<VideoMemory> {
    let mib = |file: &str| {
        let bytes: u64 = read(&card.join("device").join(file))?.parse().ok()?;
        u32::try_from(bytes >> 20).ok()
    };
    let (used, total) = (mib("mem_info_vram_used")?, mib("mem_info_vram_total")?);
    (total > 0).then_some(VideoMemory { used, total })
}

/// The clock of the level marked with a star, such as in "1: 1333Mhz *". A clock between the levels
/// has its own line, without a number.
fn current_level(levels: &str) -> Option<u32> {
    let current = levels
        .lines()
        .find_map(|line| line.trim().strip_suffix('*'))?;
    let clock = current.split_whitespace().last()?;
    let mhz = clock
        .to_ascii_lowercase()
        .strip_suffix("mhz")?
        .parse()
        .ok()?;
    (mhz > 0).then_some(mhz)
}

#[cfg(test)]
mod tests {
    #[test]
    fn reads_how_long_bass_took() {
        let dir = std::env::temp_dir().join(format!("osu-perf-bass-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("times");
        let sound = SoundBuffer {
            rate: 48_000,
            period: 64,
            buffer: 192,
            ..SoundBuffer::default()
        };
        let count = 16_u32;
        // Start and length in µs, then on a CPU, and the free samples.
        let write = |writes: &[(u64, u32, u32, u32)]| {
            let mut file = b"alsatime".to_vec();
            for number in [1, 7, count, 24] {
                file.extend(u32::to_le_bytes(number));
            }
            file.extend(u64::to_le_bytes(writes.len() as u64));
            file.resize(64 + 24 * count as usize, 0);
            for (i, (start, took, cpu, room)) in writes.iter().enumerate() {
                let at = 64 + 24 * (i % count as usize);
                file[at..at + 8].copy_from_slice(&(start * 1000).to_le_bytes());
                for (field, value) in [took * 1000, cpu * 1000, *room, 64].iter().enumerate() {
                    let at = at + 8 + field * 4;
                    file[at..at + 4].copy_from_slice(&value.to_le_bytes());
                }
            }
            fs::write(&path, file).unwrap();
        };
        let mut writes = vec![(0, 100, 100, 192), (1333, 100, 100, 64)];
        let mut probe = BassProbe::default();
        assert_eq!(probe.sample(&path, &sound), None);
        write(&writes);
        assert_eq!(probe.sample(&path, &sound), None);
        let mut next = |more: &[(u64, u32, u32, u32)]| {
            writes.extend(more);
            write(&writes);
            let bass = probe.sample(&path, &sound).unwrap();
            [bass.usual, bass.late, bass.mixed, bass.on_cpu].map(|ms| (ms * 100.).round() / 100.)
        };
        // It woke up 24 samples late.
        assert_eq!(
            next(&[(2666, 100, 100, 64), (4500, 100, 90, 88)]),
            [0.1, 0.5, 0.1, 0.09]
        );
        // It mixed for long, but hardly had a CPU.
        assert_eq!(
            next(&[(5333, 100, 100, 64), (6666, 1500, 200, 64)]),
            [0.8, 0., 1.5, 0.2]
        );
        // The sound cut out, first because of the mix, then because of the wait.
        assert_eq!(
            next(&[(9000, 5000, 5000, 64), (14_100, 100, 100, 192)]),
            [2.55, 0., 5., 5.]
        );
        assert_eq!(next(&[(20_000, 100, 100, 192)]), [0.1, 4.47, 0.1, 0.1]);
        // More than the ring holds.
        let many: Vec<_> = (0..40).map(|i| (30_000 + i * 1333, 100, 100, 64)).collect();
        assert_eq!(next(&many), [0.1, 0., 0.1, 0.1]);
    }

    #[test]
    fn measures_the_way_to_the_card() {
        let sound = SoundBuffer {
            rate: 48_000,
            period: 48,
            buffer: 144,
            ..SoundBuffer::default()
        };
        let write = |ms: u64, room: u32| super::Write {
            start: ms * 1_000_000,
            took: 1000,
            cpu: 1000,
            room,
        };
        let even: Vec<_> = (0..10).map(|ms| write(ms, 48)).collect();
        // Half a period, and the buffer without one: the same as the calculated steps.
        assert_eq!(to_card(&even, &sound), Some(2.5));
        // Always two periods at once.
        let slow: Vec<_> = (0..10).map(|i| write(i * 2, 96)).collect();
        assert_eq!(to_card(&slow, &sound), Some(2.));
        assert_eq!(to_card(&[write(0, 48), write(9, 144)], &sound), None);
    }

    #[test]
    fn finds_the_game_of_each_package() {
        let proc = std::env::temp_dir().join(format!("osu-perf-games-{}", std::process::id()));
        let start = |pid: u32, name: &str, command: &str, threads: u32| {
            for thread in 0..threads {
                fs::create_dir_all(proc.join(format!("{pid}/task/{}", pid + thread))).unwrap();
            }
            fs::write(proc.join(format!("{pid}/comm")), format!("{name}\n")).unwrap();
            fs::write(proc.join(format!("{pid}/cmdline")), command).unwrap();
        };
        // The commands are the ones of the real packages.
        for (name, command, wanted) in [
            ("osu!", "osu!\0", Some(Osu::Lazer)),
            ("osu!", "/app/bin/osu!\0", Some(Osu::Lazer)),
            (
                "dotnet",
                "dotnet\0/opt/osu-lazer/osu!.dll\0",
                Some(Osu::Lazer),
            ),
            ("dotnet", "dotnet\0/opt/other/other.dll\0", None),
            ("osu.AppImage", "./osu.AppImage\0", None),
            (
                "osu!.exe",
                "Z:\\home\\n\\osu!.exe\0-go\0",
                Some(Osu::Stable),
            ),
            ("Main", "Z:\\home\\n\\osu!.exe\0\0\0", Some(Osu::Stable)),
            ("bash", "bash\0/usr/bin/osu-wine\0osu!.exe\0", None),
            ("wineserver", "/opt/wine-osu/bin/wineserver\0", None),
        ] {
            start(5, name, command, 1);
            assert_eq!(game_of(&proc, 5), wanted, "{name} {command}");
        }
        assert_eq!(find_osu_in(&proc), None);
        start(20, "osu!.exe", "osu!.exe\0", 3);
        start(100, "osu!.exe", "osu!.exe\0", 9);
        start(300, "osu!.exe", "osu!.exe\0", 1);
        assert_eq!(find_osu_in(&proc), Some(100));
        start(400, "osu!", "/bin/sh\0/usr/bin/osu!\0", 1);
        start(401, "osu!", "osu!\0", 2);
        assert_eq!(find_osu_in(&proc), Some(401));
        fs::remove_dir_all(&proc).unwrap();
    }

    use std::io::Write;

    use super::*;

    #[test]
    fn reads_the_temperature_of_the_cpu() {
        let root = std::env::temp_dir().join(format!("osu-perf-hwmon-{}", std::process::id()));
        for (monitor, name, value) in [("hwmon0", "nvme", "30850"), ("hwmon1", "k10temp", "93625")]
        {
            fs::create_dir_all(root.join(monitor)).unwrap();
            fs::write(root.join(monitor).join("name"), format!("{name}\n")).unwrap();
            fs::write(root.join(monitor).join("temp1_input"), format!("{value}\n")).unwrap();
        }
        assert_eq!(cpu_temperature(&root), Some(93));
        assert_eq!(cpu_temperature(&root.join("missing")), None);
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn follows_the_gpu_of_the_game() {
        let root = std::env::temp_dir().join(format!("osu-perf-gpus-{}", std::process::id()));
        let (drm, proc) = (root.join("drm"), root.join("proc"));
        let link = std::os::unix::fs::symlink::<PathBuf, PathBuf>;
        let (inner, other) = ("0000:05:00.0", "0000:01:00.0");
        for (card, device, vendor) in [("card0", other, "0x10de"), ("card1", inner, "0x1002")] {
            let pci = root.join("devices").join(device);
            fs::create_dir_all(&pci).unwrap();
            fs::write(pci.join("vendor"), format!("{vendor}\n")).unwrap();
            fs::create_dir_all(drm.join(card)).unwrap();
            link(pci, drm.join(card).join("device")).unwrap();
        }
        fs::create_dir_all(drm.join("card1-eDP-1")).unwrap();
        fs::write(drm.join("card1-eDP-1/enabled"), "enabled\n").unwrap();
        fs::create_dir_all(drm.join("card0-DP-4")).unwrap();
        fs::write(drm.join("card0-DP-4/enabled"), "enabled\n").unwrap();
        fs::write(drm.join("card0-DP-4/status"), "disconnected\n").unwrap();
        let open = |pid: u32, fd: u32, file: &str, info: &str| {
            let process = proc.join(pid.to_string());
            fs::create_dir_all(process.join("fd")).unwrap();
            fs::create_dir_all(process.join("fdinfo")).unwrap();
            link(file.into(), process.join(format!("fd/{fd}"))).unwrap();
            fs::write(process.join(format!("fdinfo/{fd}")), info).unwrap();
        };
        let info = |device: &str, client: u32, engine: &str| {
            format!("pos:\t0\ndrm-pdev:\t{device}\ndrm-client-id:\t{client}\n{engine}\n")
        };
        let gfx = |ns: u64| format!("drm-engine-capacity-gfx:\t9\ndrm-engine-gfx:\t{ns} ns");
        let render = "/dev/dri/renderD128";
        // On the other GPU. The two files of one client on the inner GPU count once.
        open(1, 3, render, &info(inner, 7, &gfx(300_000_000)));
        open(1, 4, render, &info(inner, 7, &gfx(300_000_000)));
        open(
            1,
            5,
            "/dev/dri/renderD129",
            &info(other, 8, &gfx(500_000_000)),
        );
        // On the GPU with the monitor.
        open(2, 3, render, &info(inner, 9, &gfx(300_000_000)));
        // With NVIDIA's own driver, which has no times.
        open(3, 3, "/dev/nvidia0", "pos:\t0\n");
        open(3, 4, render, &info(inner, 10, ""));
        // Nothing is known yet.
        open(4, 3, render, &info(inner, 11, ""));
        // xe has cycles.
        let cycles = "drm-cycles-rcs:\t9000000\ndrm-total-cycles-rcs:\t99999999999";
        open(5, 3, render, &info(other, 12, cycles));

        let mut gpus = Gpus::new(&drm);
        assert_eq!(gpus.cards.len(), 2);
        let (outer_card, inner_card) = (drm.join("card0"), drm.join("card1"));
        let (outer_card, inner_card) = (outer_card.as_path(), inner_card.as_path());
        let both = (Some(outer_card), Some(inner_card));
        assert_eq!(gpus.used(), (Some(inner_card), None));
        gpus.follow(&proc, Some(1));
        assert_eq!((gpus.used(), gpus.tries), (both, 0));
        gpus.follow(&proc, Some(2));
        assert_eq!((gpus.used(), gpus.tries), ((Some(inner_card), None), 0));
        gpus.follow(&proc, Some(3));
        assert_eq!(gpus.used(), both);
        gpus.follow(&proc, Some(5));
        assert_eq!((gpus.used(), gpus.tries), (both, 0));
        gpus.follow(&proc, Some(4));
        assert_eq!(gpus.used(), (None, None));
        for _ in 0..Gpus::TRIES {
            gpus.follow(&proc, Some(4));
        }
        assert_eq!(gpus.used(), (Some(inner_card), None));

        // With a monitor on both.
        gpus.with_monitor.push(outer_card.to_owned());
        gpus.follow(&proc, Some(1));
        assert_eq!(gpus.used(), (Some(outer_card), None));
        gpus.with_monitor.pop();
        gpus.follow(&proc, None);

        // With one GPU, there is nothing to ask.
        gpus.cards.pop();
        gpus.follow(&proc, Some(1));
        assert_eq!(
            (gpus.used(), gpus.tries),
            ((Some(inner_card), None), Gpus::TRIES)
        );
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn finds_who_has_long_turns() {
        let root = std::env::temp_dir().join(format!("osu-perf-turns-{}", std::process::id()));
        let thread = |pid: u32, tid: u32, comm: &str, command: &str, ran: u64, turns: u64| {
            let process = root.join(pid.to_string());
            let task = process.join(format!("task/{tid}"));
            fs::create_dir_all(&task).unwrap();
            fs::write(process.join("comm"), format!("{comm}\n")).unwrap();
            fs::write(process.join("cmdline"), command).unwrap();
            fs::write(task.join("schedstat"), format!("{ran} 7 {turns}\n")).unwrap();
        };
        let worker = "kworker/u29:1-rtw_tx_wq";
        thread(5, 5, worker, "", 9_000_000, 100);
        thread(6, 6, "firefox", "firefox\0", 0, 0);
        thread(6, 7, "firefox", "firefox\0", 0, 0);
        thread(8, 8, "osu!", "osu!\0", 0, 0);
        thread(9, 9, "niri", "niri\0", 0, 0);
        let before = read_turns(&root);
        assert_eq!(before.len(), 4);
        assert!(suspects(&root, &before, &before).is_empty());

        thread(5, 5, worker, "", 9_000_000 + 33_000_000, 110);
        thread(6, 7, "firefox", "firefox\0", 8_000_000, 10);
        thread(8, 8, "osu!", "osu!\0", 90_000_000, 1);
        thread(9, 9, "niri", "niri\0", 1_000_000, 100);
        let suspect = |name: &str, kernel, turn_us| Suspect {
            name: name.to_owned(),
            kernel,
            turn_us,
        };
        assert_eq!(
            suspects(&root, &before, &read_turns(&root)),
            [
                suspect("rtw_tx_wq", true, 3300),
                suspect("firefox", false, 800)
            ]
        );
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn tells_the_battery_of_the_computer_from_others() {
        let root = std::env::temp_dir().join(format!("osu-perf-power-{}", std::process::id()));
        let supply = |name: &str, files: &[(&str, &str)]| {
            fs::create_dir_all(root.join(name)).unwrap();
            for (file, value) in files {
                fs::write(root.join(name).join(file), format!("{value}\n")).unwrap();
            }
        };
        let mouse = [
            ("type", "Battery"),
            ("scope", "Device"),
            ("status", "Discharging"),
        ];
        supply("hidpp_battery_0", &mouse);
        assert_eq!(on_battery(&root), None);
        supply("BAT0", &[("type", "Battery"), ("status", "Charging")]);
        assert_eq!(on_battery(&root), Some(false));
        supply("BAT0", &[("status", "Discharging")]);
        assert_eq!(on_battery(&root), Some(true));
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn follows_the_sound_card() {
        let root = std::env::temp_dir().join(format!("osu-perf-sound-{}", std::process::id()));
        let play = |place: &str, state: &str, thread: u32, started: &str, free: u32| {
            let sub = root.join(place).join("sub0");
            fs::create_dir_all(&sub).unwrap();
            let params = "access: MMAP_INTERLEAVED\nformat: S32_LE\nsubformat: STD\nchannels: 2\nrate: 44100 (44100/1)\nperiod_size: 64\nbuffer_size: 128\n";
            fs::write(sub.join("hw_params"), params).unwrap();
            let status = format!(
                "state: {state}\nowner_pid   : {thread}\ntrigger_time: {started}\ntstamp      : 0.000000000\ndelay       : 90\navail       : 40\navail_max   : {free}\n-----\nhw_ptr      : 1\nappl_ptr    : 2\n"
            );
            fs::write(sub.join("status"), status).unwrap();
        };
        let mut probe = SoundProbe::default();
        let probe = std::cell::RefCell::new(&mut probe);
        let sample = || probe.borrow_mut().sample(&root, |_, _, thread| thread == 7);
        assert_eq!(sample(), None);

        fs::create_dir_all(root.join("card1/pcm3p/sub0")).unwrap();
        fs::write(root.join("card1/pcm3p/sub0/hw_params"), "closed\n").unwrap();
        fs::write(root.join("card1/pcm3p/sub0/status"), "closed\n").unwrap();
        play("card0/pcm0p", "RUNNING", 3, "5.1", 100);
        play("card1/pcm0p", "RUNNING", 7, "9.5", 128);
        play("card1/pcm0c", "RUNNING", 7, "1.5", 10);
        // The first time, it is not known since when.
        assert_eq!(sample(), None);
        play("card1/pcm0p", "RUNNING", 7, "9.5", 88);
        let sound = sample().unwrap();
        assert_eq!((sound.card, sound.device, sound.shared), (1, 0, false));
        assert_eq!((sound.rate, sound.period, sound.buffer), (44100, 64, 128));
        assert_eq!((sound.left, sound.ran_out()), (40, false));
        // Of the 128, 40 are free when it looks, but there were once more.
        assert_eq!(sound.average, Some(88.));
        assert_eq!(sound.over_usb, None);
        fs::write(root.join("card1/usbid"), "152a:8750\n").unwrap();
        // The delay is 90, so 2 are on their way.
        assert_eq!(sample().unwrap().over_usb, Some(2.));
        play("card1/pcm0p", "RUNNING", 7, "9.9", 88);
        assert!(sample().unwrap().ran_out());
        assert!(!sample().unwrap().ran_out());

        // It cuts out again, and a sample is from before it plays again.
        for state in ["XRUN", "PREPARED"] {
            play("card1/pcm0p", state, 7, "10.1", 128);
            assert!(!sample().unwrap().ran_out());
        }
        play("card1/pcm0p", "RUNNING", 7, "10.2", 88);
        assert_eq!(sample().unwrap().cut_outs(), 1);
        assert!(!sample().unwrap().ran_out());

        // Several times between two samples.
        for started in ["11.1", "11.2", "11.2", "11.3"] {
            play("card1/pcm0p", "RUNNING", 7, started, 128);
            probe.borrow_mut().watch();
        }
        play("card1/pcm0p", "RUNNING", 7, "11.3", 88);
        let sound = sample().unwrap();
        assert_eq!((sound.cut_outs(), sound.left), (3, 0));
        assert_eq!(sample().unwrap().cut_outs(), 0);

        // Now the sound server plays, on another card.
        play("card1/pcm0p", "SETUP", 7, "10.2", 0);
        assert_eq!(sample(), None);
        assert!(sample().unwrap().shared);
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn reads_the_current_level_of_a_clock() {
        assert_eq!(current_level("0: 400Mhz \n1: 1333Mhz *"), Some(1333));
        assert_eq!(
            current_level("0: 400Mhz \n1: 1333Mhz \n   1067Mhz *"),
            Some(1067)
        );
        assert_eq!(current_level("0: 400Mhz \n1: 1333Mhz"), None);
        assert_eq!(current_level(""), None);
    }

    #[test]
    fn reads_only_harmless_boot_options() {
        let root = std::env::temp_dir().join(format!("osu-perf-system-{}", std::process::id()));
        for (path, text) in [
            (
                "proc/cmdline",
                "root=UUID=1234 amdgpu.sg_display=0 quiet preempt=full nvidia-drm.modeset=1\n",
            ),
            ("proc/sys/kernel/osrelease", "7.3.8\n"),
            (
                "proc/7/maps",
                "7f00 r-xp /lib/libc.so.6\n7f01 r-xp /lib/libgallium-26.1.0.so\n",
            ),
        ] {
            let path = root.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        let system = read_system(&root, 7);
        fs::remove_dir_all(&root).unwrap();
        let options = [
            "amdgpu.sg_display=0",
            "preempt=full",
            "nvidia-drm.modeset=1",
        ];
        assert_eq!(system.kernel_options, options);
        assert_eq!(system.kernel.as_deref(), Some("7.3.8"));
        assert_eq!(system.mesa.as_deref(), Some("26.1.0"));
        assert_eq!(system.nvidia, None);
    }

    #[test]
    fn follows_a_log_which_starts_again() {
        let path = std::env::temp_dir().join(format!("osu-perf-live-{}", std::process::id()));
        let mut position = None;
        assert!(read_new(&path, &mut position).is_err());

        let mut file = File::create(&path).unwrap();
        write!(file, "one\ntwo\nthr").unwrap();
        assert_eq!(read_new(&path, &mut position).unwrap(), ["one", "two"]);
        assert!(read_new(&path, &mut position).unwrap().is_empty());
        writeln!(file, "ee").unwrap();
        assert_eq!(read_new(&path, &mut position).unwrap(), ["three"]);

        // osu! truncates it.
        fs::write(&path, "new\n").unwrap();
        assert_eq!(read_new(&path, &mut position).unwrap(), ["new"]);

        // Also when the new one is already as long as the old one.
        fs::write(&path, "two\n").unwrap();
        assert_eq!(read_new(&path, &mut position).unwrap(), ["two"]);

        // Of a long log, only the end counts, from the start of a line.
        fs::write(&path, format!("{}\nlast\n", "x".repeat(300_000))).unwrap();
        assert_eq!(read_new(&path, &mut None).unwrap(), ["last"]);

        // From a session before, until osu! starts a new one.
        fs::write(&path, "old, from a menu\n").unwrap();
        let minute = Duration::from_secs(60);
        let old = std::time::SystemTime::now() - minute;
        let file = File::options().write(true).open(&path).unwrap();
        file.set_modified(old).unwrap();
        let mut position = None;
        assert!(read_new(&path, &mut position).unwrap().is_empty());
        assert!(read_new(&path, &mut position).unwrap().is_empty());
        fs::write(&path, "new\n").unwrap();
        assert_eq!(read_new(&path, &mut position).unwrap(), ["new"]);
        fs::remove_file(&path).unwrap();
    }
}
