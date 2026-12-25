//! Optional: two-finger and TrackPoint scrolling.
//!
//! Hyprland only offers wheel clicks to binds, so touchpad scrolling is read from the kernel
//! when the user has granted access (see `contrib/70-rho-cursor.rules`). Only touchpads and
//! pointing sticks are ever opened; anything that can type is refused.

use std::fs::File;
use std::io::Read;
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::fs::OpenOptionsExt;

const EV_KEY: u16 = 1;
const EV_REL: u16 = 2;
const EV_ABS: u16 = 3;
const REL_Y: u16 = 1;
const ABS_Y: u16 = 1;
const KEY_A: u16 = 30;
const BTN_MIDDLE: u16 = 0x112;
const BTN_TOOL_FINGER: u16 = 0x145;
const BTN_TOOL_DOUBLETAP: u16 = 0x14d;

#[derive(Default)]
struct Track {
    two: bool,
    middle: bool,
    y: Option<i32>,
    sum: f32,
    /// Raw units per scroll step.
    step: f32,
}
impl Track {
    fn event(&mut self, kind: u16, code: u16, value: i32) {
        match (kind, code) {
            (EV_KEY, BTN_TOOL_DOUBLETAP) => {
                self.two = value != 0;
                self.y = None;
            }
            (EV_KEY, BTN_MIDDLE) => self.middle = value != 0,
            (EV_ABS, ABS_Y) if self.two => {
                if let Some(y) = self.y { self.sum += (value - y) as f32 / self.step }
                self.y = Some(value);
            }
            (EV_REL, REL_Y) if self.middle => self.sum += value as f32 / 12.0,
            _ => {}
        }
    }
}

struct Device {
    file: File,
    track: Track,
}

pub struct Touch {
    devices: Vec<Device>,
}

/// Capability bitmap as sysfs prints it: hex words, highest first.
fn has(bits: &str, code: u16) -> bool {
    let word = code as usize / 64;
    bits.split_whitespace().rev().nth(word).and_then(|w| u64::from_str_radix(w, 16).ok()).is_some_and(|w| w >> (code % 64) & 1 == 1)
}
fn wanted(keys: &str, stick: bool) -> bool {
    !has(keys, KEY_A) && (has(keys, BTN_TOOL_FINGER) || stick)
}

impl Touch {
    pub fn open() -> Touch {
        let mut devices = vec![];
        for e in std::fs::read_dir("/sys/class/input").into_iter().flatten().flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if !name.starts_with("event") { continue }
            let read = |f: &str| std::fs::read_to_string(e.path().join("device").join(f)).unwrap_or_default();
            // INPUT_PROP_POINTING_STICK is bit 5.
            if !wanted(&read("capabilities/key"), has(&read("properties"), 5)) { continue }
            let Ok(file) = File::options().read(true).custom_flags(libc::O_NONBLOCK | libc::O_CLOEXEC).open(format!("/dev/input/{name}")) else { continue };
            // About a dozen steps over the pad's height.
            let step = height(&file).map_or(100.0, |h| h / 12.0);
            devices.push(Device { file, track: Track { step, ..Track::default() } });
        }
        Touch { devices }
    }
    pub fn fds(&self) -> impl Iterator<Item = RawFd> + '_ {
        self.devices.iter().map(|d| d.file.as_raw_fd())
    }
    pub fn count(&self) -> usize {
        self.devices.len()
    }
    /// Scroll steps since the last call.
    pub fn read(&mut self) -> f32 {
        const SIZE: usize = std::mem::size_of::<libc::input_event>();
        let mut total = 0.0;
        self.devices.retain_mut(|d| {
            let mut buf = [0u8; SIZE * 64];
            loop {
                match d.file.read(&mut buf) {
                    Ok(0) => return false,
                    Ok(n) => {
                        for e in buf[..n].chunks_exact(SIZE) {
                            // struct input_event ends in: u16 type, u16 code, i32 value.
                            let t = &e[SIZE - 8..];
                            d.track.event(u16::from_ne_bytes([t[0], t[1]]), u16::from_ne_bytes([t[2], t[3]]), i32::from_ne_bytes([t[4], t[5], t[6], t[7]]));
                        }
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                    Err(_) => return false, // unplugged
                }
            }
            total += std::mem::take(&mut d.track.sum);
            true
        });
        total
    }
}

fn height(f: &File) -> Option<f32> {
    // EVIOCGABS(ABS_Y): struct input_absinfo { value, min, max, fuzz, flat, resolution }
    let mut abs = [0i32; 6];
    let req = (2u64 << 30) | (24 << 16) | ((b'E' as u64) << 8) | (0x40 + ABS_Y as u64);
    let ok = unsafe { libc::ioctl(f.as_raw_fd(), req as _, abs.as_mut_ptr()) } >= 0;
    (ok && abs[2] > abs[1]).then(|| (abs[2] - abs[1]) as f32)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_two_fingers_scroll() {
        let mut t = Track { step: 100.0, ..Track::default() };
        t.event(EV_ABS, ABS_Y, 0);
        t.event(EV_ABS, ABS_Y, 500);
        assert_eq!(t.sum, 0.0);
        t.event(EV_KEY, BTN_TOOL_DOUBLETAP, 1);
        t.event(EV_ABS, ABS_Y, 900); // fingers land: no jump
        t.event(EV_ABS, ABS_Y, 1000);
        assert_eq!(t.sum, 1.0);
    }
    #[test]
    fn keyboards_are_refused() {
        // "AT Translated Set 2 keyboard" and a touchpad, as sysfs prints them.
        let keyboard = "402000000 3803078f800d001 feffffdfffefffff fffffffffffffffe";
        let pad = "e520 10000 0 0 0 0";
        assert!(has(keyboard, KEY_A) && !wanted(keyboard, true));
        assert!(wanted(pad, false));
    }
}
