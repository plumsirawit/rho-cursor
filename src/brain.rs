//! Decides what Rho does. Pure logic: feed it pointer samples, get poses back.

use crate::rig::{ember_size, lerp, wrap, Eyes, Fx, Mix, Pose, HEIGHT, N, P, TRAIL_LEN};

/// What happened since the last frame.
#[derive(Clone, Debug, Default)]
pub struct Input {
    pub p: P,
    /// Presses since last frame: left, right, middle.
    pub press: [u32; 3],
    pub held: [bool; 3],
    /// Scroll steps, positive = down.
    pub scroll: f32,
    /// New volume, 0..1, when it just changed.
    pub volume: Option<f32>,
    /// A window just opened.
    pub opened: bool,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Act {
    Idle,
    Run,
    Drag,
    Roll,
    Spin,
    Purr,
    Dizzy,
    Roar,
    Sneeze,
    Sleep,
}
impl Act {
    /// Moves that play out in full.
    fn length(self) -> Option<f32> {
        Some(match self {
            Act::Spin => 0.95,
            Act::Purr => 2.0,
            Act::Dizzy => 2.6,
            Act::Roar => 1.25,
            Act::Sneeze => 0.9,
            _ => return None,
        })
    }
}

pub struct Brain {
    pub act: Act,
    /// Seconds in the current act.
    pub t: f32,
    pub idle: f32,
    /// Seconds of stillness before sleeping; None = never.
    pub sleep_after: Option<f32>,
    k: f32,
    time: f32,
    root: P,
    last: Option<P>,
    leash: P,
    facing: f32,
    want: f32,
    mix: Mix,
    head: f32,
    aim: f32,
    roll: f32,
    roll_speed: f32,
    speed: f32,
    rope: Vec<P>,
    /// Age of each paw's tap in seconds.
    tap: [f32; 2],
    sparks: Vec<(P, f32)>,
    down_at: Option<P>,
    dragging: bool,
    scroll_idle: f32,
    loud: f32,
    mouth: f32,
    flame: f32,
    next_blink: f32,
    next_sneeze: f32,
    cooldown: f32,
    turns: Vec<(f32, f32)>,
    dir: f32,
    run: f32,
    run_start: f32,
    seed: u32,
}

const TAP: f32 = 0.34;

impl Brain {
    pub fn new(size: f32, p: P) -> Brain {
        let k = size / HEIGHT;
        let mix = Mix::default();
        let r = mix.root(0.0, 0.8 * ember_size(size) / k);
        let root = (p.0 - r.0 * k, p.1 + r.1 * k);
        let seg = TRAIL_LEN * k / N as f32;
        Brain {
            act: Act::Idle, t: 0.0, idle: 0.0, sleep_after: Some(40.0), k, time: 0.0, root, last: None, leash: p,
            // Facing left keeps the body down-right of the pointer, where an arrow's body would be.
            facing: -1.0, want: -1.0, mix, head: 0.0, aim: 0.0, roll: 0.0, roll_speed: 0.0, speed: 0.0,
            rope: (0..=N).map(|i| (root.0 + i as f32 * seg, root.1)).collect(),
            tap: [9.0; 2], sparks: vec![], down_at: None, dragging: false, scroll_idle: 9.0, loud: 0.5, mouth: 0.0, flame: 1.0,
            next_blink: 2.0, next_sneeze: 17.0, cooldown: 0.0, turns: vec![], dir: 0.0, run: 0.0, run_start: 0.0, seed: 0x9e3779b9,
        }
    }

    fn rand(&mut self, a: f32, b: f32) -> f32 {
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 17;
        self.seed ^= self.seed << 5;
        lerp(a, b, (self.seed >> 8) as f32 / 16777216.0)
    }

    fn go(&mut self, a: Act) {
        if self.act != a || a.length().is_some() {
            self.act = a;
            self.t = 0.0;
        }
    }

    /// Frames per second worth drawing right now: 0 = as fast as the display.
    pub fn pace(&self) -> f32 {
        match self.act {
            Act::Sleep if self.t > 2.0 => 10.0,
            Act::Idle if self.idle > 2.0 && self.settled() => 24.0,
            _ => 0.0,
        }
    }
    fn settled(&self) -> bool {
        self.sparks.is_empty() && self.tap.iter().all(|t| *t > TAP) && self.mix.trail < 0.01 && self.mix.ring < 0.01
    }

