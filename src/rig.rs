//! Rho's body and how a pose becomes paint.
//!
//! The prototype is one ribbon tied into a ρ. Here that ribbon is a list of tangent angles
//! along a centreline. Every pose (the knot, a trailing rope, a wheel, a sleeping spiral...)
//! is such a list, so mixing angles and re-integrating makes Rho really coil and uncoil
//! without ever changing thickness or tearing.
//!
//! Units are prototype SVG units, relative to the joint where the neck meets the head, with
//! Rho facing right. Mirroring for left-facing happens at the very end.

use crate::art::{paint, solid, Art, Ink, Shape};
use crate::knot;
use resvg::tiny_skia::{
    Color, FillRule, GradientStop, LineCap, LineJoin, LinearGradient, Paint, Path, PathBuilder, PixmapMut, Point, RadialGradient, Rect, SpreadMode,
    Stroke, Transform,
};
use std::f32::consts::{FRAC_PI_2, PI, TAU};
use std::rc::Rc;

pub type P = (f32, f32);
pub use crate::knot::N;
/// Height of the prototype drawing; `size` pixels map to this.
pub const HEIGHT: f32 = 576.0;
const JOINT: P = knot::CENTRE[0];
const LINE: f32 = 3.3;
/// Longest reach of a paw, and how far click sparks may be before they are left behind.
const ARM: f32 = 420.0;
const SPARKS: f32 = 900.0;
const DARK: u32 = 0x3b2922;
/// Rope length while running, in units.
pub const TRAIL_LEN: f32 = 980.0;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Eyes {
    Open,
    Happy,
    Closed,
    Swirl,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Mix {
    pub trail: f32,
    pub ring: f32,
    pub spiral: f32,
    pub sprawl: f32,
}
impl Mix {
    fn knot(&self) -> f32 {
        (1.0 - self.trail - self.ring - self.spiral - self.sprawl).max(0.0)
    }
    /// Offset from the pointer to the head joint, right-facing, in units.
    ///
    /// `ember` is the width of the pointer marker, which hangs down-right of the hot spot and
    /// would cover the face when Rho looks left.
    pub fn root(&self, head: f32, ember: f32) -> P {
        let tip = rot((158.0, -30.0), head);
        let all = [
            (self.knot(), (-150.0, 82.0)),
            (self.trail, (-tip.0, -tip.1)),
            (self.ring, (-140.0, 218.0 - ring_radius())),
            (self.spiral, (-170.0, 235.0)),
            (self.sprawl, (-165.0, 150.0)),
        ];
        all.iter().fold((-ember, 0.0), |a, (w, p)| (a.0 + w * p.0, a.1 + w * p.1))
    }
}

/// Everything the renderer needs for one frame. World coordinates are logical pixels.
#[derive(Clone, Debug)]
pub struct Pose {
    pub root: P,
    pub pointer: P,
    /// Pixels per unit.
    pub k: f32,
    /// 1 = right, -1 = left; passes through 0 when turning around.
    pub facing: f32,
    pub mix: Mix,
    /// Head tilt in radians, positive = nose down.
    pub head: f32,
    /// Wheel rotation, radians.
    pub roll: f32,
    pub time: f32,
    /// The rope dragged behind the head, world coordinates, N+1 points.
    pub rope: Vec<P>,
    /// 0 = paw resting, 1 = paw on the pointer. [near, far]
    pub reach: [f32; 2],
    pub eyes: Eyes,
    pub blink: f32,
    /// Mouth opening, 0..1.
    pub mouth: f32,
    pub flame: f32,
    pub sway: f32,
    pub fx: Vec<Fx>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Fx {
    /// Click marks around a world point; age 0..1.
    Sparks(P, f32),
    Hearts(f32),
    Stars(f32),
    Zzz(f32),
    /// Fire from the mouth; (age 0..1, loudness 0..1)
    Breath(f32, f32),
    /// The RAWR! bubble; (age 0..1, loudness)
    Bubble(f32, f32),
}

pub fn rot(p: P, a: f32) -> P {
    let (s, c) = a.sin_cos();
    (p.0 * c - p.1 * s, p.0 * s + p.1 * c)
}
pub fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}
fn lerp2(a: P, b: P, t: f32) -> P {
    (lerp(a.0, b.0, t), lerp(a.1, b.1, t))
}
fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}
/// Height of the wheel's centre relative to the joint (it sits above).
fn ring_radius() -> f32 {
    -RING_LEN / TAU
}
const RING_LEN: f32 = 1300.0;

/// A rest shape: tangent angle per segment plus total length.
struct Shape0 {
    angle: Vec<f32>,
    len: f32,
}

