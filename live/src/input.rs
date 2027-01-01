//! The lines of the sources: niri's `msg --json render-times`, the frame log of osu-framework
//! (OSU_FRAMEWORK_FRAME_LOG), the doctor's checks and our own samples of the clocks.
//!
//! A recording is these lines as they came, so each line tells by itself what it is.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

#[derive(Debug)]
pub enum Input {
    Niri(BTreeMap<String, NiriOutput>),
    /// osu! started a new log.
    OsuHeader,
    Osu(OsuLine),
    Game(Game),
    Clocks(Clocks),
    System(System),
    Doctor(Vec<Check>),
    Suspects(Vec<Suspect>),
}

/// What niri reports about an output. See `OutputRenderTimes` in niri-ipc.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct NiriOutput {
    pub adaptive: bool,
    pub refresh_interval_us: Option<u64>,
    pub vrr: bool,
    pub vrr_fixed: bool,
    pub budget_us: Option<u64>,
    pub headroom_us: u64,
    /// The pause between two pictures. Older versions do not tell.
    pub blank_us: Option<u64>,
    /// How many refreshes niri missed since it started, although it had a frame for them.
    pub missed: Option<u64>,
    pub recent_frames: Vec<NiriFrame>,
    pub content_commits: u64,
    pub focused_window: Option<Window>,
    /// Older versions have none.
    #[serde(default)]
    pub recent_presses: Vec<NiriPress>,
    pub monotonic_us: u64,
    pub unix_us: u64,
}

/// A key or button press which niri sent to a window.
#[derive(Debug, Clone, Copy, Deserialize)]
pub struct NiriPress {
    pub window_id: u64,
    /// When the kernel got it from the device.
    pub pressed_us: u64,
    pub sent_us: u64,
}

