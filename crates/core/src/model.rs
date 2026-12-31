//! Steel Battalion controller (USB 0A7B:D000) reports.
//! Input: 26 bytes on EP 0x82: 2 header, 3 button words, 8 little-endian axis
//! words on EVEN offsets (10-bit, left justified), tuner, gear.
//! Output: 22 bytes on EP 0x01: 00 16, then one nibble (0-15) per lamp.
use serde::{Deserialize, Serialize};

pub const VID: u16 = 0x0A7B;
pub const PID: u16 = 0xD000;
pub const EP_IN: u8 = 0x82;
pub const EP_OUT: u8 = 0x01;
pub const INPUT_LEN: usize = 26;
pub const OUTPUT_LEN: usize = 22;

macro_rules! controls { ($name:ident { $($v:ident = $label:literal),* $(,)? }) => {
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
    #[repr(u8)]
    pub enum $name { $($v),* }
    impl $name {
        pub const ALL: &'static [$name] = &[$($name::$v),*];
        pub const fn label(self) -> &'static str { match self { $($name::$v => $label),* } }
        pub const fn index(self) -> usize { self as usize }
    }
}; }
pub(crate) use controls;

// Order IS the wire order: bit n of the button words is ALL[n].
controls!(Button {
    RightJoyMainWeapon = "Main Weapon", RightJoyFire = "Trigger", RightJoyLockOn = "Lock-On",
    Eject = "Eject", CockpitHatch = "Cockpit Hatch", Ignition = "Ignition", Start = "Start",
    MonitorOpenClose = "Monitor Open/Close", MonitorMapZoom = "Map Zoom",
    MonitorModeSelect = "Mode Select", MonitorSubMonitor = "Sub Monitor",
    ZoomIn = "Main Zoom In", ZoomOut = "Main Zoom Out", Fss = "F.S.S.", Manipulator = "Manipulator",
    LineColorChange = "Line Color", Washing = "Washing", Extinguisher = "Extinguisher", Chaff = "Chaff",
    TankDetach = "Tank Detach", Override = "Override", NightScope = "Night Scope",
    F1 = "F1", F2 = "F2", F3 = "F3", WeaponMain = "Main Weapon Control", WeaponSub = "Sub Weapon Control",
    MagazineChange = "Magazine Change", Comm1 = "Comm 1", Comm2 = "Comm 2", Comm3 = "Comm 3",
    Comm4 = "Comm 4", Comm5 = "Comm 5", LeftJoySightChange = "Sight Change",
    ToggleFilter = "Filter Control", ToggleOxygen = "Oxygen Supply", ToggleFuel = "Fuel Flow Rate",
    ToggleBuffer = "Buffer Material", ToggleVtLocation = "VT Location",
});
impl Button {
    /// The five physical flip switches: they stay on, unlike push buttons.
    pub fn is_toggle(self) -> bool { self >= Button::ToggleFilter }
    /// Lamp nibble behind this button, if it has one.
    pub fn lamp(self) -> Option<usize> { let i = self.index(); (3..=32).contains(&i).then(|| i - 3) }
}

controls!(Axis {
    AimX = "Aim X (right stick)", AimY = "Aim Y (right stick)", Rotation = "Rotation Lever (left stick)",
    SightX = "Sight X (left thumb)", SightY = "Sight Y (left thumb)",
    PedalLeft = "Left Pedal", PedalMiddle = "Middle Pedal", PedalRight = "Right Pedal",
});
impl Axis {
    pub fn is_pedal(self) -> bool { self >= Axis::PedalLeft }
    /// Aim and pedals are unsigned on the wire; the others are signed.
    pub fn is_signed(self) -> bool { matches!(self, Axis::Rotation | Axis::SightX | Axis::SightY) }
}