fn resample(pts: &[P]) -> Shape0 {
    let mut acc = vec![0.0f32];
    for w in pts.windows(2) {
        acc.push(acc.last().unwrap() + (w[1].0 - w[0].0).hypot(w[1].1 - w[0].1));
    }
    let len = *acc.last().unwrap();
    let at = |d: f32| {
        let i = acc.partition_point(|a| *a <= d).clamp(1, pts.len() - 1);
        lerp2(pts[i - 1], pts[i], ((d - acc[i - 1]) / (acc[i] - acc[i - 1]).max(1e-6)).clamp(0.0, 1.0))
    };
    let mut angle = Vec::with_capacity(N);
    let mut prev = PI;
    for i in 0..N {
        let (a, b) = (at(len * i as f32 / N as f32), at(len * (i + 1) as f32 / N as f32));
        let raw = (b.1 - a.1).atan2(b.0 - a.0);
        prev += wrap(raw - prev);
        angle.push(prev);
    }
    Shape0 { angle, len }
}
pub fn wrap(a: f32) -> f32 {
    (a + PI).rem_euclid(TAU) - PI
}

pub struct Rig {
    pub art: Art,
    knot: Shape0,
    ring: Shape0,
    spiral: Shape0,
    sprawl: Shape0,
}

/// A drawing command in world pixels.
pub struct Cmd {
    path: Rc<Path>,
    paint: Paint<'static>,
    ink: Ink,
    ts: Transform,
}
#[derive(Default)]
pub struct Scene {
    cmds: Vec<Cmd>,
}
impl Scene {
    fn fill(&mut self, path: Option<Path>, paint: Paint<'static>, ts: Transform) {
        if let Some(p) = path {
            self.cmds.push(Cmd { path: Rc::new(p), paint, ink: Ink::Fill(FillRule::Winding), ts });
        }
    }
    fn line(&mut self, path: Option<Path>, paint: Paint<'static>, width: f32, ts: Transform) {
        if let Some(p) = path {
            let s = Stroke { width, line_cap: LineCap::Round, line_join: LineJoin::Round, ..Stroke::default() };
            self.cmds.push(Cmd { path: Rc::new(p), paint, ink: Ink::Line(s), ts });
        }
    }
    fn art(&mut self, shapes: &[Shape], ts: Transform, skip: &[&str]) {
        for s in shapes.iter().filter(|s| !skip.contains(&s.id.as_str())) {
            self.cmds.push(Cmd { path: s.path.clone(), paint: s.paint.clone(), ink: s.ink.clone(), ts });
        }
    }
    /// World-pixel bounding box: (left, top, right, bottom).
    pub fn bounds(&self) -> Option<(f32, f32, f32, f32)> {
        let mut b: Option<(f32, f32, f32, f32)> = None;
        for c in &self.cmds {
            let r = c.path.bounds();
            let pad = if let Ink::Line(s) = &c.ink { s.width * 0.5 } else { 0.0 };
            for (x, y) in [(r.left() - pad, r.top() - pad), (r.right() + pad, r.top() - pad), (r.left() - pad, r.bottom() + pad), (r.right() + pad, r.bottom() + pad)] {
                let mut p = Point::from_xy(x, y);
                c.ts.map_point(&mut p);
                let o = b.unwrap_or((p.x, p.y, p.x, p.y));
                b = Some((o.0.min(p.x), o.1.min(p.y), o.2.max(p.x), o.3.max(p.y)));
            }
        }
        b
    }
    /// Paints with world point `origin` at the pixmap's corner.
    pub fn paint(&self, pm: &mut PixmapMut, origin: P, scale: f32) {
        let view = Transform::from_row(scale, 0.0, 0.0, scale, -origin.0 * scale, -origin.1 * scale);
        for c in &self.cmds {
            let ts = view.pre_concat(c.ts);
            match &c.ink {
                Ink::Fill(rule) => pm.fill_path(&c.path, &c.paint, *rule, ts, None),
                Ink::Line(s) => pm.stroke_path(&c.path, &c.paint, s, ts, None),
            }
        }
    }
}

struct Body {
    pts: Vec<P>,
    normal: Vec<P>,
    half: Vec<f32>,
    /// Two cream bands, as (low, high) fractions of the half-width; -1 = left of travel.
    belly: [Vec<P>; 2],
    layer: Vec<i32>,
}

impl Rig {
    pub fn new() -> Rig {
        let circle: Vec<P> = (0..=200)
            .map(|i| {
                let a = FRAC_PI_2 + i as f32 / 200.0 * (TAU - 0.16);
                (a.cos() * 200.0, a.sin() * 200.0)
            })
            .collect();
        let mut coil = vec![];
        for i in 0..=400 {
            let turn = i as f32 / 400.0 * 1.93;
            let (a, r) = (FRAC_PI_2 + turn * TAU, 52.0 + 76.0 * turn);
            coil.push((a.cos() * r, a.sin() * r));
        }
        let limp: Vec<P> = (0..=100).map(|i| i as f32 / 100.0).map(|t| (-t * 620.0, (t * 11.0).sin() * 62.0 * smooth(0.0, 0.2, t) + t * 30.0)).collect();
        let mut ring = resample(&circle);
        ring.len = RING_LEN;
        Rig { art: Art::load(), knot: resample(&knot::CENTRE), ring, spiral: resample(&coil), sprawl: resample(&limp) }
    }

