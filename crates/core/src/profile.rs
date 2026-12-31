//! Profile file format (JSON) and the output vocabulary.
use crate::model::{Axis, Button, controls};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

controls!(PadButton {
    A = "A", B = "B", X = "X", Y = "Y", LB = "LB", RB = "RB", Back = "Back", Start = "Start", Guide = "Guide",
    LS = "L3", RS = "R3", DUp = "D-Pad Up", DDown = "D-Pad Down", DLeft = "D-Pad Left", DRight = "D-Pad Right",
});
controls!(PadAxis { LX = "Left Stick X", LY = "Left Stick Y", RX = "Right Stick X", RY = "Right Stick Y", LT = "Left Trigger", RT = "Right Trigger" });
controls!(MouseButton { Left = "Mouse Left", Right = "Mouse Right", Middle = "Mouse Middle", Back = "Mouse 4", Forward = "Mouse 5" });
controls!(Key {
    A = "A", B = "B", C = "C", D = "D", E = "E", F = "F", G = "G", H = "H", I = "I", J = "J", K = "K", L = "L", M = "M",
    N = "N", O = "O", P = "P", Q = "Q", R = "R", S = "S", T = "T", U = "U", V = "V", W = "W", X = "X", Y = "Y", Z = "Z",
    Num0 = "0", Num1 = "1", Num2 = "2", Num3 = "3", Num4 = "4", Num5 = "5", Num6 = "6", Num7 = "7", Num8 = "8", Num9 = "9",
    F1 = "F1", F2 = "F2", F3 = "F3", F4 = "F4", F5 = "F5", F6 = "F6", F7 = "F7", F8 = "F8", F9 = "F9", F10 = "F10", F11 = "F11", F12 = "F12",
    Space = "Space", Enter = "Enter", Escape = "Esc", Tab = "Tab", Backspace = "Backspace", CapsLock = "Caps Lock",
    LShift = "L Shift", RShift = "R Shift", LCtrl = "L Ctrl", RCtrl = "R Ctrl", LAlt = "L Alt", RAlt = "R Alt",
    Up = "Up", Down = "Down", Left = "Left", Right = "Right", Insert = "Insert", Delete = "Delete", Home = "Home", End = "End",
    PageUp = "Page Up", PageDown = "Page Down", Minus = "-", Equal = "=", LBracket = "[", RBracket = "]", Backslash = "\\",
    Semicolon = ";", Apostrophe = "'", Grave = "`", Comma = ",", Period = ".", Slash = "/",
    Kp0 = "Num 0", Kp1 = "Num 1", Kp2 = "Num 2", Kp3 = "Num 3", Kp4 = "Num 4", Kp5 = "Num 5", Kp6 = "Num 6", Kp7 = "Num 7", Kp8 = "Num 8", Kp9 = "Num 9",
    KpPlus = "Num +", KpMinus = "Num -", KpMultiply = "Num *", KpDivide = "Num /", KpPeriod = "Num .", KpEnter = "Num Enter",
});

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Dir { Neg, Pos }

/// What the pilot does. Several bindings may share one source (chords, combos).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Source {
    Button(Button),
    /// Analog. Drives PadAxis / MouseX / MouseY proportionally.
    Axis(Axis),
    /// Digital: active while the axis passes `threshold` (0..1) in `dir`. Pedals only use Pos.
    AxisZone { axis: Axis, dir: Dir, threshold: f32 },
    /// Active while the shifter sits in this gear (-2 R, -1 N, 1..=5).
    Gear(i8),
    /// One pulse per shift up / down, passing between gears ignored.
    GearShift(Dir),
    /// Active while the tuner sits at this position (0..=15).
    Tuner(u8),
    /// One pulse per click (Pos = clockwise), wrapping 15 <-> 0.
    TunerStep(Dir),
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Target {
    PadButton(PadButton),
    /// Analog source: scale multiplies it (negative inverts). Digital source: deflects to `scale`.
    /// Bindings on the same axis are summed and clamped.
    PadAxis { axis: PadAxis, scale: f32 },
    Key(Key),
    MouseButton(MouseButton),
    /// Speed in pixels/second at full deflection; sign sets direction.
    MouseX(f32),
    MouseY(f32),
    /// Notches; repeats while held at `Turbo` rate, else one per press.
    Wheel(i32),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Mode {
    #[default] Hold,
    /// Press latches on, next press latches off.
    Latch,
    /// Repeats while active.
    Turbo { hz: f32 },
    /// One short tap when it becomes active.
    Tap,
    /// One short tap on BOTH edges: turns a flip switch into a press-to-toggle game key.
    TapOnChange,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Binding { pub source: Source, pub target: Target, #[serde(default)] pub mode: Mode }

/// How an analog axis drives PadAxis / MouseX / MouseY. Zones always read the position.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum AxisStyle {
    /// Output follows the position. For controls that spring back (left lever, thumb stick, pedals).
    #[default] Position,
    /// Output follows MOVEMENT, like a mouse, for the aiming stick, which stays where it is left.
    /// Mouse: the target's speed is pixels per centre-to-edge travel. Pad: deflection follows stick speed.
    /// Past `edge` (0..1; 1 = off) it also keeps turning, faster toward the end stop.
    /// Deadzone, saturation and curve do not apply; invert does.
    Track { edge: f32 },
}

/// Applied to the calibrated axis before bindings read it.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AxisTuning { pub deadzone: f32, pub saturation: f32, /** 1 = linear, >1 = finer near centre. */ pub curve: f32, pub invert: bool, pub style: AxisStyle }
impl Default for AxisTuning { fn default() -> Self { Self { deadzone: 0.08, saturation: 1.0, curve: 1.0, invert: false, style: AxisStyle::Position } } }

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum LampMode {
    Off,
    /// Bound buttons glow, pressed ones go full, current gear lit.
    #[default] Reactive,
    AllOn,
    /// Chasing sweep.
    Scan,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Profile {
    pub name: String,
    /// FLIGHT, FPS, MECH, RACING, SPACE or CUSTOM.
    pub category: String,
    pub description: String,
    pub bindings: Vec<Binding>,
    pub tuning: [AxisTuning; 8],
    pub lamp_mode: LampMode,
    /// 0-15
    pub lamp_brightness: u8,
    #[serde(skip)] pub builtin: bool,
}
impl Default for Profile {
    fn default() -> Self {
        Self { name: "New Profile".into(), category: "CUSTOM".into(), description: String::new(), bindings: vec![],
            tuning: [AxisTuning::default(); 8], lamp_mode: LampMode::default(), lamp_brightness: 6, builtin: false }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PadState {
    /// Bit n = PadButton::ALL[n].
    pub buttons: u16,
    /// Indexed by PadAxis. Sticks -1..=1 with +Y DOWN (sinks convert); triggers 0..=1.
    pub axes: [f32; 6],
}
/// Everything that should be held/moved right now. Mouse and wheel are deltas for this tick.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct OutputFrame {
    pub pad: PadState,
    pub keys: BTreeSet<Key>,
    pub mouse_buttons: BTreeSet<MouseButton>,
    pub mouse_dx: i32,
    pub mouse_dy: i32,
    pub wheel: i32,
}