    pub fn step(&mut self, dt: f32, i: &Input) -> Pose {
        let dt = dt.clamp(0.0005, 0.05);
        let k = self.k;
        self.time += dt;
        self.t += dt;
        self.cooldown -= dt;
        let from = self.last.unwrap_or(i.p);
        self.last = Some(i.p);
        let dx = i.p.0 - from.0;
        let moved = dx.hypot(i.p.1 - from.1);
        let clicked = i.press.iter().sum::<u32>() > 0;
        if moved > 0.5 || clicked || i.scroll != 0.0 || i.held.iter().any(|h| *h) { self.idle = 0.0 } else { self.idle += dt }

        let shaken = self.shake(dx, dt, i);

        // The pointer drags a short leash; its direction is where Rho faces.
        let pull = (i.p.0 - self.leash.0, i.p.1 - self.leash.1);
        let (len, reach) = (pull.0.hypot(pull.1), 60.0 * k);
        if len > reach {
            self.leash = (i.p.0 - pull.0 / len * reach, i.p.1 - pull.1 / len * reach);
            // Mostly vertical motion keeps the current side.
            if pull.0.abs() > 0.35 * len { self.want = pull.0.signum() }
            self.aim = (pull.1 / len).atan2((pull.0 / len).abs().max(0.25)).clamp(-1.15, 1.15);
        }
        let ease = |rate: f32| 1.0 - (-rate * dt).exp();
        if !(self.act == Act::Dizzy) {
            let d = self.want - self.facing;
            self.facing += d.signum() * d.abs().min(dt * 13.0);
        }

        // Stand so the snout sits just behind the pointer.
        let clear = 0.8 * ember_size(k * HEIGHT) / k * (0.5 - 0.5 * self.facing);
        let off = self.mix.root(self.head * self.mix.trail, clear);
        let goal = (i.p.0 + off.0 * k * self.facing, i.p.1 + off.1 * k);
        let err = (goal.0 - self.root.0, goal.1 - self.root.1);
        let locked = matches!(self.act, Act::Dizzy) && err.0.hypot(err.1) < 260.0;
        if !locked {
            let f = ease(if i.held[0] { 24.0 } else { 14.0 });
            self.root = (self.root.0 + err.0 * f, self.root.1 + err.1 * f);
            // Shifting weight between poses is not travel, so only pointer motion counts.
        }
        self.speed += (moved / dt - self.speed) * ease(12.0);

        self.choose(i, clicked, shaken);
        self.pose_mix(dt, i);
        self.follow_rope();

        // Taps and sparks.
        for (n, hit) in [i.press[0] + i.press[2] > 0, i.press[1] + i.press[2] > 0].into_iter().enumerate() {
            if hit { self.tap[n] = 0.0 } else { self.tap[n] += dt }
        }
        if clicked { self.sparks.push((i.p, 0.0)) }
        for s in &mut self.sparks { s.1 += dt / 0.38 }
        self.sparks.retain(|s| s.1 < 1.0);

        self.next_blink -= dt;
        if self.next_blink < -0.16 { self.next_blink = self.rand(1.8, 5.0) }
        self.pose(i)
    }

    /// Several quick left-right reversals: slow ones are petting, fast ones are shaking.
    fn shake(&mut self, dx: f32, dt: f32, i: &Input) -> Option<Act> {
        if dx != 0.0 {
            if dx * self.dir < 0.0 {
                let took = self.time - self.run_start;
                if self.run.abs() > 14.0 && took < 0.6 { self.turns.push((self.time, self.run.abs() / took.max(0.01))) }
                self.run = 0.0;
            }
            if self.run == 0.0 { self.run_start = self.time - dt }
            self.run += dx;
            self.dir = dx;
        }
        let now = self.time;
        self.turns.retain(|t| now - t.0 < 1.3);
        if self.turns.len() < 5 || self.cooldown > 0.0 || i.held[0] { return None }
        let v = self.turns.iter().map(|t| t.1).sum::<f32>() / self.turns.len() as f32;
        self.turns.clear();
        self.cooldown = 3.0;
        Some(if v > 1100.0 { Act::Dizzy } else { Act::Purr })
    }

