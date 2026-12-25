//! Click-through Wayland overlay. Each output gets one transparent full-size layer surface;
//! Rho and the ember are small subsurfaces moved around on it, so a frame only touches the
//! pixels around him.

use crate::hypr::Monitor;
use crate::rig::{Scene, P};
use resvg::tiny_skia::PixmapMut;
use std::os::fd::{AsFd, FromRawFd, OwnedFd};
use wayland_client::protocol::*;
use wayland_client::{delegate_noop, Connection, Dispatch, EventQueue, Proxy, QueueHandle};
use wayland_protocols::wp::viewporter::client::{wp_viewport::WpViewport, wp_viewporter::WpViewporter};
use wayland_protocols_wlr::layer_shell::v1::client::{zwlr_layer_shell_v1 as shell, zwlr_layer_surface_v1 as layer};

/// Shared memory that grows as needed.
struct Shm {
    pool: wl_shm_pool::WlShmPool,
    fd: OwnedFd,
    map: *mut u8,
    len: usize,
}
impl Shm {
    fn new(shm: &wl_shm::WlShm, qh: &QueueHandle<State>, len: usize) -> Result<Shm, String> {
        let fd = unsafe { libc::memfd_create(c"rho-cursor".as_ptr(), libc::MFD_CLOEXEC) };
        if fd < 0 { return Err("memfd_create failed".into()) }
        let fd = unsafe { OwnedFd::from_raw_fd(fd) };
        let map = map(&fd, len)?;
        Ok(Shm { pool: shm.create_pool(fd.as_fd(), len as i32, qh, ()), fd, map, len })
    }
    fn grow(&mut self, len: usize) -> Result<(), String> {
        if len > self.len {
            let new = map(&self.fd, len)?;
            unsafe { libc::munmap(self.map.cast(), self.len) };
            (self.map, self.len) = (new, len);
            self.pool.resize(len as i32);
        }
        Ok(())
    }
    fn bytes(&mut self, len: usize) -> &mut [u8] {
        assert!(len <= self.len);
        unsafe { std::slice::from_raw_parts_mut(self.map, len) }
    }
}
impl Drop for Shm {
    fn drop(&mut self) {
        self.pool.destroy();
        unsafe { libc::munmap(self.map.cast(), self.len) };
    }
}
fn map(fd: &OwnedFd, len: usize) -> Result<*mut u8, String> {
    use std::os::fd::AsRawFd;
    let p = unsafe {
        if libc::ftruncate(fd.as_raw_fd(), len as i64) != 0 { return Err("out of shared memory".into()) }
        libc::mmap(std::ptr::null_mut(), len, libc::PROT_READ | libc::PROT_WRITE, libc::MAP_SHARED, fd.as_raw_fd(), 0)
    };
    if p == libc::MAP_FAILED { Err("mmap failed".into()) } else { Ok(p.cast()) }
}

/// A small surface with its own rotating buffers.
struct Sprite {
    surface: wl_surface::WlSurface,
    sub: wl_subsurface::WlSubsurface,
    view: WpViewport,
    slots: Vec<Shm>,
    shown: bool,
}

struct Output {
    global: u32,
    output: wl_output::WlOutput,
    name: Option<String>,
    screen: Option<Screen>,
}
struct Screen {
    mon: Monitor,
    surface: wl_surface::WlSurface,
    layer: layer::ZwlrLayerSurfaceV1,
    view: WpViewport,
    ready: bool,
    rho: Sprite,
    ember: Sprite,
}

pub struct State {
    compositor: Option<wl_compositor::WlCompositor>,
    subs: Option<wl_subcompositor::WlSubcompositor>,
    shm: Option<wl_shm::WlShm>,
    shell: Option<shell::ZwlrLayerShellV1>,
    viewporter: Option<WpViewporter>,
    outputs: Vec<Output>,
    /// Slots the compositor is still reading: (surface id, slot index).
    busy: Vec<(u32, usize)>,
    /// A frame callback has fired since the last commit.
    pub frame: bool,
}

pub struct Overlay {
    pub conn: Connection,
    queue: EventQueue<State>,
    pub state: State,
}

