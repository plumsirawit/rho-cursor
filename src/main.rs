//! Rho, The Recurrent Dragon, as a Hyprland cursor.

mod art;
mod brain;
mod hypr;
mod knot;
mod overlay;
mod rig;
mod sheet;
mod touch;

use brain::{Brain, Input};
use hypr::{Event, Hypr};
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const HELP: &str = "\
Rho, The Recurrent Dragon, as your Hyprland cursor.

usage: rho-cursor [command] [options]

commands:
  run      start Rho (default)
  toggle   start Rho, or send him home if he is already out
  quit     send Rho home and bring the normal pointer back
  sheet F  draw every reaction to F (a PNG)

options:
  --size N        height in pixels, 60 to 400 (default 120)
  --keep-pointer  keep the normal pointer; Rho just follows it
  --no-sleep      never doze off
  --no-volume     ignore volume changes";

struct Options {
    size: f32,
    keep: bool,
    sleep: bool,
    volume: bool,
}

fn main() {
    if let Err(e) = start() {
        eprintln!("rho-cursor: {e}");
        std::process::exit(1);
    }
}

fn start() -> Result<(), String> {
    let mut o = Options { size: 120.0, keep: false, sleep: true, volume: true };
    let mut words = vec![];
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "-h" | "--help" => {
                println!("{HELP}");
                return Ok(());
            }
            "--size" => {
                o.size = args.next().and_then(|v| v.parse().ok()).filter(|v| (60.0..=400.0).contains(v)).ok_or("--size needs a number from 60 to 400")?
            }
            "--keep-pointer" => o.keep = true,
            "--no-sleep" => o.sleep = false,
            "--no-volume" => o.volume = false,
            _ if a.starts_with('-') => return Err(format!("unknown option {a}\n\n{HELP}")),
            _ => words.push(a),
        }
    }
    let words: Vec<&str> = words.iter().map(|s| s.as_str()).collect();
    match words[..] {
        [] | ["run"] => run(o),
        ["toggle"] => if quit()? { Ok(()) } else { run(o) },
        ["quit"] => {
            quit()?;
            // Also covers an instance that was killed hard.
            Hypr::connect()?.uninstall(None)
        }
        ["sheet", path] => sheet::write(path, o.size, 2.0),
        ["__guard", id] => guard(id.parse().map_err(|_| "bad id")?),
        _ => Err(format!("unknown command\n\n{HELP}")),
    }
}

/// One Rho per compositor. The lock file holds his pid.
fn lock_file() -> Result<File, String> {
    let dir = std::env::var("XDG_RUNTIME_DIR").map_err(|_| "XDG_RUNTIME_DIR is not set")?;
    let display = std::env::var("WAYLAND_DISPLAY").unwrap_or_default().replace('/', "_");
    File::options().read(true).write(true).create(true).truncate(false).open(format!("{dir}/rho-cursor-{display}.lock")).map_err(|e| format!("lock file: {e}"))
}
fn try_lock(f: &File) -> bool {
    unsafe { libc::flock(f.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) == 0 }
}

/// Stops a running Rho; false if there was none.
fn quit() -> Result<bool, String> {
    let mut f = lock_file()?;
    if try_lock(&f) { return Ok(false) }
    let mut pid = String::new();
    f.read_to_string(&mut pid).map_err(|e| e.to_string())?;
    let pid: i32 = pid.trim().parse().map_err(|_| "cannot tell which process to stop")?;
    unsafe { libc::kill(pid, libc::SIGTERM) };
    for _ in 0..100 {
        if try_lock(&f) { return Ok(true) }
        std::thread::sleep(Duration::from_millis(10));
    }
    Err(format!("process {pid} did not stop"))
}

/// Runs beside Rho and waits for him to go, however that happens, then restores the pointer.
/// Without this a crash would leave the desktop with no visible pointer at all.
fn guard(id: u32) -> Result<(), String> {
    unsafe {
        for s in [libc::SIGTERM, libc::SIGINT, libc::SIGHUP] {
            libc::signal(s, libc::SIG_IGN);
        }
    }
    let _ = std::io::stdin().read_to_end(&mut vec![]);
    let hypr = Hypr::connect()?;
    // Hyprland may be too busy to answer right now; keep at it for as long as it exists.
    while let Err(e) = hypr.uninstall(Some(id)) {
        if e.starts_with(hypr::REFUSED) { return Err(e) }
        if !hypr.running() { break }
        std::thread::sleep(Duration::from_millis(500));
    }
    Ok(())
}