    fn body(&self, p: &Pose) -> Body {
        let (m, kn) = (&p.mix, p.mix.knot());
        let side = if p.facing < 0.0 { -1.0 } else { 1.0 };
        // The rope's own angles, seen from Rho's right-facing frame.
        let mut trail = vec![PI; N];
        let mut prev = PI;
        for (i, (out, ab)) in trail.iter_mut().zip(p.rope.windows(2)).enumerate() {
            let (a, b) = (ab[0], ab[1]);
            prev += wrap((b.1 - a.1).atan2((b.0 - a.0) * side) - prev);
            let s = i as f32 / N as f32;
            *out = prev + 0.62 * smooth(0.0, 0.3, s) * (s * 15.0 - p.time * 11.0).sin();
        }
        let len = kn * self.knot.len + m.trail * TRAIL_LEN + m.ring * self.ring.len + m.spiral * self.spiral.len + m.sprawl * self.sprawl.len;
        let step = len / N as f32;
        let (mut pts, mut angle) = (vec![(0.0, 0.0)], vec![]);
        for i in 0..N {
            let s = i as f32 / N as f32;
            // Idle life: the tail sways, the neck breathes.
            let sway = p.sway * (smooth(0.86, 1.0, s) * 0.12 * (p.time * 1.9).sin() + (1.0 - smooth(0.0, 0.12, s)) * 0.03 * (p.time * 2.3).sin());
            let a = kn * (self.knot.angle[i] + sway)
                + m.trail * trail[i]
                + m.ring * self.ring.angle[i]
                + m.spiral * (self.spiral.angle[i] + 0.4 * sway)
                + m.sprawl * (self.sprawl.angle[i] + 0.1 * (p.time * 9.0 + s * 9.0).sin());
            let l = pts[i];
            pts.push((l.0 + a.cos() * step, l.1 + a.sin() * step));
            angle.push(a);
        }
        let flat = lerp(1.0, 0.74, m.spiral);
        let mut b = Body { pts: vec![], normal: vec![], half: vec![], belly: [vec![], vec![]], layer: vec![] };
        for i in 0..=N {
            let s = i as f32 / N as f32;
            let a = if i == 0 { angle[0] } else if i == N { angle[N - 1] } else { (angle[i - 1] + angle[i]) * 0.5 };
            b.pts.push((pts[i].0, pts[i].1 * flat));
            b.normal.push((-a.sin(), a.cos() * flat)); // right of travel, y down
            // Uncoiled, the neck slips in under the chin and the body tapers evenly.
            let chin = lerp(0.55, 1.0, smooth(0.0, 0.05, s));
            let wheel_w = 37.0 * chin * (1.0 - smooth(0.86, 1.02, s).powf(1.3));
            let rope_w = 35.0 * chin * (1.0 - s.powf(2.4));
            let free = lerp(wheel_w, rope_w, (m.trail + m.sprawl + m.ring * 0.6 + m.spiral * 0.4).min(1.0));
            b.half.push(lerp(free, knot::HALF[i], kn).max(0.4));
            // Belly down when stretched out, inside when curled up, and as drawn in the knot.
            let mix = |drawn: f32, down: f32, inside: f32| kn * drawn + m.trail * down + (1.0 - kn - m.trail) * inside;
            let (ka, kb) = (knot::BELLY_A[i], knot::BELLY_B[i]);
            b.belly[0].push((mix(ka.0, -1.0, -1.0), mix(ka.1, -0.06, -1.0)));
            b.belly[1].push((mix(kb.0, 1.0, 0.06), mix(kb.1, 1.0, 1.0)));
            let c = knot::CUT;
            b.layer.push(if kn > 0.5 {
                [4, 1, 2, 5, 2, 0][c.iter().filter(|c| i >= **c).count()]
            } else {
                -(i as i32 / 10)
            });
        }
        b
    }