    /// Picks the move, most urgent first.
    fn choose(&mut self, i: &Input, clicked: bool, shaken: Option<Act>) {
        if i.press[0] > 0 { self.down_at = Some(i.p) }
        if !i.held[0] {
            self.down_at = None;
            self.dragging = false;
        } else if let Some(d) = self.down_at {
            self.dragging |= (i.p.0 - d.0).hypot(i.p.1 - d.1) > 6.0;
        }
        if i.scroll != 0.0 {
            self.scroll_idle = 0.0;
            self.roll_speed = i.scroll.signum() * (7.0 + 1.5 * i.scroll.abs()).min(16.0);
        }
        let playing = self.act.length().is_some_and(|l| self.t < l);
        // Hysteresis, so slow aiming doesn't flicker between coiled and running.
        let moving = self.speed > if self.act == Act::Run { 90.0 } else { 230.0 };
        if let Some(s) = shaken {
            self.go(s);
        } else if self.act == Act::Dizzy && playing {
        } else if let Some(v) = i.volume {
            self.loud = v.clamp(0.0, 1.0);
            let again = self.act == Act::Roar;
            self.go(Act::Roar);
            // Holding the volume key keeps one long roar going.
            if again { self.t = 0.2 }
        } else if self.dragging {
            self.go(Act::Drag);
        } else if clicked && self.act == Act::Sleep {
            self.go(Act::Idle);
        } else if self.scroll_idle < 0.4 {
            self.go(Act::Roll);
        } else if playing && !(moving && matches!(self.act, Act::Sneeze | Act::Spin)) {
        } else if moving {
            self.go(Act::Run);
        } else if i.opened {
            self.go(Act::Spin);
        } else if self.sleep_after.is_some_and(|s| self.idle > s) {
            self.go(Act::Sleep);
        } else if self.idle > self.next_sneeze {
            self.next_sneeze = self.idle + self.rand(14.0, 26.0);
            self.go(Act::Sneeze);
        } else {
            self.go(Act::Idle);
        }
        if self.idle == 0.0 { self.next_sneeze = self.rand(12.0, 18.0) }
    }

    fn pose_mix(&mut self, dt: f32, i: &Input) {
        let ease = |rate: f32| 1.0 - (-rate * dt).exp();
        self.scroll_idle += dt;
        let a = self.act;
        let on = |b: bool| if b { 1.0 } else { 0.0 };
        let toward = |x: &mut f32, to: f32, rate: f32| {
            *x += (to - *x) * ease(rate);
            if (*x - to).abs() < 0.002 { *x = to }
        };
        let wheel = matches!(a, Act::Roll | Act::Spin);
        let trail = match a {
            Act::Run => 1.0,
            // Dragging something heavy: half stretched out.
            Act::Drag => (self.speed / 300.0).clamp(0.0, 0.8),
            // Keep trailing if the pointer dashes off mid-roar.
            Act::Roar | Act::Purr => on(self.speed > 700.0),
            _ => 0.0,
        };
        toward(&mut self.mix.trail, trail, if trail > 0.5 { 11.0 } else { 6.5 });
        toward(&mut self.mix.ring, on(wheel), 11.0);
        toward(&mut self.mix.spiral, on(a == Act::Sleep), 3.0);
        toward(&mut self.mix.sprawl, on(a == Act::Dizzy), 9.0);

        // The wheel spins while scrolling, then rolls on to the next upright position.
        let spin = match a {
            Act::Roll => self.roll_speed * (1.0 - self.scroll_idle).max(0.4),
            Act::Spin => 9.0,
            _ => 0.0,
        };
        self.roll += spin * dt;
        if !wheel {
            self.roll = wrap(self.roll);
            self.roll -= self.roll * ease(9.0);
            if self.mix.ring < 0.01 { self.roll = 0.0 }
        }

        let nod = match a {
            Act::Run => self.aim * 0.8,
            Act::Drag => 0.10 + self.aim * 0.3,
            Act::Roar => -0.22,
            // Ah... ah... tchoo.
            Act::Sneeze => if self.t < 0.45 { -0.30 * self.t / 0.45 } else { 0.22 },
            Act::Sleep => 0.12,
            Act::Purr => 0.13 * (self.time * 9.0).sin(),
            Act::Dizzy => 0.12 * (self.time * 6.0).sin(),
            _ if self.tap.iter().any(|t| *t < TAP) => 0.10,
            // Now and then he checks on his tail flame.
            _ => 0.04 * (self.time * 0.9).sin() + if self.idle > 3.0 && (self.time * 0.31).sin() > 0.55 { 0.13 } else { 0.0 },
        };
        self.head += (nod - self.head) * ease(16.0);
        let mouth = match a {
            Act::Roar => 0.55 + 0.45 * self.loud,
            Act::Sneeze if self.t > 0.4 && self.t < 0.75 => 0.7,
            Act::Dizzy => 0.45,
            _ => 0.0,
        };
        self.mouth += (mouth - self.mouth) * ease(22.0);
        let flame = match a {
            Act::Sleep => 0.45,
            Act::Roar => 1.0 + 0.6 * self.loud,
            Act::Run => 1.15,
            _ if i.held.iter().any(|h| *h) => 1.2,
            _ => 1.0,
        };
        self.flame += (flame - self.flame) * ease(6.0);
    }