/// Raw values are widened to i32: 0..=65535 for unsigned axes, -32768..=32767 for signed.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct AxisCal { pub min: i32, pub center: i32, pub max: i32 }
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Calibration { pub axes: [AxisCal; 8] }
impl Default for Calibration {
    fn default() -> Self {
        Self { axes: std::array::from_fn(|i| {
            let a = Axis::ALL[i];
            if a.is_signed() { AxisCal { min: -32768, center: 0, max: 32704 } }
            else if a.is_pedal() { AxisCal { min: 0, center: 0, max: 65472 } }
            else { AxisCal { min: 0, center: 32768, max: 65472 } }
        }) }
    }
}
impl AxisCal {
    /// Sticks: -1..=1, +Y is DOWN. Pedals (`center == min`): 0..=1.
    pub fn normalize(&self, raw: i32) -> f32 {
        let d = raw - self.center;
        let span = if d >= 0 { self.max - self.center } else { self.center - self.min };
        if span <= 0 { 0.0 } else { (d as f32 / span as f32).clamp(-1.0, 1.0) }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct InputState {
    /// Bit n = Button::ALL[n].
    pub buttons: u64,
    pub raw: [i32; 8],
    /// Calibrated, before any profile curve. Indexed by Axis.
    pub axes: [f32; 8],
    /// 0-15; 0 is 9 o'clock, clockwise.
    pub tuner: u8,
    /// -2 R, -1 N, 1..=5; 0 while between gears.
    pub gear: i8,
}
impl InputState {
    pub fn parse(r: &[u8], cal: &Calibration) -> Option<Self> {
        if r.len() < INPUT_LEN { return None; }
        let mut buttons = 0u64;
        for i in 0..5 { buttons |= (r[2 + i] as u64) << (8 * i); }
        buttons &= (1 << Button::ALL.len()) - 1;
        let raw: [i32; 8] = std::array::from_fn(|i| {
            let w = u16::from_le_bytes([r[8 + 2 * i], r[9 + 2 * i]]);
            if Axis::ALL[i].is_signed() { w as i16 as i32 } else { w as i32 }
        });
        let axes = std::array::from_fn(|i| cal.axes[i].normalize(raw[i]));
        Some(Self { buttons, raw, axes, tuner: r[24] & 0x0F, gear: r[25] as i8 })
    }
    pub fn pressed(&self, b: Button) -> bool { self.buttons >> b.index() & 1 == 1 }
    pub fn set(&mut self, b: Button, on: bool) {
        if on { self.buttons |= 1 << b.index() } else { self.buttons &= !(1 << b.index()) }
    }
    pub fn axis(&self, a: Axis) -> f32 { self.axes[a.index()] }
}

/// Lamp brightness 0-15. Use Button::lamp() or Lamps::gear().
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lamps(pub [u8; 38]);
impl Default for Lamps { fn default() -> Self { Self([0; 38]) } }
impl Lamps {
    pub fn gear(gear: i8) -> Option<usize> { match gear { -2 => Some(31), -1 => Some(32), 1..=5 => Some(32 + gear as usize), _ => None } }
    pub fn encode(&self) -> [u8; OUTPUT_LEN] {
        let mut o = [0u8; OUTPUT_LEN];
        o[1] = OUTPUT_LEN as u8;
        for (i, v) in self.0.iter().enumerate() { o[2 + i / 2] |= (v & 0x0F) << (4 * (i % 2)); }
        o
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn wire_layout() {
        assert_eq!(Button::ALL.len(), 39);
        let mut r = [0u8; 26];
        r[2] = 0x08; r[6] = 0x44; r[9] = 0x80; r[23] = 0xFF; r[22] = 0xC0; r[24] = 0x0C; r[25] = 0xFE;
        let s = InputState::parse(&r, &Calibration::default()).unwrap();
        assert!(s.pressed(Button::Eject) && s.pressed(Button::ToggleFilter) && s.pressed(Button::ToggleVtLocation));
        assert_eq!((s.axis(Axis::AimX), s.axis(Axis::PedalRight), s.tuner, s.gear), (0.0, 1.0, 12, -2));
        let mut l = Lamps::default();
        l.0[Button::Comm5.lamp().unwrap()] = 15; l.0[Lamps::gear(5).unwrap()] = 7;
        let e = l.encode();
        assert_eq!((e[0], e[1], e[16], e[20]), (0, 0x16, 0xF0, 0x70));
    }
}