    pub fn draw(&self, p: &Pose) -> Scene {
        let mut out = Scene::default();
        let m = &p.mix;
        let b = self.body(p);
        let side = if p.facing < 0.0 { -1.0 } else { 1.0 };
        let turn = side * p.facing.abs().max(0.08);
        // Turning around squashes the coiled body like a card; the trailing rope just follows.
        let wide = side * lerp(turn.abs(), 1.0, m.trail);
        let place = |sx: f32| Transform::from_row(p.k * sx, 0.0, 0.0, p.k, p.root.0, p.root.1);
        // Wheel: everything turns about the ring's centre.
        let r = ring_radius() * m.ring;
        let spin = Transform::from_translate(0.0, r).pre_concat(Transform::from_rotate((p.roll).to_degrees())).pre_concat(Transform::from_translate(0.0, -r));
        let body = place(wide).pre_concat(spin);
        // Nose up when the head flips over while dizzy.
        let flip = 1.0 - 2.0 * m.sprawl;
        let head = place(turn)
            .pre_concat(spin)
            .pre_concat(Transform::from_rotate(p.head.to_degrees()))
            .pre_concat(Transform::from_scale(1.0, if flip.abs() < 0.08 { 0.08 } else { flip }))
            .pre_concat(Transform::from_translate(-JOINT.0, -JOINT.1));

        self.shadow(&mut out, p, &b, body);
        self.flame(&mut out, p, &b, body);
        // Hair flutters with the wind.
        let flutter = p.mix.trail * 0.05 * (p.time * 17.0).sin() + 0.012 * p.sway * (p.time * 2.1).sin();
        let mane = head.pre_concat(Transform::from_translate(320.0, 130.0)).pre_concat(Transform::from_row(1.0, flutter, -flutter, 1.0, 0.0, 0.0)).pre_concat(Transform::from_translate(-320.0, -130.0));

        let mut layers: Vec<(i32, usize, usize)> = vec![];
        for i in 0..N {
            match layers.last_mut() {
                Some(l) if l.0 == b.layer[i] => l.2 = i + 1,
                _ => layers.push((b.layer[i], i, i + 1)),
            }
        }
        layers.sort_by_key(|l| l.0);
        // The mane goes behind the neck but in front of everything the neck crosses.
        let top = if m.knot() > 0.5 { 4 } else { layers[layers.len() - 1].0 };
        let (front, rest): (Vec<_>, Vec<_>) = layers.into_iter().partition(|l| l.0 >= top);
        for l in &rest {
            self.ribbon(&mut out, &b, l.1, l.2, body);
        }
        out.art(self.art.part("mane"), mane, &[]);
        out.art(self.art.part("far-horn"), head, &[]);
        for l in &front {
            self.ribbon(&mut out, &b, l.1, l.2, body);
        }

        let paws = self.paws(p, &b, body, head);
        // Running paws tuck in behind the chin.
        if m.knot() < 0.5 {
            self.paw(&mut out, p, &paws, 1);
            self.paw(&mut out, p, &paws, 0);
        }
        self.face(&mut out, p, head);
        out.art(self.art.part("near-horn"), head, &[]);
        out.art(self.art.part("golden-flame-ornament"), mane, &[]);
        if m.knot() >= 0.5 {
            self.paw(&mut out, p, &paws, 1);
            self.paw(&mut out, p, &paws, 0);
        }
        self.effects(&mut out, p, head);
        out
    }

    fn shadow(&self, out: &mut Scene, p: &Pose, b: &Body, body: Transform) {
        let a = p.mix.knot() + p.mix.spiral;
        if a < 0.05 {
            return;
        }
        let low = b.pts.iter().map(|q| q.1).fold(f32::MIN, f32::max) + lerp(32.0, 14.0, p.mix.spiral);
        let (l, r) = b.pts.iter().fold((f32::MAX, f32::MIN), |x, q| (x.0.min(q.0), x.1.max(q.0)));
        let c = |a: f32| Color::from_rgba8(0x75, 0x42, 0x29, (a * 255.0) as u8);
        let stops = vec![GradientStop::new(0.0, c(0.30 * a)), GradientStop::new(0.7, c(0.18 * a)), GradientStop::new(1.0, c(0.0))];
        let o = Point::from_xy(0.0, 0.0);
        if let Some(sh) = RadialGradient::new(o, 0.0, o, 100.0, stops, SpreadMode::Pad, Transform::identity()) {
            let ts = body.pre_concat(Transform::from_row((r - l) / 190.0, 0.0, 0.0, 0.20, (l + r) / 2.0, low));
            out.fill(PathBuilder::from_circle(0.0, 0.0, 100.0), paint(sh), ts);
        }
    }

    fn flame(&self, out: &mut Scene, p: &Pose, b: &Body, body: Transform) {
        let tip = b.pts[N];
        let mut q = Point::from_xy(tip.0, tip.1);
        body.map_point(&mut q);
        let t = p.time;
        let grow = p.flame * (1.0 + 0.05 * (t * 9.0).sin() + 0.03 * (t * 23.0).sin()) * lerp(1.0, 0.75, p.mix.ring);
        let lean = 0.10 * (t * 7.0).sin();
        let side = if p.facing < 0.0 { -1.0 } else { 1.0 };
        // While running, the flame streams away from the direction of travel.
        let i = N - 13;
        let away = (tip.0 - b.pts[i].0).atan2(-(tip.1 - b.pts[i].1));
        let ts = Transform::from_translate(q.x, q.y)
            .pre_concat(Transform::from_scale(p.k * side * grow, p.k * grow))
            .pre_concat(Transform::from_rotate((wrap(away) * 0.75 * p.mix.trail + lean * 0.4).to_degrees()))
            .pre_concat(Transform::from_row(1.0, 0.0, lean, 1.0, 0.0, 0.0))
            .pre_concat(Transform::from_translate(-497.0, -236.0));
        out.art(self.art.part("tail-flame"), ts, &[]);
    }