#[derive(Debug, Clone, Copy, Deserialize)]
pub struct NiriFrame {
    pub number: u64,
    pub window_id: Option<u64>,
    pub ready_us: Option<u64>,
    pub started_us: u64,
    pub queued_us: u64,
    pub shown_us: u64,
    pub direct_scanout: bool,
    /// Whether it was shown at once, in the middle of a refresh. Only a niri which can do that tells.
    pub torn: Option<bool>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Window {
    pub id: u64,
    pub app_id: Option<String>,
}

/// About a second of osu!'s frames. All times are in nanoseconds of CLOCK_MONOTONIC.
#[derive(Debug, Clone, Deserialize)]
pub struct OsuLine {
    pub time: u64,
    #[serde(default)]
    pub made: u32,
    /// Frames which were never shown, as a newer one replaced them.
    #[serde(default)]
    pub discarded: u32,
    #[serde(default)]
    pub dropped: u32,
    /// The refresh of the display, or 0 if the compositor does not tell. Older versions of osu! have none.
    pub refresh: Option<u64>,
    pub frames: Vec<OsuFrame>,
    pub presses: Vec<Press>,
    /// The frames planned to be shown which never were. Older versions of osu! do not tell.
    pub late: Option<Vec<LateFrame>>,
    /// The first one is what the game did when the line started.
    #[serde(default)]
    pub states: Vec<GameState>,
    #[serde(default)]
    pub sounds: Vec<Sound>,
    /// Older versions of osu! have none.
    #[serde(default)]
    pub played: Vec<Played>,
}

#[derive(Debug, Clone, Copy, Deserialize)]
pub struct LateFrame {
    pub update: Option<u64>,
    pub update_end: Option<u64>,
    pub draw: Option<u64>,
    pub swap: Option<u64>,
    pub gpu: Option<u64>,
    /// When the draw thread was to start.
    pub planned: Option<u64>,
    /// When the GPU was to be finished.
    pub target: Option<u64>,
    /// When the frame was to be shown.
    pub vblank: Option<u64>,
    /// What the threads did, in nanoseconds: how long they ran, waited for a CPU, and were paused by
    /// garbage collections. Older versions of osu! do not tell.
    pub update_cpu: Option<u64>,
    pub update_wait: Option<u64>,
    pub update_gc: Option<u64>,
    pub draw_cpu: Option<u64>,
    pub draw_wait: Option<u64>,
    pub draw_gc: Option<u64>,
    /// How long the draw thread waited for a CPU before it started.
    pub start_wait: Option<u64>,
}

/// What the game does, since a time.
/// A sample which osu! played for the first time. Both are durations.
#[derive(Debug, Clone, Deserialize)]
pub struct Sound {
    pub name: String,
    /// How long it is silent at its start.
    pub silence: u64,
    /// How long until it is loud.
    pub start: u64,
}

/// A sample was played in an update frame, and the audio thread started it. A hit sound is played when
/// osu! judges the hit.
#[derive(Debug, Clone, Copy, Deserialize)]
pub struct Played {
    pub update: Option<u64>,
    pub called: Option<u64>,
    pub started: Option<u64>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct GameState {
    pub since: u64,
    pub state: String,
}

#[derive(Debug, Clone, Copy, Deserialize)]
pub struct OsuFrame {
    pub update: Option<u64>,
    pub update_end: Option<u64>,
    pub draw: Option<u64>,
    pub swap: Option<u64>,
    pub gpu: Option<u64>,
    pub shown: Option<u64>,
    /// What the threads did, in nanoseconds: how long they ran, waited for a CPU, and were paused by
    /// garbage collections. Older versions of osu! do not tell.
    pub update_cpu: Option<u64>,
    pub update_wait: Option<u64>,
    pub update_gc: Option<u64>,
    pub draw_cpu: Option<u64>,
    pub draw_wait: Option<u64>,
    pub draw_gc: Option<u64>,
    /// The position in the song which it shows. It can be negative.
    pub game_time: Option<i64>,
}

#[derive(Debug, Clone, Copy, Deserialize)]
pub struct Press {
    pub arrived: Option<u64>,
    pub update: Option<u64>,
}

/// The clocks and what controls them, at one moment while the game plays.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Clocks {
    pub monotonic_us: u64,
    /// Whether another window had the focus. Then there are only the sound and the video memory.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub background: bool,
    /// The clock of the CPUs which run osu!'s Update and Draw threads.
    pub cpu_mhz: Option<u32>,
    pub cpu_driver: Option<String>,
    pub governor: Option<String>,
    pub energy_preference: Option<String>,
    /// Of the GPU which osu! renders on, like all `gpu_*`, or of the monitor's if that is unknown.
    pub gpu_mhz: Option<u32>,
    /// Whether an AMD GPU slept at this moment (GFXOFF).
    pub gpu_asleep: Option<bool>,
    /// The PCI name of the GPU.
    pub gpu_device: Option<String>,
    /// The clock of the GPU's memory.
    pub gpu_memory_mhz: Option<u32>,
    /// The video memory in MiB. amdgpu only.
    pub video_memory: Option<VideoMemory>,
    /// In °C.
    pub cpu_temperature: Option<u32>,
    pub gpu_temperature: Option<u32>,
    /// None without a battery.
    pub on_battery: Option<bool>,
    /// amdgpu's power_dpm_force_performance_level.
    pub gpu_level: Option<String>,
    /// The GPU with the monitor, if osu! renders on another one. The desktop draws there.
    pub monitor_gpu: Option<MonitorGpu>,
    /// OSU_FRAMEWORK_KEY_DELAY of the game, in milliseconds.
    pub click_delay_ms: Option<f32>,
    pub sound: Option<SoundBuffer>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct VideoMemory {
    pub used: u32,
    pub total: u32,
}

impl VideoMemory {
    /// From here on, new buffers of the game can end up in normal memory. amdgpu refuses to tear
    /// between a buffer there and one in video memory.
    pub fn is_nearly_full(self) -> bool {
        u64::from(self.used) * 100 > u64::from(self.total) * 75
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MonitorGpu {
    pub device: Option<String>,
    pub mhz: Option<u32>,
    pub temperature: Option<u32>,
}

/// The buffer of the sound card, from which it plays. Counts in samples per channel.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SoundBuffer {
    pub card: u32,
    pub device: u32,
    /// Whether the sound server has the card, not osu!.
    pub shared: bool,
    pub rate: u32,
    pub period: u32,
    pub buffer: u32,
    /// How much the card reads before it plays it, or 0 if that is unknown.
    pub reads_ahead: u32,
    /// Whether the driver notices each time that the card gets nothing to play, as the one for USB does.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub tells_when_dry: bool,
    /// The least that was left in it since the sample before.
    pub left: i64,
    /// How much was left on average since then. None in recordings from before it was measured.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub average: Option<f32>,
    /// How much had left it on average, but was still on its way to a USB card. The driver estimates it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub over_usb: Option<f32>,
    /// How long BASS took, if alsaforce measured it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bass: Option<BassWrites>,
    /// How often the sound started again since then, normally because nothing was left. It can be more
    /// often, as this is only looked up some times per second.
    pub cuts: u32,
    /// Whether it did, in recordings from before they were counted.
    pub restarted: bool,
}

/// The writes of BASS to the sound card since the sample before, in milliseconds.
#[derive(Debug, Clone, PartialEq, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct BassWrites {
    /// How long it mixes on average.
    pub usual: f32,
    /// The one which took the most from the buffer: how late it began, how long it mixed, and how much
    /// of that BASS was on a CPU.
    pub late: f32,
    pub mixed: f32,
    pub on_cpu: f32,
    /// From when a sound starts until the card plays it, on average, by how full the buffer was at each
    /// write. None in recordings from before it was measured.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub to_card: Option<f32>,
}

impl SoundBuffer {
    pub fn ms(&self, samples: i64) -> f32 {
        samples as f32 * 1000. / self.rate.max(1) as f32
    }