/// Sends the volume, as text lines, whenever it changes.
fn watch_volume() -> std::io::Result<UnixStream> {
    let (mut tx, rx) = UnixStream::pair()?;
    rx.set_nonblocking(true)?;
    let get = || {
        let o = Command::new("wpctl").args(["get-volume", "@DEFAULT_AUDIO_SINK@"]).output().ok()?;
        let s = String::from_utf8_lossy(&o.stdout).to_string();
        let v: f32 = s.split_whitespace().nth(1)?.parse().ok()?;
        Some((v, s.contains("MUTED")))
    };
    let mut cmd = Command::new("pactl");
    cmd.arg("subscribe").env("LC_ALL", "C").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    std::thread::spawn(move || {
        // Dies with this thread, so with Rho.
        unsafe { cmd.pre_exec(|| { libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM); Ok(()) }) };
        let Ok(mut child) = cmd.spawn() else { return };
        let mut last = get();
        for line in BufReader::new(child.stdout.take().unwrap()).lines().map_while(Result::ok) {
            if !line.contains("'change' on sink #") { continue }
            let now = get();
            if now != last {
                last = now;
                let Some((v, muted)) = now else { continue };
                if writeln!(tx, "{}", if muted { 0.0 } else { v }).is_err() { break }
            }
        }
        let _ = child.kill();
        let _ = child.wait();
    });
    Ok(rx)
}