    fn ribbon(&self, out: &mut Scene, b: &Body, from: usize, to: usize, ts: Transform) {
        // Pieces overlap by a step to hide their seams.
        let (i0, i1) = (from.saturating_sub(1), (to + 1).min(N));
        let edge = |i: usize, off: f32| (b.pts[i].0 + b.normal[i].0 * off, b.pts[i].1 + b.normal[i].1 * off);
        let band = |(a0, a1): (usize, usize), over: f32, lo: &dyn Fn(usize) -> f32, hi: &dyn Fn(usize) -> f32| -> Option<Path> {
            let mut pb = PathBuilder::new();
            // `over` (part of a step) lets a coat reach just past the one below at a seam.
            let side = |off: &dyn Fn(usize) -> f32| -> Vec<P> {
                let mut v: Vec<P> = (a0..=a1).map(|i| edge(i, off(i))).collect();
                if a0 > 0 { v.insert(0, lerp2(v[0], edge(a0 - 1, off(a0 - 1)), over)) }
                if a1 < N { v.push(lerp2(v[v.len() - 1], edge(a1 + 1, off(a1 + 1)), over)) }
                v
            };
            let (a, mut z) = (side(hi), side(lo));
            z.reverse();
            pb.move_to(a[0].0, a[0].1);
            curve(&mut pb, &a);
            pb.line_to(z[0].0, z[0].1);
            curve(&mut pb, &z);
            pb.close();
            pb.finish()
        };
        let w = |i: usize| b.half[i];
        // Only the sides are outlined, so a piece has no dark end where it meets the next one.
        let core = |i: usize| (w(i) - 2.0 * LINE).max(0.0);
        out.fill(band((i0, i1), 0.0, &|i| -w(i) - LINE, &|i| -core(i)), solid(DARK, 1.0), ts);
        out.fill(band((i0, i1), 0.0, &core, &|i| w(i) + LINE), solid(DARK, 1.0), ts);
        if to == N {
            let t = b.pts[N];
            out.fill(PathBuilder::from_circle(t.0, t.1, LINE + w(N)), solid(DARK, 1.0), ts);
        }
        let inner = |i: usize| (w(i) - LINE).max(0.0);
        // The prototype's vermilion, lit from the top.
        let (t, bt) = b.pts.iter().map(|q| q.1).fold((f32::MAX, f32::MIN), |a, y| (a.0.min(y), a.1.max(y)));
        let c = |h: u32| Color::from_rgba8((h >> 16) as u8, (h >> 8) as u8, h as u8, 255);
        let stops = vec![GradientStop::new(0.0, c(0xf64412)), GradientStop::new(0.48, c(0xff5c20)), GradientStop::new(1.0, c(0xef430e))];
        let orange = LinearGradient::new(Point::from_xy(0.0, t - 40.0), Point::from_xy(60.0, bt + 41.0), stops, SpreadMode::Pad, Transform::identity());
        out.fill(band((i0, i1), 0.0, &|i| -inner(i), &inner), orange.map(paint).unwrap_or_else(|| solid(0xff5520, 1.0)), ts);
        // The cream belly, with its scale lines.
        for belly in &b.belly {
            let (lo, hi) = (|i: usize| belly[i].0 * inner(i), |i: usize| belly[i].1 * inner(i));
            let mut i = i0;
            while i < i1 {
                // Each stretch where the band has any width.
                if hi(i) - lo(i) < 0.3 && hi(i + 1) - lo(i + 1) < 0.3 {
                    i += 1;
                    continue;
                }
                let start = i;
                while i < i1 && (hi(i) - lo(i) >= 0.3 || hi(i + 1) - lo(i + 1) >= 0.3) {
                    i += 1;
                }
                out.fill(band((start, i), 0.25, &lo, &hi), solid(0xffecd0, 1.0), ts);
            }
            for i in (from.max(1)..to).filter(|i| i % 4 == 2 && hi(*i) - lo(*i) > 16.0) {
                // From the outline most of the way in, bowed a little towards the tail.
                let (near, far) = if belly[i].0 + belly[i].1 < 0.0 { (lo(i), hi(i)) } else { (hi(i), lo(i)) };
                let (a, z) = (edge(i, near), edge(i, lerp(near, far, 0.82)));
                let (m0, m1) = (edge(i, lerp(near, far, 0.45)), edge(i + 1, lerp(near, far, 0.45)));
                let mid = lerp2(m0, m1, 0.45);
                let mut pb = PathBuilder::new();
                pb.move_to(a.0, a.1);
                pb.quad_to(mid.0, mid.1, z.0, z.1);
                out.line(pb.finish(), solid(0xd6a677, 0.48), 3.2, ts);
            }
        }
    }

    /// Where each paw is, in world pixels: (rest, now, transform that carries the art).
    fn paws(&self, p: &Pose, b: &Body, body: Transform, head: Transform) -> [(P, P); 2] {
        let m = &p.mix;
        let mut out = [((0.0, 0.0), (0.0, 0.0)); 2];
        for (n, slot) in out.iter_mut().enumerate() {
            let i = [25usize, 15][n];
            let kick = m.trail * 14.0 * (p.time * 15.0 + n as f32 * PI).sin();
            let s = if m.trail > 0.5 { -1.0 } else { 1.0 } * (b.half[i] + 10.0);
            let hang = (b.pts[i].0 + b.normal[i].0 * s + kick, b.pts[i].1 + b.normal[i].1 * s - kick.abs() * 0.4);
            let kn = [(-31.0, 95.0), (15.0, 93.0)][n];
            let sl = [(20.0, 48.0), (68.0, 44.0)][n];
            let w = m.trail + m.ring + m.sprawl;
            let q = (m.knot() * kn.0 + m.spiral * sl.0 + w * hang.0, m.knot() * kn.1 + m.spiral * sl.1 + w * hang.1);
            let mut c = Point::from_xy(q.0, q.1);
            body.map_point(&mut c);
            let r = p.reach[n];
            // An arm is only so long; a pointer that dashed away is out of reach.
            let d = (p.pointer.0 - c.x, p.pointer.1 - c.y);
            let short = (ARM * p.k / d.0.hypot(d.1).max(1.0)).min(1.0) * r;
            *slot = ((c.x, c.y), (c.x + d.0 * short, c.y + d.1 * short));
        }
        let _ = head;
        out
    }