impl Overlay {
    pub fn new() -> Result<Overlay, String> {
        let conn = Connection::connect_to_env().map_err(|e| format!("no Wayland display: {e}"))?;
        let mut queue = conn.new_event_queue();
        conn.display().get_registry(&queue.handle(), ());
        let mut state = State { compositor: None, subs: None, shm: None, shell: None, viewporter: None, outputs: vec![], busy: vec![], frame: true };
        // Globals, then output names.
        for _ in 0..2 {
            queue.roundtrip(&mut state).map_err(|e| e.to_string())?;
        }
        if state.shell.is_none() || state.viewporter.is_none() || state.subs.is_none() || state.shm.is_none() || state.compositor.is_none() {
            return Err("the compositor lacks layer-shell or viewporter".into());
        }
        Ok(Overlay { conn, queue, state })
    }

    pub fn dispatch(&mut self) -> Result<(), String> {
        self.queue.dispatch_pending(&mut self.state).map_err(|e| e.to_string())?;
        self.queue.flush().map_err(|e| e.to_string())
    }
    /// Call when the socket is readable.
    pub fn receive(&mut self) -> Result<(), String> {
        if let Some(g) = self.queue.prepare_read() {
            match g.read() {
                Err(wayland_client::backend::WaylandError::Io(e)) if e.kind() == std::io::ErrorKind::WouldBlock => {}
                Err(e) => return Err(e.to_string()),
                Ok(_) => {}
            }
        }
        self.dispatch()
    }

    /// Creates, updates or drops screens to match Hyprland's monitors.
    pub fn sync(&mut self, mons: &[Monitor]) -> Result<(), String> {
        self.queue.roundtrip(&mut self.state).map_err(|e| e.to_string())?;
        let qh = self.queue.handle();
        for n in 0..self.state.outputs.len() {
            let mon = self.state.outputs[n].name.as_ref().and_then(|name| mons.iter().find(|m| m.name == *name)).cloned();
            match (self.state.outputs[n].screen.as_mut(), mon) {
                (Some(s), Some(m)) => s.mon = m,
                (None, Some(m)) => {
                    let s = self.state.screen(&qh, &self.state.outputs[n].output, m);
                    self.state.outputs[n].screen = Some(s);
                }
                (Some(_), None) => self.state.outputs[n].drop_screen(),
                (None, None) => {}
            }
        }
        self.queue.roundtrip(&mut self.state).map_err(|e| e.to_string())?;
        Ok(())
    }

    /// Whether Rho can really be drawn where the pointer is.
    pub fn covers(&self, p: P) -> bool {
        self.state.outputs.iter().filter_map(|o| o.screen.as_ref()).any(|s| s.ready && s.mon.contains(p))
    }

    /// Shows a frame. `ember` is (scene, hot spot), absent while the real arrow is visible.
    pub fn show(&mut self, rho: &Scene, ember: Option<(&Scene, P)>) -> Result<(), String> {
        let qh = self.queue.handle();
        let State { outputs, busy, shm, frame, .. } = &mut self.state;
        let shm = shm.as_ref().unwrap();
        for s in outputs.iter_mut().filter_map(|o| o.screen.as_mut()).filter(|s| s.ready) {
            let was = s.rho.shown || s.ember.shown;
            s.rho.draw(shm, busy, &qh, &s.mon, rho, (0.0, 0.0))?;
            if let Some((e, at)) = ember {
                s.ember.draw(shm, busy, &qh, &s.mon, e, at)?;
            } else {
                s.ember.hide();
            }
            if was || s.rho.shown || s.ember.shown {
                s.surface.frame(&qh, ());
                s.surface.commit();
                *frame = false;
            }
        }
        self.queue.flush().map_err(|e| e.to_string())
    }
}

impl Output {
    fn drop_screen(&mut self) {
        if let Some(s) = self.screen.take() {
            for p in [s.rho, s.ember] {
                p.view.destroy();
                p.sub.destroy();
                p.surface.destroy();
            }
            s.view.destroy();
            s.layer.destroy();
            s.surface.destroy();
        }
    }
}

impl State {
    fn sprite(&self, qh: &QueueHandle<State>, parent: &wl_surface::WlSurface, through: &wl_region::WlRegion) -> Sprite {
        let surface = self.compositor.as_ref().unwrap().create_surface(qh, ());
        surface.set_input_region(Some(through));
        let sub = self.subs.as_ref().unwrap().get_subsurface(&surface, parent, qh, ());
        let view = self.viewporter.as_ref().unwrap().get_viewport(&surface, qh, ());
        Sprite { surface, sub, view, slots: vec![], shown: false }
    }

