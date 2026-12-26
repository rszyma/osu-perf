//! Asks the terminal for its background, as the colors depend on it.

use std::fs::OpenOptions;
use std::io::{Read, Write};
use std::os::fd::AsRawFd;
use std::time::{Duration, Instant};

/// Whether the background is light, or None if the terminal does not tell. Needs the raw mode, and
/// nothing else can read from the terminal at the same time.
pub fn is_light() -> Option<bool> {
    // Terminals which do not know the first question still answer the second one, so there is no need
    // to wait for the timeout.
    const QUESTIONS: &[u8] = b"\x1b]11;?\x1b\\\x1b[c";
    const TIMEOUT: Duration = Duration::from_secs(1);
    let mut terminal = OpenOptions::new()
        .read(true)
        .write(true)
        .open("/dev/tty")
        .ok()?;
    terminal.write_all(QUESTIONS).ok()?;
    let end = Instant::now() + TIMEOUT;
    let mut answer = Vec::new();
    while !is_complete(&answer) {
        let left = end.saturating_duration_since(Instant::now()).as_millis();
        let mut poll = libc::pollfd {
            fd: terminal.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        // SAFETY: There is one valid pollfd.
        if left == 0 || unsafe { libc::poll(&mut poll, 1, left as i32) } <= 0 {
            break;
        }
        let mut bytes = [0; 256];
        match terminal.read(&mut bytes) {
            Ok(count @ 1..) => answer.extend(&bytes[..count]),
            _ => break,
        }
    }
    light(&String::from_utf8_lossy(&answer))
}

/// Whether the answer to the second question is there, such as `ESC [ ? 6 c`.
fn is_complete(answer: &[u8]) -> bool {
    let start = answer.windows(3).position(|bytes| bytes == b"\x1b[?");
    start.is_some_and(|start| answer[start..].contains(&b'c'))
}

/// From an answer such as `ESC ] 11 ; rgb:1e1e/1e1e/1e1e ESC \`, with 1 to 4 digits for each color.
fn light(answer: &str) -> Option<bool> {
    let (_, color) = answer.split_once("]11;rgb:")?;
    let color = color.split(['\x1b', '\x07']).next()?;
    let mut parts = color.split('/').map(|digits| {
        let most = 16_u32.checked_pow(digits.len() as u32)? - 1;
        let value = u32::from_str_radix(digits, 16).ok()?;
        Some(value as f32 / most as f32)
    });
    let mut next = || parts.next().flatten();
    // Dark text is easier to read than light text from here on.
    Some(luminance([next()?, next()?, next()?]) > 0.18)
}

/// The relative luminance of WCAG 2. Each color goes from 0 to 1.
pub fn luminance(rgb: [f32; 3]) -> f32 {
    let linear = rgb.map(|value| {
        if value <= 0.04045 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    });
    0.2126 * linear[0] + 0.7152 * linear[1] + 0.0722 * linear[2]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_background() {
        assert_eq!(
            light("\x1b]11;rgb:1e1e/1e1e/1e1e\x1b\\\x1b[?6c"),
            Some(false)
        );
        assert_eq!(light("\x1b]11;rgb:ffff/ffff/ffff\x07\x1b[?6c"), Some(true));
        assert_eq!(light("\x1b]11;rgb:fd/f6/e3\x07"), Some(true));
        for unknown in [
            "",
            "\x1b[?6c",
            "\x1b]11;rgb:zz/00/00\x07",
            "\x1b]11;rgb:/\x07",
        ] {
            assert_eq!(light(unknown), None, "{unknown:?}");
        }
        assert!(!is_complete(b"\x1b]11;rgb:cccc/cccc/cccc\x1b\\"));
        assert!(is_complete(b"\x1b]11;rgb:cccc/cccc/cccc\x1b\\\x1b[?6c"));
    }
}