    fn paw(&self, out: &mut Scene, p: &Pose, paws: &[(P, P); 2], n: usize) {
        let (rest, now) = paws[n];
        let side = if p.facing < 0.0 { -1.0 } else { 1.0 };
        let (name, c) = [("near-paw", (291.0, 283.0)), ("far-paw", (337.0, 281.0))][n];
        let r = p.reach[n];
        let mut lift = 0.0;
        if r > 0.03 {
            // A stubby arm that bows under the chin.
            let mut pb = PathBuilder::new();
            pb.move_to(rest.0, rest.1);
            let mid = ((rest.0 + now.0) / 2.0 + side * 34.0 * p.k * r, (rest.1 + now.1) / 2.0 + 40.0 * p.k * r);
            pb.quad_to(mid.0, mid.1, now.0, now.1);
            let path = pb.finish();
            out.line(path.clone(), solid(DARK, 1.0), 42.0 * p.k, Transform::identity());
            out.line(path, solid(0xff5520, 1.0), 29.0 * p.k, Transform::identity());
            lift = -0.9 * r;
        }
        let ts = Transform::from_translate(now.0, now.1)
            .pre_concat(Transform::from_scale(p.k * side, p.k))
            .pre_concat(Transform::from_rotate(f32::to_degrees(lift)))
            .pre_concat(Transform::from_translate(-c.0, -c.1));
        out.art(self.art.part(name), ts, &[]);
    }

    fn face(&self, out: &mut Scene, p: &Pose, ts: Transform) {
        let open = p.eyes == Eyes::Open;
        let mut skip = vec!["ellipse50", "ellipse51", "path1"];
        if p.mix.knot() < 0.5 {
            skip.push("throat");
        }
        if p.mouth > 0.08 {
            skip.push("path51");
        }
        out.art(self.art.part("face"), ts, &skip);
        let eye = ts.pre_concat(Transform::from_translate(381.2, 162.2));
        let brown = || solid(0x32231d, 1.0);
        let arc = |bend: f32| {
            let mut pb = PathBuilder::new();
            pb.move_to(-13.0, 0.0);
            pb.quad_to(0.0, bend, 13.0, 0.0);
            pb.finish()
        };
        if open && p.blink < 0.75 {
            // Both eye shapes, squeezed for a blink.
            let s = ts
                .pre_concat(Transform::from_translate(0.0, 162.2))
                .pre_concat(Transform::from_scale(1.0, 1.0 - p.blink))
                .pre_concat(Transform::from_translate(0.0, -162.2));
            let eyes: Vec<Shape> = self.art.part("face").iter().filter(|s| s.id.starts_with("ellipse")).cloned().collect();
            out.art(&eyes, s, &[]);
        } else {
            match p.eyes {
                Eyes::Happy => out.line(arc(-24.0), brown(), 6.5, eye),
                Eyes::Swirl => {
                    let mut pb = PathBuilder::new();
                    for i in 0..=40 {
                        let (a, r) = (i as f32 * 0.36 + p.time * 7.0, i as f32 * 0.46);
                        let q = (a.cos() * r, a.sin() * r);
                        if i == 0 { pb.move_to(q.0, q.1) } else { pb.line_to(q.0, q.1) }
                    }
                    out.line(pb.finish(), brown(), 4.2, eye);
                }
                _ => out.line(arc(16.0), brown(), 5.5, eye),
            }
        }
        if p.mouth > 0.08 {
            let o = p.mouth;
            let at = ts.pre_concat(Transform::from_translate(413.0, 184.0));
            let mut pb = PathBuilder::new();
            pb.move_to(-17.0, -1.0);
            pb.quad_to(2.0, 6.0, 20.0, -5.0);
            pb.cubic_to(24.0, 22.0 * o, 8.0, 34.0 * o, -2.0, 32.0 * o);
            pb.cubic_to(-12.0, 30.0 * o, -18.0, 12.0 * o, -17.0, -1.0);
            pb.close();
            let mouth = pb.finish();
            out.fill(mouth.clone(), solid(0x8e1f12, 1.0), at);
            out.fill(PathBuilder::from_oval(Rect::from_xywh(-10.0, 15.0 * o, 20.0, 13.0 * o).unwrap()), solid(0xff8f7a, 1.0), at);
            out.line(mouth, solid(0x422c22, 1.0), 4.0, at);
        }
    }