    fn screen(&self, qh: &QueueHandle<State>, output: &wl_output::WlOutput, mon: Monitor) -> Screen {
        let comp = self.compositor.as_ref().unwrap();
        let surface = comp.create_surface(qh, ());
        // An empty input region lets every click through.
        let none = comp.create_region(qh, ());
        surface.set_input_region(Some(&none));
        let layer = self.shell.as_ref().unwrap().get_layer_surface(&surface, Some(output), shell::Layer::Overlay, "rho-cursor".into(), qh, ());
        layer.set_anchor(layer::Anchor::all());
        layer.set_exclusive_zone(-1);
        let view = self.viewporter.as_ref().unwrap().get_viewport(&surface, qh, ());
        let rho = self.sprite(qh, &surface, &none);
        let ember = self.sprite(qh, &surface, &none);
        surface.commit();
        none.destroy();
        Screen { mon, surface, layer, view, ready: false, rho, ember }
    }

    fn configured(&mut self, layer: &layer::ZwlrLayerSurfaceV1, serial: u32, w: u32, h: u32, qh: &QueueHandle<State>) {
        let shm = self.shm.as_ref().unwrap();
        let Some(o) = self.outputs.iter_mut().find(|o| o.screen.as_ref().is_some_and(|s| s.layer == *layer)) else { return };
        let Some(s) = o.screen.as_mut() else { return };
        layer.ack_configure(serial);
        s.view.set_destination(w.max(1) as i32, h.max(1) as i32);
        if !s.ready {
            // One transparent pixel, stretched over the screen.
            let Ok(px) = Shm::new(shm, qh, 4) else {
                // Never shown, so not usable. The main loop notices and builds a new one.
                o.drop_screen();
                return;
            };
            let b = px.pool.create_buffer(0, 1, 1, 4, wl_shm::Format::Argb8888, qh, (0, 0));
            s.surface.attach(Some(&b), 0, 0);
            s.surface.damage_buffer(0, 0, 1, 1);
            s.ready = true;
        }
        s.surface.commit();
    }
}

/// The part of a world rectangle that falls on a monitor, in whole logical pixels relative to
/// it. Cutting to the monitor also bounds the buffer size.
fn visible(b: (f32, f32, f32, f32), mon: &Monitor) -> Option<(f32, f32, f32, f32)> {
    let (x0, y0) = ((b.0 - mon.x - 1.0).floor().max(0.0), (b.1 - mon.y - 1.0).floor().max(0.0));
    let (x1, y1) = ((b.2 - mon.x + 1.0).ceil().min(mon.w.ceil()), (b.3 - mon.y + 1.0).ceil().min(mon.h.ceil()));
    (x1 > x0 && y1 > y0).then_some((x0, y0, x1, y1))
}

impl Sprite {
    fn hide(&mut self) {
        if self.shown {
            self.surface.attach(None, 0, 0);
            self.surface.commit();
            self.shown = false;
        }
    }

    fn draw(&mut self, shm: &wl_shm::WlShm, busy: &mut Vec<(u32, usize)>, qh: &QueueHandle<State>, mon: &Monitor, scene: &Scene, at: P) -> Result<(), String> {
        let Some(b) = scene.bounds() else { return Ok(()) };
        let Some((x0, y0, x1, y1)) = visible((b.0 + at.0, b.1 + at.1, b.2 + at.0, b.3 + at.1), mon) else {
            self.hide();
            return Ok(());
        };
        let (w, h) = (x1 - x0, y1 - y0);
        let id = self.surface.id().protocol_id();
        let Some(slot) = (0..4).find(|s| !busy.contains(&(id, *s))) else { return Ok(()) };
        let (pw, ph) = ((w * mon.scale).round().max(1.0) as u32, (h * mon.scale).round().max(1.0) as u32);
        let len = (pw * ph * 4) as usize;
        while self.slots.len() <= slot {
            self.slots.push(Shm::new(shm, qh, len.max(1 << 16))?);
        }
        let mem = &mut self.slots[slot];
        mem.grow(len)?;
        let bytes = mem.bytes(len);
        bytes.fill(0);
        let mut pm = PixmapMut::from_bytes(bytes, pw, ph).ok_or("bad buffer size")?;
        scene.paint(&mut pm, (x0 + mon.x - at.0, y0 + mon.y - at.1), mon.scale);
        // tiny-skia writes RGBA, Wayland wants BGRA.
        for px in bytes.chunks_exact_mut(4) {
            px.swap(0, 2);
        }
        let buf = mem.pool.create_buffer(0, pw as i32, ph as i32, pw as i32 * 4, wl_shm::Format::Argb8888, qh, (id, slot));
        busy.push((id, slot));
        self.surface.attach(Some(&buf), 0, 0);
        self.surface.damage_buffer(0, 0, pw as i32, ph as i32);
        self.view.set_destination(w as i32, h as i32);
        self.sub.set_position(x0 as i32, y0 as i32);
        self.surface.commit();
        self.shown = true;
        Ok(())
    }
}

