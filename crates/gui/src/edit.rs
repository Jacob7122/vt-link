//! Editing logic without any drawing: the profile deck, control selection,
//! hardware listening, key capture, short tags and guided calibration.
use eframe::egui;
use vt_core::{model::*, profile::*};

/// The library plus one working copy, which is what the engine runs.
pub struct Deck {
    pub library: Vec<Profile>,
    pub work: Profile,
    /// Library entry the working copy came from; revert goes back to it.
    base: String,
}
impl Deck {
    pub fn new(library: Vec<Profile>, active: &Profile) -> Self {
        Self { base: active.name.clone(), work: active.clone(), library }
    }
    pub fn find(&self, name: &str) -> Option<&Profile> { self.library.iter().find(|p| p.name == name) }
    /// Name of the saved profile this session should come back to.
    pub fn base(&self) -> &str { &self.base }
    pub fn dirty(&self) -> bool { self.find(&self.base) != Some(&self.work) }
    /// Takes an edited working copy. A built-in is never changed: it forks.
    pub fn commit(&mut self, mut p: Profile) {
        if self.work.builtin {
            p.builtin = false;
            p.name = self.unique(&format!("{} CUSTOM", self.work.name));
        }
        self.work = p;
    }
    pub fn revert(&mut self) {
        if let Some(p) = self.find(&self.base).or(self.library.first()).cloned() { self.base = p.name.clone(); self.work = p; }
    }
    pub fn activate(&mut self, name: &str) -> bool {
        let Some(p) = self.find(name).cloned() else { return false };
        self.base = p.name.clone();
        self.work = p;
        true
    }
    /// Call after the working copy reached the disk.
    pub fn saved(&mut self) { self.base = self.work.name.clone(); self.put(self.work.clone()); }
    pub fn put(&mut self, p: Profile) {
        match self.library.iter_mut().find(|q| q.name == p.name) { Some(q) => *q = p, None => self.library.push(p) }
        self.library.sort_by_key(|p| (!p.builtin, if p.builtin { String::new() } else { p.name.to_lowercase() }));
    }
    /// Follows a rename on disk; unsaved edits to the active profile stay.
    pub fn renamed(&mut self, old: &str, p: Profile) {
        if self.base == old { self.base = p.name.clone(); self.work.name = p.name.clone(); }
        self.remove(old);
        self.put(p);
    }
    pub fn remove(&mut self, name: &str) { self.library.retain(|p| p.name != name || p.builtin); }
    pub fn unique(&self, want: &str) -> String {
        // Names become file names, so case does not make them different.
        let taken = |n: &str| self.library.iter().any(|p| p.name.eq_ignore_ascii_case(n)) || self.work.name.eq_ignore_ascii_case(n);
        if !taken(want) { return want.into(); }
        (2..).map(|i| format!("{want} {i}")).find(|n| !taken(n)).unwrap()
    }
    pub fn duplicate(&self, p: &Profile) -> Profile {
        Profile { name: self.unique(&format!("{} COPY", p.name)), builtin: false, ..p.clone() }
    }
}

/// What the editor points at: one physical control, or one slot of the shifter or tuner.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sel { Button(Button), Axis(Axis), Gear(i8), Shift(Dir), Tuner(u8), Dial(Dir) }
impl Sel {
    pub fn owns(self, s: &Source) -> bool {
        match (self, s) {
            (Sel::Button(a), Source::Button(b)) => a == *b,
            (Sel::Axis(a), Source::Axis(b) | Source::AxisZone { axis: b, .. }) => a == *b,
            (Sel::Gear(a), Source::Gear(b)) => a == *b,
            (Sel::Shift(a), Source::GearShift(b)) | (Sel::Dial(a), Source::TunerStep(b)) => a == *b,
            (Sel::Tuner(a), Source::Tuner(b)) => a == *b,
            _ => false,
        }
    }
    /// The source a new binding on this control starts with.
    pub fn source(self) -> Source {
        match self {
            Sel::Button(b) => Source::Button(b), Sel::Axis(a) => Source::Axis(a), Sel::Gear(g) => Source::Gear(g),
            Sel::Shift(d) => Source::GearShift(d), Sel::Tuner(n) => Source::Tuner(n), Sel::Dial(d) => Source::TunerStep(d),
        }
    }
    pub fn title(self) -> String {
        match self {
            Sel::Button(b) => b.label().into(), Sel::Axis(a) => axis_name(a).into(),
            Sel::Gear(g) => format!("Gear {}", gear_name(g)),
            Sel::Shift(Dir::Pos) => "Shift Up".into(), Sel::Shift(Dir::Neg) => "Shift Down".into(),
            Sel::Tuner(n) => format!("Tuner Position {n}"),
            Sel::Dial(Dir::Pos) => "Tuner Clockwise".into(), Sel::Dial(Dir::Neg) => "Tuner Counter-Clockwise".into(),
        }
    }
    pub fn bindings(self, p: &Profile) -> Vec<usize> {
        p.bindings.iter().enumerate().filter(|(_, b)| self.owns(&b.source)).map(|(i, _)| i).collect()
    }
}
pub const GEARS: [i8; 7] = [-2, -1, 1, 2, 3, 4, 5];
pub fn gear_name(g: i8) -> &'static str { match g { -2 => "R", -1 => "N", 1 => "1", 2 => "2", 3 => "3", 4 => "4", 5 => "5", _ => "-" } }
pub fn axis_name(a: Axis) -> &'static str {
    match a {
        Axis::AimX => "Aim X", Axis::AimY => "Aim Y", Axis::Rotation => "Rotation Lever", Axis::SightX => "Sight X", Axis::SightY => "Sight Y",
        Axis::PedalLeft => "Left Pedal", Axis::PedalMiddle => "Middle Pedal", Axis::PedalRight => "Right Pedal",
    }
}
/// Which way an axis zone points, in the pilot's words. +Y is down.
pub fn zone_name(a: Axis, d: Dir) -> &'static str {
    match (a, d) {
        (a, _) if a.is_pedal() => "Pressed",
        (Axis::AimY | Axis::SightY, Dir::Neg) => "Up", (Axis::AimY | Axis::SightY, Dir::Pos) => "Down",
        (_, Dir::Neg) => "Left", (_, Dir::Pos) => "Right",
    }
}