    fn follow_rope(&mut self) {
        let seg = TRAIL_LEN * self.k / N as f32;
        // Teleports (monitor changes, warps) would stretch the rope across the screen.
        if (self.rope[0].0 - self.root.0).hypot(self.rope[0].1 - self.root.1) > 900.0 {
            let d = (self.root.0 - self.rope[0].0, self.root.1 - self.rope[0].1);
            for q in &mut self.rope { *q = (q.0 + d.0, q.1 + d.1) }
        }
        self.rope[0] = self.root;
        for i in 1..=N {
            let (a, b) = (self.rope[i - 1], self.rope[i]);
            let d = (b.0 - a.0, b.1 - a.1);
            let l = d.0.hypot(d.1).max(1e-4);
            self.rope[i] = (a.0 + d.0 / l * seg, a.1 + d.1 / l * seg);
        }
    }

    fn pose(&self, i: &Input) -> Pose {
        let a = self.act;
        // Out fast, hold a beat, back slow.
        let reach = |t: f32, held: bool| {
            if held { return (t / 0.06).min(1.0) }
            if t < 0.06 { t / 0.06 } else { (1.0 - (t - 0.13).max(0.0) / (TAP - 0.13)).max(0.0) }
        };
        let both = i.held[2];
        let calm = !matches!(a, Act::Dizzy);
        let mut fx: Vec<Fx> = self.sparks.iter().map(|s| Fx::Sparks(s.0, s.1)).collect();
        match a {
            Act::Purr => fx.push(Fx::Hearts(self.t / 2.0)),
            Act::Dizzy => fx.push(Fx::Stars(self.t / 2.6)),
            Act::Sleep if self.t > 1.5 => fx.push(Fx::Zzz(self.t - 1.5)),
            Act::Roar => {
                fx.push(Fx::Breath(self.t / 1.25, self.loud));
                fx.push(Fx::Bubble(self.t / 1.25, self.loud));
            }
            Act::Sneeze if self.t > 0.45 => fx.push(Fx::Breath((self.t - 0.45) / 0.45, 0.0)),
            _ => {}
        }
        Pose {
            root: self.root, pointer: i.p, k: self.k, facing: self.facing, mix: self.mix, head: self.head, roll: self.roll, time: self.time,
            rope: self.rope.clone(),
            reach: if calm { [reach(self.tap[0], i.held[0] || both), reach(self.tap[1], i.held[1] || both)] } else { [0.0; 2] },
            eyes: match a {
                Act::Purr | Act::Roar => Eyes::Happy,
                Act::Sleep => Eyes::Closed,
                Act::Sneeze if self.t > 0.2 => Eyes::Closed,
                Act::Dizzy => Eyes::Swirl,
                _ => Eyes::Open,
            },
            blink: if self.next_blink < 0.0 { 1.0 - ((self.next_blink + 0.08).abs() / 0.08).min(1.0) } else { 0.0 },
            mouth: self.mouth, flame: self.flame, sway: 1.0 - self.mix.trail, fx,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const DT: f32 = 1.0 / 60.0;

    fn rho() -> Brain {
        Brain::new(120.0, (500.0, 400.0))
    }
    fn still(b: &mut Brain, secs: f32) -> Pose {
        let i = Input { p: b.last.unwrap_or((500.0, 400.0)), ..Input::default() };
        let mut p = b.step(DT, &i);
        for _ in 0..(secs / DT) as usize { p = b.step(DT, &i) }
        p
    }
    /// Swings the pointer left and right; returns every act seen.
    fn swing(b: &mut Brain, width: f32, period: f32) -> Vec<Act> {
        let mut seen = vec![];
        for n in 0..120 {
            let ph = (n as f32 * DT / period).fract();
            let tri = if ph < 0.5 { ph * 2.0 } else { 2.0 - ph * 2.0 };
            b.step(DT, &Input { p: (500.0 + tri * width, 400.0), ..Input::default() });
            seen.push(b.act);
        }
        seen
    }

    #[test]
    fn runs_then_settles_with_snout_behind_the_pointer() {
        let mut b = rho();
        for n in 0..60 {
            b.step(DT, &Input { p: (500.0 + n as f32 * 12.0, 400.0), ..Input::default() });
        }
        assert_eq!(b.act, Act::Run);
        assert!(b.facing > 0.9 && b.mix.trail > 0.9);
        let p = still(&mut b, 2.0);
        assert_eq!(b.act, Act::Idle);
        assert!(p.mix.trail < 0.01);
        assert!(p.root.0 < p.pointer.0 && p.root.1 > p.pointer.1, "body sits below and behind: {:?}", p.root);
    }
    #[test]
    fn gentle_shake_purrs_and_hard_shake_makes_dizzy() {
        let s = swing(&mut rho(), 70.0, 0.3);
        assert!(s.contains(&Act::Purr) && !s.contains(&Act::Dizzy));
        let s = swing(&mut rho(), 260.0, 0.26);
        assert!(s.contains(&Act::Dizzy) && !s.contains(&Act::Purr));
    }
    #[test]
    fn clicks_put_the_matching_paw_on_the_pointer() {
        for (button, paws) in [(0, [true, false]), (1, [false, true]), (2, [true, true])] {
            let mut b = rho();
            still(&mut b, 0.2);
            let mut i = Input { p: (500.0, 400.0), ..Input::default() };
            i.press[button] = 1;
            i.held[button] = true;
            b.step(DT, &i);
            i.press[button] = 0;
            let mut p = b.step(DT, &i);
            for _ in 0..6 { p = b.step(DT, &i) }
            assert_eq!(p.reach.map(|r| r > 0.95), paws, "button {button}");
            assert!(p.fx.iter().any(|f| matches!(f, Fx::Sparks(..))));
            assert_eq!(still(&mut b, 1.0).reach, [0.0, 0.0]);
        }
    }
    #[test]
    fn hold_and_move_drags() {
        let mut b = rho();
        let mut i = Input { p: (500.0, 400.0), press: [1, 0, 0], held: [true, false, false], ..Input::default() };
        b.step(DT, &i);
        i.press = [0; 3];
        for _ in 0..20 { i.p.0 += 3.0; b.step(DT, &i); }
        assert_eq!(b.act, Act::Drag);
        still(&mut b, 0.5);
        assert_eq!(b.act, Act::Idle);
    }
    #[test]
    fn scroll_rolls_and_comes_back_upright() {
        let mut b = rho();
        for n in 0..40 {
            b.step(DT, &Input { p: (500.0, 400.0), scroll: if n % 6 == 0 { 1.0 } else { 0.0 }, ..Input::default() });
        }
        assert_eq!(b.act, Act::Roll);
        assert!(b.roll > 1.0 && b.mix.ring > 0.9);
        let p = still(&mut b, 2.0);
        assert!(p.roll == 0.0 && p.mix.ring == 0.0);
    }
    #[test]
    fn sleeps_when_left_alone_and_wakes() {
        let mut b = rho();
        still(&mut b, 45.0);
        assert_eq!(b.act, Act::Sleep);
        assert!(b.pace() > 0.0);
        b.step(DT, &Input { p: (520.0, 400.0), ..Input::default() });
        assert_ne!(b.act, Act::Sleep);
        let mut b = rho();
        b.sleep_after = None;
        still(&mut b, 90.0);
        assert_ne!(b.act, Act::Sleep);
    }
    #[test]
    fn volume_and_new_windows_get_a_reaction() {
        let mut b = rho();
        let p = b.step(DT, &Input { p: (500.0, 400.0), volume: Some(0.8), ..Input::default() });
        assert!(b.act == Act::Roar && p.fx.contains(&Fx::Bubble(0.0, 0.8)));
        let mut b = rho();
        b.step(DT, &Input { p: (500.0, 400.0), opened: true, ..Input::default() });
        assert_eq!(b.act, Act::Spin);
        still(&mut b, 1.5);
        assert_eq!(b.act, Act::Idle);
    }
    #[test]
    fn poses_stay_finite_through_jumps() {
        let mut b = rho();
        for n in 0..600 {
            let p = b.step(DT, &Input { p: ((n * 7919 % 2880) as f32, (n * 104729 % 1800) as f32), ..Input::default() });
            assert!(p.root.0.is_finite() && p.rope.iter().all(|q| q.0.is_finite() && q.1.is_finite()));
        }
    }
}
