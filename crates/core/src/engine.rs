//! Turns InputState + Profile into OutputFrame and Lamps.
use crate::{model::*, profile::*};
use std::time::Duration;

const PULSE: f32 = 0.040;
/// Pause between queued pulses, so a game polling at 30 fps sees each one.
const GAP: f32 = 0.040;
const MAX_QUEUED: u32 = 16;
const HYSTERESIS: f32 = 0.05;
/// Where a bare `Source::Axis` counts as pressed for keys and buttons.
const AXIS_AS_BUTTON: f32 = 0.5;
/// Travel a resting stick must cover before it counts as moving: more than the idle
/// jitter of +-2 steps of the 10-bit sensor (4/512), so a still stick is silent.
const TRACK_SLACK: f32 = 0.009;
/// Spreads sensor steps and the slack catch-up over a few mouse frames.
const TRACK_SMOOTH: f32 = 0.010;
/// Pad deflection follows this average of the stick speed, and ends after a quiet spell.
const SPEED_SMOOTH: f32 = 0.040;
const SPEED_QUIET: f32 = 0.080;
/// Stick speed (centre-to-edge travels per second) that gives full pad deflection at scale 1.
const FULL_SPEED: f32 = 2.0;
/// Smallest deflection of a moving stick; games ignore less.
const MIN_DEFLECTION: f32 = 0.15;
/// Mouse travels (centre-to-edge) per second with the stick at the end stop.
const EDGE_TRAVELS: f32 = 2.0;
const SCAN_LAMPS_PER_SEC: f32 = 25.0;

/// Emits queued pulses one by one; each lasts at least one tick.
#[derive(Clone, Default)]
struct Pulser { queued: u32, on: bool, left: f32 }
impl Pulser {
    fn push(&mut self, n: u32) { self.queued = (self.queued + n).min(MAX_QUEUED); }
    fn advance(&mut self, dt: f32) -> bool {
        self.left -= dt;
        if self.left <= 0.0 {
            if self.on { self.on = false; self.left = GAP; }
            else if self.queued > 0 { self.queued -= 1; self.on = true; self.left = PULSE; }
            else { self.left = 0.0; }
        }
        self.on
    }
}

/// Memory of one binding, matched by its position in the profile.
#[derive(Clone, Default)]
struct Slot { active: bool, latched: bool, out: bool, turbo_left: f32, turbo_on: bool, steps: Pulser, taps: Pulser }
impl Slot {
    fn turbo(&mut self, active: bool, hz: f32, dt: f32) -> bool {
        if !active { self.turbo_on = false; self.turbo_left = 0.0; return false; }
        if !(hz.is_finite() && hz > 0.0) { return true; }
        let half = 0.5 / hz.clamp(0.1, 60.0);
        self.turbo_left -= dt;
        if self.turbo_left <= 0.0 {
            self.turbo_on = !self.turbo_on;
            self.turbo_left += half;
            if self.turbo_left <= 0.0 { self.turbo_left = half; }
        }
        self.turbo_on
    }
}

/// Movement of one axis with `AxisStyle::Track`.
#[derive(Clone, Default)]
struct Tracker { seen: bool, at: f32, dir: f32, pending: f32, speed: f32, quiet: f32 }
impl Tracker {
    /// Returns (mouse travel for this tick, pad deflection).
    fn advance(&mut self, v: f32, edge: f32, dt: f32) -> (f32, f32) {
        if !self.seen { self.seen = true; self.at = v; }
        let mut step = v - self.at;
        // Onward movement counts at once. A start or reversal must first exceed the slack,
        // and then counts in full, so no travel is lost.
        if step * self.dir <= 0.0 && step.abs() <= TRACK_SLACK { step = 0.0; }
        if step != 0.0 { self.at = v; self.dir = step.signum(); self.quiet = 0.0; } else { self.quiet += dt; }

        self.pending += step;
        let mut travel = self.pending * (1.0 - (-dt / TRACK_SMOOTH).exp());
        if (self.pending - travel).abs() < 1e-4 { travel = self.pending; }
        self.pending -= travel;

        if dt > 0.0 { self.speed += (step / dt - self.speed) * (1.0 - (-dt / SPEED_SMOOTH).exp()); }
        if self.quiet >= SPEED_QUIET { self.speed = 0.0; }
        let mut pad = 0.0;
        if self.speed != 0.0 {
            pad = (MIN_DEFLECTION + (1.0 - MIN_DEFLECTION) * (self.speed.abs() / FULL_SPEED).min(1.0)).copysign(self.speed);
        }
        let edge = finite(edge, 1.0).clamp(0.0, 1.0);
        // Uses the filtered position, so jitter cannot flicker around the edge.
        if edge < 1.0 && self.at.abs() > edge {
            let push = ((self.at.abs() - edge) / (1.0 - edge)).min(1.0).copysign(self.at);
            travel += push * EDGE_TRAVELS * dt;
            pad += push;
        }
        (travel, pad)
    }
}

