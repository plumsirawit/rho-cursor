//! `rho-cursor sheet out.png`: every reaction on one picture, played through the real brain.

use crate::brain::{Brain, Input};
use crate::rig::{ember, ember_size, Rig, P};
use resvg::tiny_skia::{Color, Pixmap, PixmapPaint, Transform};

type Script = Box<dyn Fn(usize) -> Input>;

pub fn scripts() -> Vec<(&'static str, usize, Script)> {
    let at = |p: P| Input { p, ..Input::default() };
    let still = move |_: usize| at((0.0, 0.0));
    let run = move |vx: f32, vy: f32| move |n: usize| at((n as f32 * vx, n as f32 * vy));
    let click = move |b: usize| {
        move |n: usize| {
            let mut i = at((0.0, 0.0));
            i.press[b] = (n == 60) as u32;
            i.held[b] = n >= 60;
            i
        }
    };
    vec![
        ("idle", 60, Box::new(still)),
        ("run right", 60, Box::new(run(11.0, 0.0))),
        ("run left+up", 60, Box::new(run(-9.0, -7.0))),
        ("run down", 60, Box::new(run(1.0, 11.0))),
        ("start running", 9, Box::new(run(10.0, 2.0))),
        ("settling", 75, Box::new(move |n| at((n.min(60) as f32 * 11.0, 0.0)))),
        ("left click", 65, Box::new(click(0))),
        ("right click", 65, Box::new(click(1))),
        ("middle click", 65, Box::new(click(2))),
        ("drag", 60, Box::new(move |n| { let mut i = at((n as f32 * 3.0, 0.0)); i.press[0] = (n == 0) as u32; i.held[0] = true; i })),
        ("scroll", 40, Box::new(move |n| { let mut i = at((0.0, 0.0)); i.scroll = (n % 6 == 0) as u32 as f32; i })),
        ("window opens", 20, Box::new(move |n| { let mut i = at((0.0, 0.0)); i.opened = n == 0; i })),
        ("shake gently", 110, Box::new(move |n| at((35.0 * ((n as f32) * 0.35).sin() * (n < 90) as u32 as f32, 0.0)))),
        ("shake hard", 100, Box::new(move |n| at((130.0 * ((n as f32) * 0.42).sin() * (n < 70) as u32 as f32, 0.0)))),
        ("volume", 90, Box::new(move |n| { let mut i = at((0.0, 0.0)); i.volume = (n == 60).then_some(0.8); i })),
        ("asleep", 60 * 47, Box::new(still)),
    ]
}

pub fn write(path: &str, size: f32, scale: f32) -> Result<(), String> {
    let rig = Rig::new();
    let (cols, cell) = (4, (size * 2.6, size * 2.0));
    let list = scripts();
    let rows = list.len().div_ceil(cols);
    let mut pm = Pixmap::new((cell.0 * cols as f32 * scale) as u32, (cell.1 * rows as f32 * scale) as u32).ok_or("sheet too large")?;
    pm.fill(Color::from_rgba8(0xe8, 0xeb, 0xef, 255));
    for (n, (name, frames, script)) in list.iter().enumerate() {
        let mut b = Brain::new(size, script(0).p);
        let mut pose = b.step(1.0 / 60.0, &script(0));
        for f in 1..=*frames {
            pose = b.step(1.0 / 60.0, &script(f));
        }
        let scene = rig.draw(&pose);
        let r = scene.bounds().ok_or("empty scene")?;
        let c = (cell.0 * ((n % cols) as f32 + 0.5), cell.1 * ((n / cols) as f32 + 0.5));
        let origin = ((r.0 + r.2) / 2.0 - c.0, (r.1 + r.3) / 2.0 - c.1);
        scene.paint(&mut pm.as_mut(), origin, scale);
        let mut e = Pixmap::new((40.0 * scale) as u32, (40.0 * scale) as u32).unwrap();
        ember(ember_size(size), false).paint(&mut e.as_mut(), (-4.0, -4.0), scale);
        let at = ((pose.pointer.0 - origin.0 - 4.0) * scale, (pose.pointer.1 - origin.1 - 4.0) * scale);
        pm.draw_pixmap(at.0 as i32, at.1 as i32, e.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
        println!("{:>2}. {name}: {:?}", n + 1, b.act);
    }
    pm.save_png(path).map_err(|e| e.to_string())
}