fn run(o: Options) -> Result<(), String> {
    let mut lock = lock_file()?;
    if !try_lock(&lock) { return Err("Rho is already out (try: rho-cursor quit)".into()) }
    let id = std::process::id();
    lock.set_len(0).and_then(|_| write!(lock, "{id}")).map_err(|e| e.to_string())?;

    let hypr = Hypr::connect()?;
    let mons = hypr.monitors().ok_or("Hyprland does not report its monitors")?;
    let mut at = hypr.pointer().ok_or("Hyprland does not report the pointer position")?;
    let mut overlay = overlay::Overlay::new()?;
    overlay.sync(&mons)?;
    let mut events = hypr.events().map_err(|e| format!("event socket: {e}"))?;

    // The guard's stdin closes when this process ends for any reason.
    let _guard = Command::new(std::env::current_exe().map_err(|e| e.to_string())?)
        .args(["__guard", &id.to_string()])
        .stdin(Stdio::piped())
        .process_group(0)
        .spawn()
        .map_err(|e| format!("guard: {e}"))?;
    // The arrow is hidden only once Rho is known to be visible in its place; see the loop.
    let mut hidden = false;
    hypr.install(id, hidden)?;
    let mut misses = 0;
    // When to look at the monitors again, if at all.
    let mut refresh: Option<Instant> = None;
    let soon = || Some(Instant::now() + Duration::from_millis(500));

    let mut volume = if o.volume { watch_volume().ok() } else { None };
    let mut touch = touch::Touch::open();
    eprintln!("rho-cursor: Rho is out. Touchpad scrolling: {}", if touch.count() > 0 { "on" } else { "off (see README)" });

    let rig = rig::Rig::new();
    let mut brain = Brain::new(o.size, at);
    if !o.sleep { brain.sleep_after = None }
    let ember = [false, true].map(|p| rig::ember(rig::ember_size(o.size), p));
    let mut input = Input { p: at, ..Input::default() };
    // A press and release inside one frame must still show as a press.
    let mut held = [false; 3];
    let (mut stepped, mut drawn) = (Instant::now(), Instant::now() - Duration::from_secs(1));

    loop {
        // While calm he is drawn less often, but the pointer is still checked quickly.
        let pace = brain.pace();
        let gap = if pace > 0.0 { Duration::from_secs_f32(1.0 / pace) } else { Duration::ZERO };
        let check = if !overlay.covers(at) { Duration::from_millis(50) } else if pace > 0.0 { Duration::from_millis(if pace < 15.0 { 33 } else { 16 }) } else { Duration::from_millis(1) };
        let wait = if overlay.state.frame { check.saturating_sub(stepped.elapsed()) } else { Duration::from_millis(100) };

        overlay.dispatch()?;
        let mut fds: Vec<RawFd> = vec![overlay.conn.backend().poll_fd().as_raw_fd(), events.s.as_raw_fd()];
        fds.extend(volume.iter().map(|v| v.as_raw_fd()));
        fds.extend(touch.fds());
        let mut polls: Vec<libc::pollfd> = fds.iter().map(|fd| libc::pollfd { fd: *fd, events: libc::POLLIN, revents: 0 }).collect();
        if unsafe { libc::poll(polls.as_mut_ptr(), polls.len() as _, wait.as_micros().div_ceil(1000) as i32) } > 0 {
            if polls[0].revents != 0 { overlay.receive()? }
            if polls[1].revents != 0 {
                for e in events.read().map_err(|_| "Hyprland closed the connection")? {
                    match e {
                        Event::Press(b) => { input.press[b] += 1; held[b] = true }
                        Event::Release(b) => held[b] = false,
                        Event::Scroll(s) => input.scroll += s,
                        Event::WindowOpened => input.opened = true,
                        // A reload forgets runtime binds and settings.
                        Event::Reloaded => {
                            hypr.install(id, hidden)?;
                            refresh = Some(Instant::now());
                        }
                        Event::Monitors => refresh = Some(Instant::now()),
                    }
                }
            }
            if let Some(v) = &mut volume {
                let mut buf = [0u8; 256];
                match v.read(&mut buf) {
                    Ok(0) => volume = None,
                    Ok(n) => {
                        if let Some(x) = String::from_utf8_lossy(&buf[..n]).lines().last().and_then(|l| l.parse().ok()) { input.volume = Some(x) }
                    }
                    Err(_) => {}
                }
            }
            input.scroll += touch.read();
        }

        // No callback for a while means nothing is being shown (locked, screen off): idle along slowly.
        if !overlay.state.frame && drawn.elapsed() < Duration::from_millis(500) { continue }
        if stepped.elapsed() < check { continue }
        match hypr.pointer() {
            Some(p) => (at, misses) = (p, 0),
            None => misses += 1,
        }
        if refresh.is_none() && !overlay.covers(at) { refresh = soon() }
        if refresh.is_some_and(|t| t <= Instant::now()) {
            // Without an answer the current screens stay, and it is asked again.
            refresh = match hypr.monitors() {
                Some(mons) => {
                    overlay.sync(&mons)?;
                    None
                }
                None => soon(),
            };
        }
        // There must always be a truthful pointer: the ember, or else the real arrow.
        let hide = !o.keep && misses < 3 && overlay.covers(at);
        if hide != hidden {
            match hypr.install(id, hide) {
                Ok(()) => hidden = hide,
                Err(e) if e.starts_with(hypr::REFUSED) => return Err(e),
                Err(_) => {} // busy; tried again next time round
            }
        }
        let news = at != input.p || held != input.held || input.press != [0; 3] || input.scroll != 0.0 || input.volume.is_some() || input.opened;
        if !news && drawn.elapsed() < gap {
            stepped = Instant::now();
            continue;
        }
        input.p = at;
        input.held = held;
        // The brain clamps long gaps, so give it calm frames in full-length pieces.
        let mut dt = drawn.elapsed().as_secs_f32().min(1.0);
        let mut pose = brain.step(dt.min(0.05), &input);
        input = Input { p: at, held, ..Input::default() };
        while { dt -= 0.05; dt > 0.001 } { pose = brain.step(dt.min(0.05), &input) }
        stepped = Instant::now();
        drawn = stepped;
        let pressed = held.iter().any(|h| *h);
        overlay.show(&rig.draw(&pose), (hidden && misses < 3).then(|| (&ember[pressed as usize], at)))?;
    }
}