/// First control that moved between two snapshots.
pub fn detect(base: &InputState, now: &InputState) -> Option<Sel> {
    if let Some(b) = Button::ALL.iter().find(|b| if b.is_toggle() { now.pressed(**b) != base.pressed(**b) } else { now.pressed(**b) && !base.pressed(**b) }) {
        return Some(Sel::Button(*b));
    }
    if now.gear != base.gear && now.gear != 0 { return Some(Sel::Gear(now.gear)); }
    if now.tuner != base.tuner { return Some(Sel::Tuner(now.tuner)); }
    let moved = |a: &Axis| (now.axis(*a) - base.axis(*a)).abs();
    Axis::ALL.iter().copied().filter(|a| moved(a) > 0.45).max_by(|a, b| moved(a).total_cmp(&moved(b))).map(Sel::Axis)
}

/// Tag that fits under a button.
pub fn short(t: &Target) -> String {
    use PadAxis::*;
    match t {
        Target::PadButton(b) => match b {
            PadButton::DUp => "D-UP".into(), PadButton::DDown => "D-DN".into(), PadButton::DLeft => "D-LT".into(), PadButton::DRight => "D-RT".into(),
            b @ (PadButton::A | PadButton::B | PadButton::X | PadButton::Y) => format!("PAD {}", b.label()),
            b => b.label().to_uppercase(),
        },
        Target::PadAxis { axis, scale } => match axis {
            LT => "LT".into(), RT => "RT".into(),
            a => format!("{}{}", match a { LX => "LS X", LY => "LS Y", RX => "RS X", _ => "RS Y" }, if *scale < 0.0 { "-" } else { "+" }),
        },
        Target::Key(k) => k.label().to_uppercase(),
        Target::MouseButton(b) => match b { MouseButton::Left => "M-LEFT", MouseButton::Right => "M-RIGHT", MouseButton::Middle => "M-MID", MouseButton::Back => "M4", MouseButton::Forward => "M5" }.into(),
        Target::MouseX(v) => if *v < 0.0 { "MOUSE X-" } else { "MOUSE X+" }.into(),
        Target::MouseY(v) => if *v < 0.0 { "MOUSE Y-" } else { "MOUSE Y+" }.into(),
        Target::Wheel(n) => if *n < 0 { "WHEEL DN" } else { "WHEEL UP" }.into(),
    }
}
pub fn long(t: &Target) -> String {
    match t {
        Target::PadButton(b) => format!("Pad {}", b.label()),
        Target::PadAxis { axis, .. } => axis.label().into(),
        Target::Key(k) => format!("Key {}", k.label()),
        Target::MouseButton(b) => b.label().into(),
        Target::MouseX(_) => "Mouse Move X".into(),
        Target::MouseY(_) => "Mouse Move Y".into(),
        Target::Wheel(n) => if *n < 0 { "Wheel Down" } else { "Wheel Up" }.into(),
    }
}
/// Everything mapped to `sel`, joined; empty when unmapped.
pub fn tag(p: &Profile, sel: Sel) -> String {
    let mut out: Vec<String> = vec![];
    for b in p.bindings.iter().filter(|b| sel.owns(&b.source)) {
        let mut s = short(&b.target);
        // An analog source covers both directions, so the sign says nothing.
        if matches!(b.source, Source::Axis(_)) { s.truncate(s.trim_end_matches(['+', '-']).len()); }
        if !out.contains(&s) { out.push(s); }
    }
    out.join("  ")
}