fn finite(v: f32, fallback: f32) -> f32 { if v.is_finite() { v } else { fallback } }

fn past(was: bool, v: f32, threshold: f32) -> bool {
    let t = finite(threshold, AXIS_AS_BUTTON).clamp(0.01, 1.0);
    if was { v > t - HYSTERESIS.min(t / 2.0) } else { v >= t }
}

/// Applies deadzone, saturation, curve and invert. Sticks: -1..=1, pedals: 0..=1
/// (an inverted pedal rests at 1). With `AxisStyle::Track` only invert applies.
pub fn shape(axis: Axis, v: f32, t: &AxisTuning) -> f32 {
    let track = matches!(t.style, AxisStyle::Track { .. });
    let t = &if track { AxisTuning { deadzone: 0.0, saturation: 1.0, curve: 1.0, ..*t } } else { *t };
    let dead = finite(t.deadzone, 0.0).clamp(0.0, 0.95);
    let full = finite(t.saturation, 1.0).clamp(dead + 0.01, 1.0);
    let v = finite(v, 0.0);
    let m = ((v.abs() - dead) / (full - dead)).clamp(0.0, 1.0).powf(finite(t.curve, 1.0).clamp(0.1, 10.0));
    match (axis.is_pedal(), t.invert) {
        (true, false) => if v > 0.0 { m } else { 0.0 },
        (true, true) => 1.0 - if v > 0.0 { m } else { 0.0 },
        (false, inv) => if (v < 0.0) != inv { -m } else { m },
    }
}

#[derive(Default)]
pub struct Engine {
    slots: Vec<Slot>,
    /// False until one tick has recorded what was already held; edges only count after that.
    primed: bool,
    gear: Option<i8>,
    tuner: u8,
    trackers: [Tracker; 8],
    mouse_rest: [f32; 2],
    scan: f32,
}
impl Engine {
    pub fn new() -> Self { Self::default() }
    /// Drops latches, taps and edge history. Call on profile change or disarm.
    pub fn reset(&mut self) { *self = Self::default(); }