    fn effects(&self, out: &mut Scene, p: &Pose, head: Transform) {
        let side = if p.facing < 0.0 { -1.0 } else { 1.0 };
        let spot = |x: f32, y: f32| {
            let mut q = Point::from_xy(x, y);
            head.map_point(&mut q);
            q
        };
        let at = |q: Point, s: f32| Transform::from_row(p.k * s, 0.0, 0.0, p.k * s, q.x, q.y);
        for fx in &p.fx {
            match *fx {
                Fx::Sparks(c, _) if (c.0 - p.root.0).hypot(c.1 - p.root.1) > SPARKS * p.k => {}
                Fx::Sparks(c, t) => {
                    let s = 0.75 + 0.6 * (1.0 - (1.0 - t).powi(3));
                    let fade = 1.0 - smooth(0.55, 1.0, t);
                    // The prototype's three marks fan out from (478, 166).
                    let ts = Transform::from_row(p.k * s * side, 0.0, 0.0, p.k * s, c.0, c.1).pre_concat(Transform::from_translate(-478.0, -166.0));
                    for sh in self.art.part("sparks") {
                        out.cmds.push(Cmd { path: sh.path.clone(), paint: solid(0xfa5013, fade), ink: sh.ink.clone(), ts });
                    }
                }
                Fx::Hearts(t) => {
                    for i in 0..3 {
                        let u = (t * 2.2 + i as f32 * 0.33).fract();
                        let a = smooth(0.0, 0.15, u) * (1.0 - smooth(0.7, 1.0, u)) * (1.0 - smooth(0.9, 1.0, t));
                        let q = spot(300.0 + i as f32 * 60.0 + 12.0 * (u * 7.0).sin(), 30.0 - 95.0 * u);
                        let mut pb = PathBuilder::new();
                        pb.move_to(0.0, 18.0);
                        pb.cubic_to(-34.0, -4.0, -18.0, -28.0, 0.0, -11.0);
                        pb.cubic_to(18.0, -28.0, 34.0, -4.0, 0.0, 18.0);
                        pb.close();
                        let heart = pb.finish();
                        out.line(heart.clone(), solid(DARK, a), 9.0, at(q, 1.0));
                        out.fill(heart, solid(0xff4d5a, a), at(q, 1.0));
                    }
                }
                Fx::Stars(t) => {
                    let a = smooth(0.0, 0.08, t) * (1.0 - smooth(0.88, 1.0, t));
                    for i in 0..4 {
                        let u = p.time * 4.2 + i as f32 * TAU / 4.0;
                        let c = spot(360.0, 160.0);
                        let q = Point::from_xy(c.x + u.cos() * 92.0 * p.k, c.y + (u.sin() * 26.0 - 105.0) * p.k);
                        let mut pb = PathBuilder::new();
                        for j in 0..10 {
                            let (b, r) = (j as f32 * PI / 5.0 - FRAC_PI_2, if j % 2 == 0 { 22.0 } else { 9.5 });
                            if j == 0 { pb.move_to(b.cos() * r, b.sin() * r) } else { pb.line_to(b.cos() * r, b.sin() * r) }
                        }
                        pb.close();
                        let star = pb.finish();
                        out.line(star.clone(), solid(DARK, a), 9.0, at(q, 1.0));
                        out.fill(star, solid(0xffc02e, a), at(q, 1.0));
                    }
                }
                Fx::Zzz(t) => {
                    for i in 0..3 {
                        let u = (t * 0.28 + i as f32 / 3.0).fract();
                        let a = smooth(0.0, 0.2, u) * (1.0 - smooth(0.7, 1.0, u));
                        let c = spot(420.0, 70.0);
                        let q = Point::from_xy(c.x + side * (u * 70.0 + 8.0 * (u * 9.0).sin()) * p.k, c.y - u * 130.0 * p.k);
                        let s = 0.6 + u * 0.9;
                        let mut pb = PathBuilder::new();
                        pb.move_to(-12.0, -13.0);
                        pb.line_to(12.0, -13.0);
                        pb.line_to(-12.0, 13.0);
                        pb.line_to(12.0, 13.0);
                        let z = pb.finish();
                        out.line(z.clone(), solid(0xfff5e4, a), 17.0, at(q, s));
                        out.line(z, solid(DARK, a), 7.5, at(q, s));
                    }
                }
                Fx::Breath(t, loud) => {
                    let len = lerp(0.55, 1.5, loud) * smooth(0.0, 0.18, t) * (1.0 - smooth(0.7, 1.0, t)) * (1.0 + 0.1 * (p.time * 31.0).sin());
                    if len > 0.02 {
                        // The tail flame's art, blown sideways out of the mouth.
                        let ts = head
                            .pre_concat(Transform::from_translate(432.0, 200.0))
                            .pre_concat(Transform::from_rotate(82.0 + 5.0 * (p.time * 24.0).sin()))
                            .pre_concat(Transform::from_scale(0.85 * len.max(0.5), len))
                            .pre_concat(Transform::from_translate(-488.0, -248.0));
                        out.art(self.art.part("tail-flame"), ts, &[]);
                    }
                }
                Fx::Bubble(t, loud) => {
                    let s = smooth(0.0, 0.12, t) * (1.0 - smooth(0.88, 1.0, t)) * lerp(0.75, 1.25, loud) * (1.0 + 0.03 * (p.time * 30.0).sin());
                    if s < 0.03 {
                        continue;
                    }
                    let c = spot(300.0, 15.0);
                    let q = Point::from_xy(c.x, c.y - 62.0 * p.k);
                    // The text must stay readable at cursor size, so the bubble ignores mirroring.
                    let ts = at(q, s * 1.25);
                    let mut pb = PathBuilder::new();
                    pb.push_oval(Rect::from_xywh(-128.0, -52.0, 256.0, 98.0).unwrap());
                    let oval = pb.finish();
                    let mut pb = PathBuilder::new();
                    pb.move_to(-8.0 * side, 34.0);
                    pb.line_to(24.0 * side, 78.0);
                    pb.line_to(34.0 * side, 30.0);
                    pb.close();
                    let tick = pb.finish();
                    for sh in [&oval, &tick] {
                        out.line(sh.clone(), solid(DARK, 1.0), 13.0, ts);
                    }
                    for sh in [oval, tick] {
                        out.fill(sh, solid(0xfffaf0, 1.0), ts);
                    }
                    const R: &[&[P]] = &[&[(0., 1.), (0., 0.), (0.7, 0.05), (0.75, 0.45), (0., 0.55), (0.8, 1.)]];
                    const A: &[&[P]] = &[&[(0., 1.), (0.42, 0.), (0.85, 1.)], &[(0.15, 0.65), (0.7, 0.65)]];
                    const W: &[&[P]] = &[&[(0., 0.), (0.25, 1.), (0.5, 0.35), (0.75, 1.), (1., 0.)]];
                    const B: &[&[P]] = &[&[(0.1, 0.), (0.1, 0.62)], &[(0.1, 0.98), (0.1, 1.)]];
                    let mut x = -99.0;
                    for (g, w) in [(R, 47.0), (A, 48.0), (W, 54.0), (R, 47.0), (B, 0.0)] {
                        let mut pb = PathBuilder::new();
                        for run in g {
                            for (i, q) in run.iter().enumerate() {
                                let (px, py) = (x + q.0 * 38.0, -28.0 + q.1 * 48.0);
                                if i == 0 { pb.move_to(px, py) } else { pb.line_to(px, py) }
                            }
                        }
                        out.line(pb.finish(), solid(0xe03d0c, 1.0), 11.0, ts);
                        x += w;
                    }
                }
            }
        }
    }
}