pub fn key_from(k: egui::Key) -> Option<Key> {
    use egui::Key as E;
    Some(match k {
        E::ArrowDown => Key::Down, E::ArrowLeft => Key::Left, E::ArrowRight => Key::Right, E::ArrowUp => Key::Up,
        E::Backtick => Key::Grave, E::Equals | E::Plus => Key::Equal, E::OpenBracket | E::OpenCurlyBracket => Key::LBracket,
        E::CloseBracket | E::CloseCurlyBracket => Key::RBracket, E::Pipe => Key::Backslash, E::Colon => Key::Semicolon,
        E::Quote => Key::Apostrophe, E::Questionmark => Key::Slash, E::Exclamationmark => Key::Num1,
        E::ShiftLeft => Key::LShift, E::ShiftRight => Key::RShift, E::ControlLeft => Key::LCtrl, E::ControlRight => Key::RCtrl,
        E::AltLeft => Key::LAlt, E::AltRight => Key::RAlt,
        // The rest share their variant names.
        k => { let n = format!("{k:?}"); return Key::ALL.iter().copied().find(|v| format!("{v:?}") == n); }
    })
}
/// Takes the key a capture is waiting for, and swallows all other key input.
pub fn capture_key(ctx: &egui::Context) -> Option<Key> {
    ctx.input_mut(|i| {
        let mut got = None;
        i.events.retain(|e| match e {
            egui::Event::Key { key, physical_key, pressed: true, repeat: false, .. } => { got = got.or(key_from(physical_key.unwrap_or(*key))); false }
            egui::Event::Key { .. } | egui::Event::Text(_) => false,
            // Ctrl+C and friends arrive as clipboard events, not as keys.
            egui::Event::Copy => { got = got.or(Some(Key::C)); false }
            egui::Event::Cut => { got = got.or(Some(Key::X)); false }
            egui::Event::Paste(_) => { got = got.or(Some(Key::V)); false }
            _ => true,
        });
        got
    })
}

