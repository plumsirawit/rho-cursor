//! Talking to Hyprland: pointer position, outputs, button reports and hiding the real cursor.

use serde_json::Value;
use std::io::{ErrorKind, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::Duration;

/// Starts the error for a request Hyprland understood but rejected, so repeating it is no use.
pub const REFUSED: &str = "Hyprland refused";

pub struct Hypr {
    dir: PathBuf,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Monitor {
    pub name: String,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub scale: f32,
}

impl Monitor {
    pub fn contains(&self, p: (f32, f32)) -> bool {
        p.0 >= self.x && p.1 >= self.y && p.0 <= self.x + self.w && p.1 <= self.y + self.h
    }
}

#[derive(Debug, PartialEq)]
pub enum Event {
    Press(usize),
    Release(usize),
    Scroll(f32),
    WindowOpened,
    Reloaded,
    Monitors,
}

impl Hypr {
    pub fn connect() -> Result<Hypr, String> {
        let sig = std::env::var("HYPRLAND_INSTANCE_SIGNATURE").map_err(|_| "HYPRLAND_INSTANCE_SIGNATURE is not set; run this inside Hyprland")?;
        let run = std::env::var("XDG_RUNTIME_DIR").map_err(|_| "XDG_RUNTIME_DIR is not set")?;
        Ok(Hypr { dir: PathBuf::from(run).join("hypr").join(sig) })
    }

    fn ask(&self, cmd: &str, patience: u64) -> std::io::Result<String> {
        let mut s = UnixStream::connect(self.dir.join(".socket.sock"))?;
        s.set_read_timeout(Some(Duration::from_millis(patience)))?;
        s.set_write_timeout(Some(Duration::from_millis(patience)))?;
        s.write_all(cmd.as_bytes())?;
        let mut out = String::new();
        s.read_to_string(&mut out)?;
        Ok(out)
    }

    pub fn pointer(&self) -> Option<(f32, f32)> {
        let r = self.ask("cursorpos", 250).ok()?;
        let (x, y) = r.trim().split_once(',')?;
        Some((x.trim().parse().ok()?, y.trim().parse().ok()?))
    }

    /// None when Hyprland gives no usable answer, which is not the same as having no monitors.
    pub fn monitors(&self) -> Option<Vec<Monitor>> {
        parse_monitors(&self.ask("j/monitors", 1000).ok()?)
    }

    /// Whether the compositor still exists, even if it is too busy to answer.
    pub fn running(&self) -> bool {
        UnixStream::connect(self.dir.join(".socket.sock")).is_ok()
    }

    /// Reports mouse buttons and the wheel as custom events, and hides the arrow.
    ///
    /// The binds are non-consuming, so every click still reaches the window under it, and
    /// they live only in the running compositor: nothing is written to the user's config.
    pub fn install(&self, id: u32, hide: bool) -> Result<(), String> {
        let lua = format!(
            r#"if rho_cursor then rho_cursor.off() end
local b, o = {{}}, function(rel) return {{ non_consuming = true, ignore_mods = true, submap_universal = true, release = rel }} end
for n, code in ipairs({{ 272, 273, 274 }}) do
  b[#b + 1] = hl.bind("mouse:" .. code, hl.dsp.event("rho:press:" .. (n - 1)), o(false))
  b[#b + 1] = hl.bind("mouse:" .. code, hl.dsp.event("rho:release:" .. (n - 1)), o(true))
end
b[#b + 1] = hl.bind("mouse_up", hl.dsp.event("rho:scroll:-1"), o(false))
b[#b + 1] = hl.bind("mouse_down", hl.dsp.event("rho:scroll:1"), o(false))
local hide = {hide} and not hl.get_config("cursor.invisible")
if hide then hl.config({{ cursor = {{ invisible = true }} }}) end
rho_cursor = {{ id = {id}, off = function()
  for _, h in ipairs(b) do h:unbind() end
  if hide then hl.config({{ cursor = {{ invisible = false }} }}) end
  rho_cursor = nil
end }}"#
        );
        self.eval(&lua)
    }

    /// Undoes `install`. With an id, only if that instance is still the one installed.
    pub fn uninstall(&self, id: Option<u32>) -> Result<(), String> {
        let same = id.map(|i| format!(" and rho_cursor.id == {i}")).unwrap_or_default();
        self.eval(&format!("if rho_cursor{same} then rho_cursor.off() end"))
    }

    fn eval(&self, lua: &str) -> Result<(), String> {
        match self.ask(&format!("eval {lua}"), 1000) {
            Ok(r) if r.trim() == "ok" => Ok(()),
            // Closed without a word: it may or may not have run.
            Ok(r) if r.trim().is_empty() => Err("Hyprland did not answer".into()),
            Ok(r) => Err(format!("{REFUSED}: {}", r.trim())),
            Err(e) => Err(format!("cannot reach Hyprland: {e}")),
        }
    }

    pub fn events(&self) -> std::io::Result<Events> {
        let s = UnixStream::connect(self.dir.join(".socket2.sock"))?;
        s.set_nonblocking(true)?;
        Ok(Events { s, buf: vec![] })
    }
}

fn parse_monitors(json: &str) -> Option<Vec<Monitor>> {
    let Ok(Value::Array(list)) = serde_json::from_str(json) else { return None };
    list.iter()
        .map(|m| {
            let n = |k: &str| m[k].as_f64().map(|v| v as f32);
            let scale = n("scale")?.max(0.1);
            let (w, h) = (n("width")? / scale, n("height")? / scale);
            let (w, h) = if m["transform"].as_i64().unwrap_or(0) % 2 == 1 { (h, w) } else { (w, h) };
            Some(Monitor { name: m["name"].as_str()?.to_string(), x: n("x")?, y: n("y")?, w, h, scale })
        })
        .collect()
}

/// What is known about the real arrow. A request that times out may still have been carried
/// out, so after a failure nothing is assumed until Hyprland confirms the next one.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Arrow {
    Visible,
    Hidden,
    Unknown,
}
impl Arrow {
    /// Brings the arrow to the wanted state unless it is known to be there already. Failures
    /// leave it unknown, to be settled by a later call; only a refusal is an error.
    pub fn settle(&mut self, hide: bool, send: impl FnOnce(bool) -> Result<(), String>) -> Result<(), String> {
        let want = if hide { Arrow::Hidden } else { Arrow::Visible };
        if *self == want { return Ok(()) }
        *self = Arrow::Unknown;
        match send(hide) {
            Ok(()) => *self = want,
            Err(e) if e.starts_with(REFUSED) => return Err(e),
            Err(_) => {}
        }
        Ok(())
    }
}

pub struct Events {
    pub s: UnixStream,
    buf: Vec<u8>,
}
impl Events {
    /// Everything that arrived; Err once Hyprland has closed the socket.
    pub fn read(&mut self) -> std::io::Result<Vec<Event>> {
        let mut chunk = [0u8; 4096];
        loop {
            match self.s.read(&mut chunk) {
                Ok(0) => return Err(ErrorKind::UnexpectedEof.into()),
                Ok(n) => self.buf.extend_from_slice(&chunk[..n]),
                Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
        }
        let mut out = vec![];
        while let Some(i) = self.buf.iter().position(|b| *b == b'\n') {
            let line: Vec<u8> = self.buf.drain(..=i).collect();
            out.extend(parse_event(String::from_utf8_lossy(&line).trim_end()));
        }
        Ok(out)
    }
}

fn parse_event(line: &str) -> Option<Event> {
    let (name, data) = line.split_once(">>")?;
    match name {
        "custom" => {
            let (kind, v) = data.strip_prefix("rho:")?.split_once(':')?;
            match kind {
                "press" => v.parse().ok().filter(|b| *b < 3).map(Event::Press),
                "release" => v.parse().ok().filter(|b| *b < 3).map(Event::Release),
                "scroll" => v.parse().ok().map(Event::Scroll),
                _ => None,
            }
        }
        "openwindow" => Some(Event::WindowOpened),
        "configreloaded" => Some(Event::Reloaded),
        "monitoradded" | "monitorremoved" => Some(Event::Monitors),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn events() {
        assert_eq!(parse_event("custom>>rho:press:1"), Some(Event::Press(1)));
        assert_eq!(parse_event("custom>>rho:scroll:-1"), Some(Event::Scroll(-1.0)));
        assert_eq!(parse_event("custom>>rho:press:7"), None);
        assert_eq!(parse_event("custom>>something else"), None);
        assert_eq!(parse_event("openwindow>>55,1,kitty,a>>b"), Some(Event::WindowOpened));
    }
    #[test]
    fn rotated_and_scaled_monitors() {
        let m = parse_monitors(r#"[{"name":"A","x":0,"y":0,"width":2880,"height":1800,"scale":2.0,"transform":0},{"name":"B","x":1440,"y":-5,"width":1920,"height":1080,"scale":1.0,"transform":1}]"#).unwrap();
        assert_eq!((m[0].w, m[0].h, m[1].w, m[1].h), (1440.0, 900.0, 1080.0, 1920.0));
    }
    #[test]
    fn a_lost_reply_never_leaves_the_arrow_hidden() {
        // The compositor obeys, but the reply to `hide` gets lost.
        let mut really_hidden = false;
        let mut arrow = Arrow::Visible;
        arrow.settle(true, |h| { really_hidden = h; Err("cannot reach Hyprland: timed out".into()) }).unwrap();
        assert_eq!((arrow, really_hidden), (Arrow::Unknown, true));
        // Rho can no longer stand in for it: this must send, not assume it is visible.
        arrow.settle(false, |h| { really_hidden = h; Ok(()) }).unwrap();
        assert_eq!((arrow, really_hidden), (Arrow::Visible, false));
        // Settled states are not sent again, and refusals are reported.
        arrow.settle(false, |_| panic!("sent twice")).unwrap();
        assert!(arrow.settle(true, |_| Err(format!("{REFUSED}: no"))).is_err());
        assert_eq!(arrow, Arrow::Unknown);
    }
    #[test]
    fn a_bad_answer_is_not_an_empty_desktop() {
        assert_eq!(parse_monitors("[]"), Some(vec![]));
        for bad in ["", "unknown request", "{}", r#"[{"name":"A"}]"#] {
            assert_eq!(parse_monitors(bad), None, "{bad}");
        }
    }
}