    pub fn tick(&mut self, input: &InputState, profile: &Profile, dt: Duration) -> OutputFrame {
        if self.slots.len() != profile.bindings.len() {
            self.slots = vec![Slot::default(); profile.bindings.len()];
            self.primed = false;
        }
        let dt = dt.as_secs_f32();
        let primed = self.primed;
        let axes: [f32; 8] = std::array::from_fn(|i| shape(Axis::ALL[i], input.axes[i], &profile.tuning[i]));
        let tracked: [Option<(f32, f32)>; 8] = std::array::from_fn(|i| match profile.tuning[i].style {
            AxisStyle::Track { edge } => Some(self.trackers[i].advance(axes[i], edge, dt)),
            AxisStyle::Position => None,
        });

        let mut shift = 0;
        if matches!(input.gear, -2 | -1 | 1..=5) {
            if let (true, Some(old)) = (primed, self.gear) { shift = (input.gear - old).signum() as i32; }
            self.gear = Some(input.gear);
        }
        let tuner = input.tuner & 15;
        // Shortest way round, so 15 -> 0 is one click clockwise.
        let mut clicks = (tuner as i32 - self.tuner as i32).rem_euclid(16);
        if clicks > 8 { clicks -= 16; }
        if !primed { clicks = 0; }
        self.tuner = tuner;

        let mut f = OutputFrame::default();
        let mut pad = [0f32; 6];
        let mut mouse = [0f32; 2];
        for (b, s) in profile.bindings.iter().zip(&mut self.slots) {
            let mut steps = |dir: Dir, n: i32| {
                let n = if dir == Dir::Pos { n } else { -n };
                if n > 0 { s.steps.push(n as u32); }
                s.steps.advance(dt)
            };
            let active = match b.source {
                Source::Button(x) => input.pressed(x),
                Source::Axis(a) => past(s.active, axes[a.index()].abs(), AXIS_AS_BUTTON),
                Source::AxisZone { axis, dir, threshold } => {
                    let v = axes[axis.index()];
                    past(s.active, if dir == Dir::Pos { v } else { -v }, threshold)
                }
                Source::Gear(g) => g != 0 && input.gear == g,
                Source::GearShift(d) => steps(d, shift),
                Source::Tuner(p) => tuner == p,
                Source::TunerStep(d) => steps(d, clicks),
            };
            // A shift or click is one event, so its end is not a second change.
            let is_pulse = matches!(b.source, Source::GearShift(_) | Source::TunerStep(_));
            let rose = primed && active && !s.active;
            let fell = primed && !active && s.active;
            s.active = active;
            let on = match b.mode {
                Mode::Hold => active,
                Mode::Latch => { s.latched ^= rose; s.latched }
                Mode::Turbo { hz } => s.turbo(active, hz, dt),
                Mode::Tap | Mode::TapOnChange => {
                    if rose || (fell && b.mode == Mode::TapOnChange && !is_pulse) { s.taps.push(1); }
                    s.taps.advance(dt)
                }
            };
            let turbo = matches!(b.mode, Mode::Turbo { .. });
            let pressed = on && !s.out && (primed || turbo);
            s.out = on;
            let amount = match (b.source, b.mode) {
                (Source::Axis(a), Mode::Hold) => axes[a.index()],
                (Source::Axis(a), _) if on && axes[a.index()] < 0.0 => -1.0,
                _ => on as u8 as f32,
            };
            let scaled = |amount: f32, k: f32| amount * finite(k, 0.0).clamp(-1e6, 1e6);
            let track = match (b.source, b.mode) { (Source::Axis(a), Mode::Hold) => tracked[a.index()], _ => None };
            let travel = track.map_or(amount * dt, |t| t.0);
            match b.target {
                Target::PadButton(p) => if on { f.pad.buttons |= 1 << p.index() },
                Target::PadAxis { axis, scale } => pad[axis.index()] += scaled(track.map_or(amount, |t| t.1), scale),
                Target::Key(k) => if on { f.keys.insert(k); },
                Target::MouseButton(m) => if on { f.mouse_buttons.insert(m); },
                Target::MouseX(speed) => mouse[0] += scaled(travel, speed),
                Target::MouseY(speed) => mouse[1] += scaled(travel, speed),
                Target::Wheel(n) => if pressed { f.wheel = f.wheel.saturating_add(n) },
            }
        }
        for a in PadAxis::ALL {
            let min = if matches!(a, PadAxis::LT | PadAxis::RT) { 0.0 } else { -1.0 };
            f.pad.axes[a.index()] = pad[a.index()].clamp(min, 1.0);
        }
        let mut whole = [0i32; 2];
        for i in 0..2 {
            let v = mouse[i] + self.mouse_rest[i];
            // Nearest pixel; ties to even, so a rest of exactly one half stays put.
            let px = v.round_ties_even();
            whole[i] = px as i32;
            self.mouse_rest[i] = v - px;
        }
        [f.mouse_dx, f.mouse_dy] = whole;
        self.primed = true;
        f
    }