impl Dispatch<wl_registry::WlRegistry, ()> for State {
    fn event(st: &mut Self, reg: &wl_registry::WlRegistry, e: wl_registry::Event, _: &(), _: &Connection, qh: &QueueHandle<Self>) {
        match e {
            wl_registry::Event::Global { name, interface, version } => match interface.as_str() {
                "wl_compositor" => st.compositor = Some(reg.bind(name, version.min(4), qh, ())),
                "wl_subcompositor" => st.subs = Some(reg.bind(name, 1, qh, ())),
                "wl_shm" => st.shm = Some(reg.bind(name, 1, qh, ())),
                "zwlr_layer_shell_v1" => st.shell = Some(reg.bind(name, version.min(3), qh, ())),
                "wp_viewporter" => st.viewporter = Some(reg.bind(name, 1, qh, ())),
                "wl_output" if version >= 4 => st.outputs.push(Output { global: name, output: reg.bind(name, 4, qh, name), name: None, screen: None }),
                _ => {}
            },
            wl_registry::Event::GlobalRemove { name } => {
                st.outputs.iter_mut().filter(|o| o.global == name).for_each(|o| o.drop_screen());
                st.outputs.retain(|o| o.global != name);
            }
            _ => {}
        }
    }
}
impl Dispatch<wl_output::WlOutput, u32> for State {
    fn event(st: &mut Self, _: &wl_output::WlOutput, e: wl_output::Event, global: &u32, _: &Connection, _: &QueueHandle<Self>) {
        let wl_output::Event::Name { name } = e else { return };
        if let Some(o) = st.outputs.iter_mut().find(|o| o.global == *global) { o.name = Some(name) }
    }
}
impl Dispatch<layer::ZwlrLayerSurfaceV1, ()> for State {
    fn event(st: &mut Self, l: &layer::ZwlrLayerSurfaceV1, e: layer::Event, _: &(), _: &Connection, qh: &QueueHandle<Self>) {
        match e {
            layer::Event::Configure { serial, width, height } => st.configured(l, serial, width, height, qh),
            layer::Event::Closed => {
                if let Some(o) = st.outputs.iter_mut().find(|o| o.screen.as_ref().is_some_and(|s| s.layer == *l)) { o.drop_screen() }
            }
            _ => {}
        }
    }
}
impl Dispatch<wl_buffer::WlBuffer, (u32, usize)> for State {
    fn event(st: &mut Self, b: &wl_buffer::WlBuffer, e: wl_buffer::Event, slot: &(u32, usize), _: &Connection, _: &QueueHandle<Self>) {
        if let wl_buffer::Event::Release = e {
            st.busy.retain(|s| s != slot);
            b.destroy();
        }
    }
}
impl Dispatch<wl_callback::WlCallback, ()> for State {
    fn event(st: &mut Self, _: &wl_callback::WlCallback, _: wl_callback::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        st.frame = true;
    }
}
delegate_noop!(State: ignore wl_compositor::WlCompositor);
delegate_noop!(State: ignore wl_subcompositor::WlSubcompositor);
delegate_noop!(State: ignore wl_subsurface::WlSubsurface);
delegate_noop!(State: ignore wl_surface::WlSurface);
delegate_noop!(State: ignore wl_region::WlRegion);
delegate_noop!(State: ignore wl_shm::WlShm);
delegate_noop!(State: ignore wl_shm_pool::WlShmPool);
delegate_noop!(State: ignore shell::ZwlrLayerShellV1);
delegate_noop!(State: ignore WpViewporter);
delegate_noop!(State: ignore WpViewport);

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn huge_scenes_are_cut_to_the_monitor_not_dropped() {
        let mon = Monitor { name: "A".into(), x: 1000.0, y: 0.0, w: 1440.0, h: 900.0, scale: 2.0 };
        assert_eq!(visible((-500.0, 100.0, 9000.0, 300.0), &mon), Some((0.0, 99.0, 1440.0, 301.0)));
        assert_eq!(visible((1100.5, 50.0, 1200.0, 60.0), &mon), Some((99.0, 49.0, 201.0, 61.0)));
        assert_eq!(visible((0.0, 0.0, 900.0, 300.0), &mon), None);
    }
}