/// Guided calibration: rest position first, then the sweep.
#[derive(Clone, Debug)]
pub struct Capture { pub center: Option<[i32; 8]>, pub lo: [i32; 8], pub hi: [i32; 8] }
impl Capture {
    pub fn new() -> Self { Self { center: None, lo: [i32::MAX; 8], hi: [i32::MIN; 8] } }
    pub fn feed(&mut self, raw: &[i32; 8]) {
        for i in 0..8 { self.lo[i] = self.lo[i].min(raw[i]); self.hi[i] = self.hi[i].max(raw[i]); }
    }
    /// Ends the rest phase: the middle of what was seen is the centre.
    pub fn set_center(&mut self) {
        self.center = Some(std::array::from_fn(|i| (self.lo[i] + self.hi[i]) / 2));
    }
    /// How much of the expected travel an axis has shown, 0..1.
    pub fn swept(&self, a: Axis) -> f32 {
        let i = a.index();
        let (Some(c), full) = (self.center, 65472.0) else { return 0.0 };
        let need = full * if a.is_pedal() { 0.5 } else { 0.25 };
        let up = (self.hi[i] - c[i]) as f32 / need;
        (if a.is_pedal() { up } else { up.min((c[i] - self.lo[i]) as f32 / need) }).clamp(0.0, 1.0)
    }
    /// New calibration; axes that were not swept keep `old`. Also says which were done.
    pub fn finish(&self, old: &Calibration) -> (Calibration, Vec<Axis>) {
        let (mut cal, mut done) = (old.clone(), vec![]);
        let Some(c) = self.center else { return (cal, done) };
        for a in Axis::ALL.iter().copied().filter(|a| self.swept(*a) >= 1.0) {
            let i = a.index();
            // Pull the ends in 1.5% so full travel always reaches 100%.
            let max = self.hi[i] - (self.hi[i] - c[i]) * 3 / 200;
            cal.axes[i] = if a.is_pedal() { AxisCal { min: c[i], center: c[i], max } }
                else { AxisCal { min: self.lo[i] + (c[i] - self.lo[i]) * 3 / 200, center: c[i], max } };
            done.push(a);
        }
        (cal, done)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn deck() -> Deck {
        let b = Profile { name: "MECH".into(), builtin: true, ..Default::default() };
        let u = Profile { name: "Mine".into(), ..Default::default() };
        Deck::new(vec![b.clone(), u], &b)
    }
    fn bind(p: &Profile) -> Profile {
        let mut p = p.clone();
        p.bindings.push(Binding { source: Source::Button(Button::Start), target: Target::Key(Key::A), mode: Mode::Hold });
        p
    }
    #[test]
    fn editing_a_builtin_forks_it() {
        let mut d = deck();
        assert!(!d.dirty());
        d.commit(bind(&d.work));
        assert_eq!((d.work.name.as_str(), d.work.builtin, d.dirty()), ("MECH CUSTOM", false, true));
        assert!(d.find("MECH").unwrap().bindings.is_empty());
        // A second edit stays in the same copy.
        d.commit(bind(&d.work));
        assert_eq!((d.work.name.as_str(), d.work.bindings.len()), ("MECH CUSTOM", 2));
        d.revert();
        assert!(d.work.builtin && !d.dirty());
        d.commit(bind(&d.work)); d.saved();
        assert!(!d.dirty() && d.base() == "MECH CUSTOM");
        d.activate("MECH"); d.commit(bind(&d.work));
        assert_eq!(d.work.name, "MECH CUSTOM 2");
    }
    #[test]
    fn dirty_and_revert_on_a_user_profile() {
        let mut d = deck();
        assert!(d.activate("Mine"));
        d.commit(bind(&d.work));
        assert!(d.dirty() && d.work.name == "Mine");
        d.revert();
        assert!(!d.dirty() && d.work.bindings.is_empty());
        assert!(!d.activate("nope"));
    }
    #[test]
    fn duplicate_is_a_new_editable_profile() {
        let mut d = deck();
        let c = d.duplicate(d.find("MECH").unwrap());
        assert_eq!((c.name.as_str(), c.builtin), ("MECH COPY", false));
        d.put(c);
        assert_eq!(d.duplicate(d.find("MECH").unwrap()).name, "MECH COPY 2");
        d.remove("MECH");
        assert!(d.find("MECH").is_some(), "built-ins cannot be removed");
    }
    #[test]
    fn listening_finds_the_moved_control() {
        let base = InputState { gear: 1, ..Default::default() };
        let mut n = base.clone();
        assert_eq!(detect(&base, &n), None);
        n.axes[Axis::AimX.index()] = 0.3; assert_eq!(detect(&base, &n), None);
        n.axes[Axis::PedalLeft.index()] = 0.8; assert_eq!(detect(&base, &n), Some(Sel::Axis(Axis::PedalLeft)));
        n.gear = 0; assert_eq!(detect(&base, &n), Some(Sel::Axis(Axis::PedalLeft)));
        n.gear = 2; assert_eq!(detect(&base, &n), Some(Sel::Gear(2)));
        n.set(Button::Chaff, true); assert_eq!(detect(&base, &n), Some(Sel::Button(Button::Chaff)));
        // A flip switch counts in both directions, a held push button does not.
        let mut on = base.clone(); on.set(Button::ToggleFuel, true); on.set(Button::Start, true);
        let mut off = on.clone(); off.set(Button::ToggleFuel, false);
        assert_eq!(detect(&on, &off), Some(Sel::Button(Button::ToggleFuel)));
        off = on.clone(); off.set(Button::Start, false);
        assert_eq!(detect(&on, &off), None);
    }
    #[test]
    fn keys_map_by_name() {
        for (e, k) in [(egui::Key::A, Key::A), (egui::Key::Num7, Key::Num7), (egui::Key::F12, Key::F12), (egui::Key::PageUp, Key::PageUp), (egui::Key::Comma, Key::Comma), (egui::Key::CapsLock, Key::CapsLock), (egui::Key::ShiftLeft, Key::LShift)] {
            assert_eq!(key_from(e), Some(k));
        }
        assert_eq!(key_from(egui::Key::F30), None);
    }
    #[test]
    fn capture_calibrates_only_swept_axes() {
        let mut c = Capture::new();
        let mut raw = [0i32; 8];
        raw[Axis::AimX.index()] = 33000; raw[Axis::PedalLeft.index()] = 900;
        c.feed(&raw); c.set_center();
        for v in [2000, 63000] { raw[Axis::AimX.index()] = v; c.feed(&raw); }
        raw[Axis::PedalLeft.index()] = 60000; c.feed(&raw);
        let old = Calibration::default();
        let (cal, done) = c.finish(&old);
        assert_eq!(done, vec![Axis::AimX, Axis::PedalLeft]);
        assert_eq!(cal.axes[Axis::AimY.index()], old.axes[Axis::AimY.index()]);
        let aim = cal.axes[Axis::AimX.index()];
        assert_eq!((aim.normalize(33000), aim.normalize(63000), aim.normalize(2000)), (0.0, 1.0, -1.0));
        let ped = cal.axes[Axis::PedalLeft.index()];
        assert_eq!((ped.min, ped.normalize(900), ped.normalize(60000)), (900, 0.0, 1.0));
    }
}