    pub fn lamps(&mut self, input: &InputState, profile: &Profile, dt: Duration) -> Lamps {
        let base = profile.lamp_brightness.min(15);
        let mut l = Lamps::default();
        let count = l.0.len();
        match profile.lamp_mode {
            LampMode::Off => {}
            LampMode::AllOn => l.0 = [base; 38],
            LampMode::Reactive => {
                for b in &profile.bindings {
                    if let Source::Button(x) = b.source && let Some(i) = x.lamp() { l.0[i] = base; }
                }
                for x in Button::ALL.iter().filter(|x| input.pressed(**x)) {
                    if let Some(i) = x.lamp() { l.0[i] = 15; }
                }
                if let Some(i) = Lamps::gear(input.gear) { l.0[i] = 15; }
            }
            LampMode::Scan => {
                self.scan = (self.scan + dt.as_secs_f32() * SCAN_LAMPS_PER_SEC) % count as f32;
                l.0 = [base; 38];
                for (back, v) in [15u8, 11, 7, 3].into_iter().enumerate() {
                    let i = (self.scan as usize + count - back) % count;
                    l.0[i] = v.max(base);
                }
            }
        }
        l
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const MS4: Duration = Duration::from_millis(4);
    const KEY: Target = Target::Key(Key::A);

    struct Rig { e: Engine, p: Profile, i: InputState }
    impl Rig {
        fn new(b: &[(Source, Target, Mode)]) -> Self {
            let bindings = b.iter().map(|&(source, target, mode)| Binding { source, target, mode }).collect();
            let tuning = [AxisTuning { deadzone: 0.0, ..Default::default() }; 8];
            Self { e: Engine::new(), p: Profile { bindings, tuning, ..Default::default() }, i: InputState { gear: -1, ..Default::default() } }
        }
        fn one(s: Source, t: Target, m: Mode) -> Self { Self::new(&[(s, t, m)]) }
        fn tick(&mut self) -> OutputFrame { self.e.tick(&self.i, &self.p, MS4) }
        fn key(&mut self) -> bool { self.tick().keys.contains(&Key::A) }
        /// Number of separate key presses over `n` ticks, and the ticks held.
        fn presses(&mut self, n: usize) -> (usize, usize) {
            let (mut was, mut count, mut held) = (false, 0, 0);
            for _ in 0..n { let k = self.key(); count += (k && !was) as usize; held += k as usize; was = k; }
            (count, held)
        }
        fn axis(&mut self, a: Axis, v: f32) -> &mut Self { self.i.axes[a.index()] = v; self }
    }
    fn near(a: f32, b: f32) -> bool { (a - b).abs() < 1e-3 }

    #[test]
    fn tuning() {
        let t = AxisTuning { deadzone: 0.2, saturation: 0.8, curve: 2.0, ..Default::default() };
        let x = |v, t: &AxisTuning| shape(Axis::AimX, v, t);
        assert_eq!((x(0.2, &t), x(0.8, &t), x(-1.0, &t)), (0.0, 1.0, -1.0));
        assert!(x(0.21, &t) < 0.01 && near(x(0.5, &t), 0.25) && near(x(-0.5, &t), -0.25));
        let inv = AxisTuning { invert: true, ..t };
        assert!(near(x(0.5, &inv), -0.25));
        assert_eq!((shape(Axis::PedalLeft, 0.0, &inv), shape(Axis::PedalLeft, 1.0, &inv), shape(Axis::PedalLeft, -1.0, &t)), (1.0, 0.0, 0.0));
        let bad = AxisTuning { deadzone: f32::NAN, saturation: -3.0, curve: f32::INFINITY, ..Default::default() };
        for v in [f32::NAN, f32::INFINITY, -1.0, 0.0, 0.5] { assert!((-1.0..=1.0).contains(&x(v, &bad))); }
    }

    #[test]
    fn hold_every_digital_source() {
        for (s, set) in [
            (Source::Button(Button::Eject), (|i: &mut InputState| i.set(Button::Eject, true)) as fn(&mut InputState)),
            (Source::Gear(3), |i| i.gear = 3),
            (Source::Tuner(7), |i| i.tuner = 7),
            (Source::Axis(Axis::AimX), |i| i.axes[0] = -0.9),
            (Source::AxisZone { axis: Axis::AimX, dir: Dir::Neg, threshold: 0.5 }, |i| i.axes[0] = -0.6),
        ] {
            let mut r = Rig::one(s, KEY, Mode::Hold);
            assert!(!r.key(), "{s:?}");
            set(&mut r.i);
            assert!(r.key() && r.key(), "{s:?}");
        }
        let mut r = Rig::one(Source::Gear(0), KEY, Mode::Hold);
        r.i.gear = 0;
        assert!(!r.key());
    }

    #[test]
    fn zone_does_not_chatter() {
        let mut r = Rig::one(Source::AxisZone { axis: Axis::PedalLeft, dir: Dir::Pos, threshold: 0.5 }, KEY, Mode::Hold);
        let mut run = |v| r.axis(Axis::PedalLeft, v).key();
        assert_eq!([0.49, 0.5, 0.48, 0.46, 0.44, 0.49].map(&mut run), [false, true, true, true, false, false]);
        // A zero threshold must not be active at rest.
        r.p.bindings[0].source = Source::AxisZone { axis: Axis::PedalLeft, dir: Dir::Pos, threshold: 0.0 };
        r.e.reset();
        assert!(!r.axis(Axis::PedalLeft, 0.0).key());
    }

    #[test]
    fn latch_and_reset() {
        let mut r = Rig::one(Source::Button(Button::F1), KEY, Mode::Latch);
        let mut out = vec![];
        for on in [false, true, true, false, true, false] { r.i.set(Button::F1, on); out.push(r.key()); }
        assert_eq!(out, [false, true, true, true, false, false]);
        r.i.set(Button::F1, true);
        assert!(r.key());
        r.e.reset();
        assert!(!r.key(), "a button held through a reset is not a press");
    }

    #[test]
    fn turbo_rate() {
        let mut r = Rig::one(Source::Button(Button::F1), KEY, Mode::Turbo { hz: 10.0 });
        r.i.set(Button::F1, true);
        let (n, held) = r.presses(250);
        assert!((10..=11).contains(&n) && (110..=140).contains(&held), "{n} {held}");
        r.p.bindings[0].mode = Mode::Turbo { hz: f32::NAN };
        assert!(r.key() && r.key());
    }

    #[test]
    fn tap_and_tap_on_change() {
        let mut r = Rig::one(Source::Button(Button::F1), KEY, Mode::Tap);
        r.key();
        r.i.set(Button::F1, true);
        assert_eq!(r.presses(100), (1, 10));
        r.i.set(Button::F1, false);
        assert_eq!(r.presses(100).0, 0);

        let mut r = Rig::one(Source::Button(Button::ToggleFuel), KEY, Mode::TapOnChange);
        r.i.set(Button::ToggleFuel, true);
        assert_eq!(r.presses(50).0, 0, "switch already on at start");
        r.i.set(Button::ToggleFuel, false);
        assert_eq!(r.presses(50).0, 1);
        r.i.set(Button::ToggleFuel, true);
        r.key();
        r.i.set(Button::ToggleFuel, false);
        // One tap is already under way; the quick flip back must not swallow the second.
        assert_eq!(r.presses(100).0, 2);
        // Long ticks still show every pulse.
        r.i.set(Button::ToggleFuel, true);
        assert!(r.e.tick(&r.i, &r.p, Duration::from_millis(50)).keys.contains(&Key::A));
        assert!(r.e.tick(&r.i, &r.p, Duration::from_millis(50)).keys.is_empty());
    }

    #[test]
    fn gear_shift() {
        let mut r = Rig::new(&[(Source::GearShift(Dir::Pos), KEY, Mode::Hold), (Source::GearShift(Dir::Neg), Target::Key(Key::B), Mode::TapOnChange)]);
        r.i.gear = 4;
        assert_eq!(r.presses(30).0, 0, "first tick is silent");
        r.i.gear = 0;
        assert_eq!(r.presses(30).0, 0);
        r.i.gear = 4;
        assert_eq!(r.presses(30).0, 0, "back into the same gear");
        r.i.gear = 0; r.key(); r.i.gear = 5;
        assert_eq!(r.presses(30), (1, 10));
        r.i.gear = 4;
        let mut downs = 0;
        let mut was = false;
        for _ in 0..60 { let k = r.tick().keys.contains(&Key::B); downs += (k && !was) as i32; was = k; }
        assert_eq!(downs, 1);
        // Starting between gears: the first real gear is only a baseline.
        r.e.reset(); r.i.gear = 0; r.key(); r.i.gear = 5;
        assert_eq!(r.presses(30).0, 0);
        r.i.gear = -2; r.key(); r.i.gear = -1;
        assert_eq!(r.presses(60).0, 1);
    }

    #[test]
    fn tuner_step_wraps() {
        let mut r = Rig::one(Source::TunerStep(Dir::Pos), KEY, Mode::Hold);
        r.i.tuner = 15;
        assert_eq!(r.presses(30).0, 0);
        r.i.tuner = 0;
        assert_eq!(r.presses(30).0, 1);
        r.i.tuner = 3;
        assert_eq!(r.presses(100).0, 3, "one per click even when the dial spins");
        r.i.tuner = 15;
        assert_eq!(r.presses(100).0, 0);
        r.p.bindings[0].source = Source::TunerStep(Dir::Neg);
        r.i.tuner = 14;
        assert_eq!(r.presses(30).0, 1);
    }

    #[test]
    fn pad_axes_sum_and_clamp() {
        let ax = |axis, scale| Target::PadAxis { axis, scale };
        let mut r = Rig::new(&[
            (Source::Axis(Axis::PedalRight), ax(PadAxis::LY, -1.0), Mode::Hold),
            (Source::Axis(Axis::PedalLeft), ax(PadAxis::LY, 1.0), Mode::Hold),
            (Source::Axis(Axis::Rotation), ax(PadAxis::LT, -1.0), Mode::Hold),
            (Source::Axis(Axis::Rotation), ax(PadAxis::RT, 5.0), Mode::Hold),
            (Source::Button(Button::F1), ax(PadAxis::RX, -0.5), Mode::Hold),
            (Source::Button(Button::F2), Target::PadButton(PadButton::DRight), Mode::Hold),
        ]);
        r.axis(Axis::PedalRight, 1.0).axis(Axis::PedalLeft, 0.25).axis(Axis::Rotation, 0.5);
        r.i.set(Button::F1, true); r.i.set(Button::F2, true);
        let f = r.tick();
        assert_eq!((f.pad.axes, f.pad.buttons), ([0.0, -0.75, -0.5, 0.0, 0.0, 1.0], 1 << 14));
        r.axis(Axis::Rotation, -0.5);
        assert_eq!(r.tick().pad.axes[4..], [0.5, 0.0]);
    }

    #[test]
    fn mouse_keeps_the_remainder() {
        let mut r = Rig::new(&[(Source::Axis(Axis::AimX), Target::MouseX(100.0), Mode::Hold), (Source::Button(Button::F1), Target::MouseY(-50.0), Mode::Hold)]);
        r.axis(Axis::AimX, 0.5).i.set(Button::F1, true);
        let (mut x, mut y) = (0, 0);
        for _ in 0..500 { let f = r.tick(); x += f.mouse_dx; y += f.mouse_dy; }
        assert!((x - 100).abs() <= 1 && (y + 100).abs() <= 1, "{x} {y}");
    }

    const STEP: f32 = 1.0 / 512.0;
    fn tracking(edge: f32, target: Target) -> Rig {
        let mut r = Rig::one(Source::Axis(Axis::AimX), target, Mode::Hold);
        r.p.tuning[0].style = AxisStyle::Track { edge };
        r
    }
    /// Repeatable idle noise of -2..=2 sensor steps.
    fn jitter(n: usize) -> f32 { [0, 2, -1, 1, -2, 0, 1, -2, 2, -1][n * 7 % 10] as f32 * STEP }
    impl Rig {
        fn at(&mut self, v: f32, ms: u64) -> OutputFrame { self.i.axes[0] = v; self.e.tick(&self.i, &self.p, Duration::from_millis(ms)) }
        /// Moves to `to` in `ms` total, then rests 100 ms. Returns the pixels sent.
        fn sweep(&mut self, from: f32, to: f32, ms: u64, dt: u64) -> i32 {
            let n = ms / dt;
            let moved: i32 = (1..=n).map(|k| self.at(from + (to - from) * k as f32 / n as f32, dt).mouse_dx).sum();
            moved + (0..100 / dt).map(|_| self.at(to, dt).mouse_dx).sum::<i32>()
        }
    }

    #[test]
    fn tracked_stick_at_rest_is_silent() {
        for target in [Target::MouseX(5000.0), Target::PadAxis { axis: PadAxis::RX, scale: 3.0 }] {
            for rest in [0.0, -0.29, 0.67] {
                let mut r = tracking(0.85, target);
                for n in 0..2500 { assert_eq!(r.at(rest + jitter(n), 4), OutputFrame::default(), "{target:?} {rest} tick {n}"); }
                // Also after a real move: a short settling, then nothing.
                for n in 0..50 { r.at(rest - n as f32 * 0.005, 4); }
                for n in 0..2500 {
                    let f = r.at(rest - 0.245 + jitter(n), 4);
                    assert!(n < 50 || f == OutputFrame::default(), "{target:?} {rest} settle {n}");
                }
            }
        }
    }

    #[test]
    fn tracked_mouse_total_is_exact() {
        for dt in [1, 4, 7, 16, 50] {
            // 20 s end to end is about one sensor step per 20 ms.
            for ms in [200, 1000, 20000] {
                let mut r = tracking(1.0, Target::MouseX(1000.0));
                r.at(-0.8, dt);
                assert_eq!(r.sweep(-0.8, 0.7, ms, dt), 1500, "dt {dt} over {ms}");
                assert_eq!(r.sweep(0.7, -0.8, ms, dt), -1500, "back, dt {dt} over {ms}");
            }
        }
        let mut r = tracking(1.0, Target::MouseX(1000.0));
        r.p.tuning[0].invert = true;
        r.at(0.0, 4);
        assert_eq!(r.sweep(0.0, 0.5, 200, 4), -500);
        // Small sub-slack steps in one direction add up too.
        let mut r = tracking(1.0, Target::MouseX(1000.0));
        r.at(0.0, 4);
        let total: i32 = (1..=100).flat_map(|k| [k; 20]).map(|k| r.at(k as f32 * STEP, 4).mouse_dx).sum();
        assert!((total - 195).abs() <= 1, "{total}");
    }

    #[test]
    fn tracked_pad_follows_speed_and_stops() {
        for dt in [1u64, 4, 16] {
            let run = |per_sec: f32| {
                let mut r = tracking(1.0, Target::PadAxis { axis: PadAxis::RX, scale: 1.0 });
                r.at(-0.5, dt);
                let n = 400 / dt;
                let mut last = 0.0;
                for k in 1..=n { last = r.at(-0.5 + per_sec * (k * dt) as f32 / 1000.0, dt).pad.axes[2]; }
                let stop = r.i.axes[0];
                let mut quiet = 0;
                while r.at(stop, dt).pad.axes[2] != 0.0 { quiet += dt; assert!(quiet <= 100, "dt {dt}"); }
                last
            };
            let (slow, mid, fast) = (run(0.1), run(1.0), run(3.0));
            assert!((MIN_DEFLECTION..0.3).contains(&slow) && (0.5..0.65).contains(&mid) && fast > 0.95, "dt {dt}: {slow} {mid} {fast}");
            assert!((run(-1.0) + mid).abs() < 1e-3);
        }
    }

    #[test]
    fn tracked_edge_keeps_turning() {
        for dt in [1u64, 4, 20] {
            let turn = |edge, at| {
                let mut r = tracking(edge, Target::MouseX(1000.0));
                (0..1000 / dt).map(|_| r.at(at, dt).mouse_dx).sum::<i32>()
            };
            assert!((turn(0.8, 1.0) - 2000).abs() <= 1 && (turn(0.8, -0.9) + 1000).abs() <= 1, "dt {dt}");
            assert_eq!((turn(0.8, 0.79), turn(1.0, 1.0)), (0, 0));
        }
        let mut r = tracking(0.8, Target::PadAxis { axis: PadAxis::RX, scale: 1.0 });
        assert!(near(r.at(0.9, 4).pad.axes[2], 0.5));
        let mut r = tracking(0.8, Target::PadAxis { axis: PadAxis::RX, scale: 1.0 });
        assert_eq!(r.at(-1.0, 4).pad.axes[2], -1.0);
    }

    #[test]
    fn tracked_zone_reads_the_position() {
        let mut r = tracking(0.85, KEY);
        r.p.bindings[0].source = Source::AxisZone { axis: Axis::AimX, dir: Dir::Pos, threshold: 0.5 };
        for _ in 0..50 { assert!(r.at(0.6, 4).keys.contains(&Key::A)); }
    }

    #[test]
    fn wheel() {
        let mut r = Rig::one(Source::Button(Button::ZoomIn), Target::Wheel(2), Mode::Hold);
        let run = |r: &mut Rig| (0..250).map(|_| r.tick().wheel).sum::<i32>();
        assert_eq!(run(&mut r), 0);
        r.i.set(Button::ZoomIn, true);
        assert_eq!(run(&mut r), 2);
        r.p.bindings[0].mode = Mode::Turbo { hz: 5.0 };
        assert!((10..=12).contains(&run(&mut r)));
    }

    #[test]
    fn bad_numbers_never_reach_the_output() {
        for (bad, track) in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, f32::MAX].into_iter().flat_map(|b| [(b, false), (b, true)]) {
            let style = if track { AxisStyle::Track { edge: bad } } else { AxisStyle::Position };
            let a = Source::Axis(Axis::AimX);
            let mut r = Rig::new(&[
                (a, Target::PadAxis { axis: PadAxis::LX, scale: bad }, Mode::Hold), (a, Target::PadAxis { axis: PadAxis::LX, scale: -bad }, Mode::Hold),
                (a, Target::MouseX(bad), Mode::Hold), (a, Target::MouseX(-bad), Mode::Turbo { hz: bad }),
                (Source::AxisZone { axis: Axis::AimX, dir: Dir::Pos, threshold: bad }, KEY, Mode::Hold),
            ]);
            r.p.tuning = [AxisTuning { deadzone: bad, saturation: bad, curve: bad, invert: false, style }; 8];
            for v in [0.0, 1.0, bad] {
                let f = r.axis(Axis::AimX, v).tick();
                assert!(f.pad.axes.iter().all(|v| (-1.0..=1.0).contains(v)));
            }
            r.p.bindings.truncate(3);
            r.p.bindings[2].target = Target::MouseX(100.0);
            r.axis(Axis::AimX, 1.0).tick();
            assert!(r.e.mouse_rest[0].is_finite());
        }
    }

    #[test]
    fn lamp_modes() {
        let mut r = Rig::new(&[(Source::Button(Button::Eject), KEY, Mode::Hold), (Source::Button(Button::RightJoyFire), KEY, Mode::Hold)]);
        r.i.gear = 2;
        r.i.set(Button::Comm5, true);
        let lamps = |r: &mut Rig, m, b| { r.p.lamp_mode = m; r.p.lamp_brightness = b; r.e.lamps(&r.i, &r.p, Duration::from_millis(33)).0 };
        let l = lamps(&mut r, LampMode::Reactive, 6);
        assert_eq!((l[0], l[29], l[34], l.iter().filter(|v| **v > 0).count()), (6, 15, 15, 3));
        assert_eq!(lamps(&mut r, LampMode::Off, 6), [0; 38]);
        assert_eq!(lamps(&mut r, LampMode::AllOn, 200), [15; 38]);
        let mut seen = std::collections::BTreeSet::new();
        for _ in 0..60 {
            let l = lamps(&mut r, LampMode::Scan, 2);
            assert!(l.iter().all(|v| *v >= 2));
            seen.insert(l.iter().position(|v| *v == 15).unwrap());
        }
        assert_eq!(seen.len(), 38);
    }
}