/// Continues a path through `v` as a smooth curve (quadratics through midpoints).
fn curve(pb: &mut PathBuilder, v: &[P]) {
    for w in v[1..].windows(2) {
        pb.quad_to(w[0].0, w[0].1, (w[0].0 + w[1].0) / 2.0, (w[0].1 + w[1].1) / 2.0);
    }
    let l = v[v.len() - 1];
    pb.line_to(l.0, l.1);
}

/// Ember width for a given Rho size, in pixels.
pub fn ember_size(size: f32) -> f32 {
    (size / 8.0).clamp(12.0, 28.0)
}

/// The little ember that marks the exact click point. Its tip is the origin; units are pixels.
pub fn ember(size: f32, pressed: bool) -> Scene {
    let mut out = Scene::default();
    let s = size / 20.0 * if pressed { 0.85 } else { 1.0 };
    let ts = Transform::from_scale(s, s);
    let flame = |i: f32| {
        let mut pb = PathBuilder::new();
        pb.move_to(i, i);
        pb.cubic_to(7.0, 1.5 + i, 15.5 - i, 6.0 + i, 15.0 - i, 13.0);
        pb.cubic_to(14.5 - i, 18.5 - i, 6.0 + i, 19.5 - i, 4.0 + i, 13.5);
        pb.cubic_to(2.8 + i, 10.0, 2.6 + i, 6.0, i, i);
        pb.close();
        pb.finish()
    };
    out.line(flame(0.0), solid(0xfffaf0, 0.9), 4.0, ts);
    out.line(flame(0.0), solid(DARK, 1.0), 2.0, ts);
    out.fill(flame(0.0), solid(if pressed { 0xff5c20 } else { 0xffb522 }, 1.0), ts);
    out.fill(PathBuilder::from_oval(Rect::from_xywh(6.5, 9.0, 5.5, 6.5).unwrap()), solid(0xfff2c3, 1.0), ts);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::brain::{Brain, Input};

    /// Clicks, then moves 3000 px in 200 ms; returns the widest scene of the next second.
    fn widest(size: f32, held: bool, sparks: bool) -> f32 {
        let (rig, mut b, dt) = (Rig::new(), Brain::new(size, (0.0, 0.0)), 1.0 / 60.0);
        b.step(dt, &Input { press: [1, 0, 0], held: [held, false, false], ..Input::default() });
        (1..60)
            .map(|n| {
                let p = ((n as f32 / 12.0).min(1.0) * 3000.0, 0.0);
                let mut pose = b.step(dt, &Input { p, held: [held, false, false], ..Input::default() });
                if !sparks { pose.fx.clear() }
                let r = rig.draw(&pose).bounds().unwrap();
                r.2 - r.0
            })
            .fold(0.0, f32::max)
    }
    #[test]
    fn a_click_then_a_dash_does_not_stretch_the_scene() {
        for (held, sparks) in [(false, true), (false, false), (true, true), (true, false)] {
            let w = widest(120.0, held, sparks);
            assert!(w < 700.0, "held {held}, sparks {sparks}: {w} px wide");
        }
    }
}