    /// What is left when osu! writes in time: it does after each period.
    pub fn room(&self) -> i64 {
        i64::from(self.buffer.saturating_sub(self.period))
    }

    /// Whether it is the same buffer, so that what was left can be compared.
    pub fn is_like(&self, other: &Self) -> bool {
        let settings = |sound: &Self| (sound.shared, sound.rate, sound.period, sound.buffer);
        settings(self) == settings(other)
    }

    /// Whether the card can read further than osu! wrote, also when osu! writes in time. It then plays
    /// old sound, and the driver does not notice.
    pub fn too_tight(&self) -> bool {
        self.reads_ahead > 0 && self.room() <= self.reads_ahead.into()
    }

    /// The settings of the launcher with the least delay, of those which give osu! at least a third more
    /// time than now: the period, and how many of them. None if there are none.
    pub fn next_step(&self) -> Option<(u32, u32)> {
        let least = (self.room() * 4 / 3).max(i64::from(self.reads_ahead) * 3 / 2);
        let steps = (4..=10).flat_map(|power| (2..=6).map(move |periods| (1 << power, periods)));
        steps
            // Much shorter periods can bring problems of their own.
            .filter(|(period, periods)| {
                period * 2 >= self.period && i64::from(period * (periods - 1)) >= least
            })
            // A sound waits for half a period on average, and then for the rest of the buffer.
            .min_by_key(|(period, periods)| (period * (2 * periods - 1), u32::MAX - period))
    }

    /// The tip for it, in the launcher.
    pub fn next_step_text(&self) -> String {
        match self.next_step() {
            Some((period, periods)) => {
                let least = self.ms((period * (periods - 1)).into());
                format!(
                    "in the launcher, set Period size to {period} frames and Buffer to {periods} periods: lazer can then be {least:.2} ms late, now {:.2} ms",
                    self.ms(self.room())
                )
            }
            None => "the buffer is already large, so more of it hardly helps".to_owned(),
        }
    }

    pub fn ran_out(&self) -> bool {
        self.cut_outs() > 0
    }

    /// How often the sound cut out, at least.
    pub fn cut_outs(&self) -> u32 {
        self.cuts.max(u32::from(self.restarted || self.left <= 0))
    }
}

/// What the game ran on, to compare recordings.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct System {
    pub kernel: Option<String>,
    /// The boot options about graphics and the scheduler. The others can tell who the player is, such
    /// as by the ID of a disk.
    pub kernel_options: Vec<String>,
    /// The version of Mesa which the game loaded.
    pub mesa: Option<String>,
    pub nvidia: Option<String>,
}

#[derive(Serialize, Deserialize)]
struct SystemLine {
    system: System,
}

impl System {
    pub fn to_line(&self) -> String {
        let system = self.clone();
        serde_json::to_string(&SystemLine { system }).unwrap_or_default()
    }
}

#[derive(Serialize, Deserialize)]
struct ClocksLine {
    clocks: Clocks,
}

impl Clocks {
    pub fn to_line(&self) -> String {
        let clocks = self.clone();
        serde_json::to_string(&ClocksLine { clocks }).unwrap_or_default()
    }
}

/// A check of `osu-perf-doctor --json`.
#[derive(Debug, Clone, Deserialize)]
pub struct Check {
    #[serde(default)]
    pub section: String,
    pub status: String,
    pub name: String,
    #[serde(default)]
    pub detail: String,
    #[serde(default)]
    pub hint: String,
}

/// A thread which had long turns on a CPU when the game waited for one.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Suspect {
    pub name: String,
    /// Whether it is a thread of the kernel.
    pub kernel: bool,
    /// How long it ran at a time on average, in microseconds.
    pub turn_us: u64,
}

/// Where the game runs, if there is no niri which tells about its frames.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Game {
    pub monotonic_us: u64,
    pub unix_us: u64,
    /// The process of the game, if it runs.
    pub pid: Option<u32>,
    /// Whether it is stable, in Wine.
    pub stable: bool,
    /// Such as KDE, or empty if unknown.
    pub desktop: String,
    /// Whether the desktop uses X11.
    pub x11: bool,
}

#[derive(Serialize, Deserialize)]
struct GameLine {
    game: Game,
}

impl Game {
    pub fn to_line(&self) -> String {
        let game = self.clone();
        serde_json::to_string(&GameLine { game }).unwrap_or_default()
    }

    /// For a frame log alone, which starts with this line.
    pub fn from_header(line: &str) -> Option<Self> {
        #[derive(Deserialize)]
        struct Header {
            pid: u32,
            monotonic: u64,
            unix: u64,
        }
        let header: Header = serde_json::from_str(line).ok()?;
        Some(Self {
            monotonic_us: header.monotonic / 1000,
            unix_us: header.unix / 1000,
            pid: Some(header.pid),
            ..Self::default()
        })
    }
}

#[derive(Serialize, Deserialize)]
pub struct SuspectsLine {
    pub suspects: Vec<Suspect>,
}

/// Parses a line. Skips what comes before the JSON, such as the time from `ts`.
pub fn parse(line: &str) -> Result<Option<Input>, serde_json::Error> {
    let Some(start) = line.find(['{', '[']) else {
        return Ok(None);
    };
    let json = line[start..].trim_end();
    let input = if json.starts_with('[') {
        Input::Doctor(serde_json::from_str(json)?)
    } else if json.starts_with("{\"version\":") {
        Input::OsuHeader
    } else if json.starts_with("{\"time\":") {
        Input::Osu(serde_json::from_str(json)?)
    } else if json.starts_with("{\"game\":") {
        Input::Game(serde_json::from_str::<GameLine>(json)?.game)
    } else if json.starts_with("{\"clocks\":") {
        Input::Clocks(serde_json::from_str::<ClocksLine>(json)?.clocks)
    } else if json.starts_with("{\"system\":") {
        Input::System(serde_json::from_str::<SystemLine>(json)?.system)
    } else if json.starts_with("{\"suspects\":") {
        Input::Suspects(serde_json::from_str::<SuspectsLine>(json)?.suspects)
    } else {
        Input::Niri(serde_json::from_str(json)?)
    };
    Ok(Some(input))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tells_the_lines_apart() {
        let niri = r#"Dec 23 21:11:07 {"DP-1":{"adaptive":true,"refresh_interval_us":5556,"unknown":[1],"recent_frames":[{"number":1,"window_id":2,"ready_us":null,"started_us":3,"queued_us":4,"shown_us":5,"delayed":true,"direct_scanout":false}],"focused_window":{"id":2,"app_id":"osu!"}}}"#;
        let Ok(Some(Input::Niri(outputs))) = parse(niri) else {
            panic!("not niri");
        };
        assert_eq!(outputs["DP-1"].recent_frames[0].shown_us, 5);

        let header = r#"{"version":1,"pid":7,"unit":"ns","monotonic":1,"unix":2}"#;
        assert!(matches!(parse(header), Ok(Some(Input::OsuHeader))));
        let osu = r#"{"time":9,"made":2,"discarded":1,"dropped":0,"frames":[{"update":1,"update_end":2,"draw":3,"swap":4,"gpu":null,"shown":5,"primary":null}],"presses":[{"arrived":1,"update":2}]}"#;
        assert!(matches!(parse(osu), Ok(Some(Input::Osu(line))) if line.frames[0].gpu.is_none()));

        let clocks = Clocks {
            gpu_mhz: Some(800),
            ..Clocks::default()
        };
        assert!(
            matches!(parse(&clocks.to_line()), Ok(Some(Input::Clocks(parsed))) if parsed == clocks)
        );
        let system = System {
            kernel_options: vec!["amdgpu.sg_display=0".to_owned()],
            ..System::default()
        };
        assert!(
            matches!(parse(&system.to_line()), Ok(Some(Input::System(parsed))) if parsed == system)
        );
        let doctor =
            r#"[{"section":"System","status":"warn","name":"GPU clocks","detail":"x","hint":"y"}]"#;
        assert!(
            matches!(parse(doctor), Ok(Some(Input::Doctor(checks))) if checks[0].status == "warn")
        );

        assert!(matches!(parse(""), Ok(None)));
        assert!(parse("{\"time\":1").is_err());
    }
}
