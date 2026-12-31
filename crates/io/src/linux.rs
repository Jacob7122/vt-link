//! Virtual pad, keyboard and mouse through uinput.
use evdev::{AbsInfo, AbsoluteAxisCode as Abs, AttributeSet, BusType, EventType, InputEvent, InputId, KeyCode, RelativeAxisCode as Rel, UinputAbsSetup, uinput::VirtualDevice};
use std::{collections::BTreeSet, io};
use vt_core::{model::{PID, VID}, profile::*, shared::OutputSink};

fn pad_button(b: PadButton) -> Option<KeyCode> {
    Some(match b {
        PadButton::A => KeyCode::BTN_SOUTH, PadButton::B => KeyCode::BTN_EAST,
        // xpad's BTN_X and BTN_Y are aliases of NORTH and WEST, whatever their position on the pad.
        PadButton::X => KeyCode::BTN_NORTH, PadButton::Y => KeyCode::BTN_WEST,
        PadButton::LB => KeyCode::BTN_TL, PadButton::RB => KeyCode::BTN_TR,
        PadButton::Back => KeyCode::BTN_SELECT, PadButton::Start => KeyCode::BTN_START, PadButton::Guide => KeyCode::BTN_MODE,
        PadButton::LS => KeyCode::BTN_THUMBL, PadButton::RS => KeyCode::BTN_THUMBR,
        // On the hat axes.
        PadButton::DUp | PadButton::DDown | PadButton::DLeft | PadButton::DRight => return None,
    })
}
fn mouse_button(b: MouseButton) -> KeyCode {
    match b {
        MouseButton::Left => KeyCode::BTN_LEFT, MouseButton::Right => KeyCode::BTN_RIGHT, MouseButton::Middle => KeyCode::BTN_MIDDLE,
        MouseButton::Back => KeyCode::BTN_SIDE, MouseButton::Forward => KeyCode::BTN_EXTRA,
    }
}
fn key(k: Key) -> KeyCode {
    macro_rules! table { ($($k:ident $c:ident),* $(,)?) => { match k { $(Key::$k => KeyCode::$c),* } }; }
    table!(
        A KEY_A, B KEY_B, C KEY_C, D KEY_D, E KEY_E, F KEY_F, G KEY_G, H KEY_H, I KEY_I, J KEY_J, K KEY_K, L KEY_L, M KEY_M,
        N KEY_N, O KEY_O, P KEY_P, Q KEY_Q, R KEY_R, S KEY_S, T KEY_T, U KEY_U, V KEY_V, W KEY_W, X KEY_X, Y KEY_Y, Z KEY_Z,
        Num0 KEY_0, Num1 KEY_1, Num2 KEY_2, Num3 KEY_3, Num4 KEY_4, Num5 KEY_5, Num6 KEY_6, Num7 KEY_7, Num8 KEY_8, Num9 KEY_9,
        F1 KEY_F1, F2 KEY_F2, F3 KEY_F3, F4 KEY_F4, F5 KEY_F5, F6 KEY_F6, F7 KEY_F7, F8 KEY_F8, F9 KEY_F9, F10 KEY_F10, F11 KEY_F11, F12 KEY_F12,
        Space KEY_SPACE, Enter KEY_ENTER, Escape KEY_ESC, Tab KEY_TAB, Backspace KEY_BACKSPACE, CapsLock KEY_CAPSLOCK,
        LShift KEY_LEFTSHIFT, RShift KEY_RIGHTSHIFT, LCtrl KEY_LEFTCTRL, RCtrl KEY_RIGHTCTRL, LAlt KEY_LEFTALT, RAlt KEY_RIGHTALT,
        Up KEY_UP, Down KEY_DOWN, Left KEY_LEFT, Right KEY_RIGHT, Insert KEY_INSERT, Delete KEY_DELETE, Home KEY_HOME, End KEY_END,
        PageUp KEY_PAGEUP, PageDown KEY_PAGEDOWN, Minus KEY_MINUS, Equal KEY_EQUAL, LBracket KEY_LEFTBRACE, RBracket KEY_RIGHTBRACE,
        Backslash KEY_BACKSLASH, Semicolon KEY_SEMICOLON, Apostrophe KEY_APOSTROPHE, Grave KEY_GRAVE, Comma KEY_COMMA, Period KEY_DOT, Slash KEY_SLASH,
        Kp0 KEY_KP0, Kp1 KEY_KP1, Kp2 KEY_KP2, Kp3 KEY_KP3, Kp4 KEY_KP4, Kp5 KEY_KP5, Kp6 KEY_KP6, Kp7 KEY_KP7, Kp8 KEY_KP8, Kp9 KEY_KP9,
        KpPlus KEY_KPPLUS, KpMinus KEY_KPMINUS, KpMultiply KEY_KPASTERISK, KpDivide KEY_KPSLASH, KpPeriod KEY_KPDOT, KpEnter KEY_KPENTER,
    )
}
fn is_modifier(k: Key) -> bool { matches!(k, Key::LShift | Key::RShift | Key::LCtrl | Key::RCtrl | Key::LAlt | Key::RAlt) }

const PAD_AXES: [Abs; 8] = [Abs::ABS_X, Abs::ABS_Y, Abs::ABS_RX, Abs::ABS_RY, Abs::ABS_Z, Abs::ABS_RZ, Abs::ABS_HAT0X, Abs::ABS_HAT0Y];
/// Values in PAD_AXES order. +Y is down in evdev too.
fn pad_axes(p: &PadState) -> [i32; 8] {
    let a = |x: PadAxis| p.axes[x.index()];
    let stick = |x| { let v = a(x).clamp(-1.0, 1.0); (if v < 0.0 { v * 32768.0 } else { v * 32767.0 }).round() as i32 };
    let trigger = |x| (a(x).clamp(0.0, 1.0) * 255.0).round() as i32;
    let on = |b: PadButton| (p.buttons >> b.index() & 1) as i32;
    [stick(PadAxis::LX), stick(PadAxis::LY), stick(PadAxis::RX), stick(PadAxis::RY), trigger(PadAxis::LT), trigger(PadAxis::RT),
        on(PadButton::DRight) - on(PadButton::DLeft), on(PadButton::DDown) - on(PadButton::DUp)]
}

fn press(code: KeyCode, down: bool) -> InputEvent { InputEvent::new(EventType::KEY.0, code.0, down as i32) }
fn diff_pad(old: &PadState, new: &PadState) -> Vec<InputEvent> {
    let buttons = PadButton::ALL.iter().filter(|b| (old.buttons ^ new.buttons) >> b.index() & 1 == 1)
        .filter_map(|&b| Some(press(pad_button(b)?, new.buttons >> b.index() & 1 == 1)));
    let (from, to) = (pad_axes(old), pad_axes(new));
    let axes = (0..PAD_AXES.len()).filter(|&i| from[i] != to[i]).map(|i| InputEvent::new(EventType::ABSOLUTE.0, PAD_AXES[i].0, to[i]));
    buttons.chain(axes).collect()
}
/// Modifiers go down first and come up last, so Ctrl+C in a single frame is seen as Ctrl+C.
fn diff_keys(old: &BTreeSet<Key>, new: &BTreeSet<Key>) -> Vec<InputEvent> {
    let mut up: Vec<Key> = old.difference(new).copied().collect();
    let mut down: Vec<Key> = new.difference(old).copied().collect();
    up.sort_by_key(|&k| is_modifier(k));
    down.sort_by_key(|&k| !is_modifier(k));
    up.into_iter().map(|k| press(key(k), false)).chain(down.into_iter().map(|k| press(key(k), true))).collect()
}
fn diff_mouse(old: &BTreeSet<MouseButton>, new: &OutputFrame) -> Vec<InputEvent> {
    let rel = [(Rel::REL_X, new.mouse_dx), (Rel::REL_Y, new.mouse_dy), (Rel::REL_WHEEL, new.wheel), (Rel::REL_WHEEL_HI_RES, new.wheel.saturating_mul(120))];
    rel.into_iter().filter(|r| r.1 != 0).map(|(c, v)| InputEvent::new(EventType::RELATIVE.0, c.0, v))
        .chain(old.difference(&new.mouse_buttons).map(|&b| press(mouse_button(b), false)))
        .chain(new.mouse_buttons.difference(old).map(|&b| press(mouse_button(b), true))).collect()
}

fn create_error(e: io::Error) -> String {
    match e.kind() {
        io::ErrorKind::PermissionDenied => "Linux does not allow this user to create virtual controllers (/dev/uinput). Run packaging/linux/install-udev.sh once, then log out and back in if this message stays.".into(),
        io::ErrorKind::NotFound => "/dev/uinput is missing: the uinput kernel module is not loaded. Run packaging/linux/install-udev.sh once.".into(),
        _ => format!("Cannot create the virtual controllers: {e}"),
    }
}

pub struct Sink { pad: VirtualDevice, keyboard: VirtualDevice, mouse: VirtualDevice, last: OutputFrame }
impl Sink {
    pub fn new() -> Result<Self, String> { Self::create().map_err(create_error) }

    fn create() -> io::Result<Self> {
        let buttons: AttributeSet<KeyCode> = PadButton::ALL.iter().filter_map(|&b| pad_button(b)).collect();
        // Identity and ranges of the kernel's xpad driver: SDL, Steam and Proton pick the mapping by
        // them. No fuzz, though: it would swallow small stick movements, and our input is clean.
        let mut pad = VirtualDevice::builder()?.name("Microsoft X-Box 360 pad")
            .input_id(InputId::new(BusType::BUS_USB, 0x045e, 0x028e, 0x0110)).with_keys(&buttons)?;
        for axis in PAD_AXES {
            let (min, max, flat) = match axis {
                Abs::ABS_Z | Abs::ABS_RZ => (0, 255, 0),
                Abs::ABS_HAT0X | Abs::ABS_HAT0Y => (-1, 1, 0),
                _ => (-32768, 32767, 128),
            };
            pad = pad.with_absolute_axis(&UinputAbsSetup::new(axis, AbsInfo::new(0, min, max, 0, flat, 0)))?;
        }
        let keys: AttributeSet<KeyCode> = Key::ALL.iter().map(|&k| key(k)).collect();
        let keyboard = VirtualDevice::builder()?.name("VT-LINK Keyboard").input_id(InputId::new(BusType::BUS_VIRTUAL, VID, PID, 1)).with_keys(&keys)?;
        let clicks: AttributeSet<KeyCode> = MouseButton::ALL.iter().map(|&b| mouse_button(b)).collect();
        let motion: AttributeSet<Rel> = [Rel::REL_X, Rel::REL_Y, Rel::REL_WHEEL, Rel::REL_WHEEL_HI_RES].into_iter().collect();
        let mouse = VirtualDevice::builder()?.name("VT-LINK Mouse").input_id(InputId::new(BusType::BUS_VIRTUAL, VID, PID, 2)).with_keys(&clicks)?.with_relative_axes(&motion)?;
        Ok(Self { pad: pad.build()?, keyboard: keyboard.build()?, mouse: mouse.build()?, last: OutputFrame::default() })
    }
}
impl OutputSink for Sink {
    fn apply(&mut self, f: &OutputFrame) -> Result<(), String> {
        for (dev, events) in [
            (&mut self.pad, diff_pad(&self.last.pad, &f.pad)),
            (&mut self.keyboard, diff_keys(&self.last.keys, &f.keys)),
            (&mut self.mouse, diff_mouse(&self.last.mouse_buttons, f)),
        ] {
            if !events.is_empty() { dev.emit(&events).map_err(|e| format!("Virtual device failed: {e}"))?; }
        }
        self.last = f.clone();
        Ok(())
    }
}
impl Drop for Sink {
    fn drop(&mut self) { let _ = self.apply(&OutputFrame::default()); }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{path::{Path, PathBuf}, time::{Duration, Instant}};

    fn ev(events: &[InputEvent]) -> Vec<(u16, u16, i32)> { events.iter().map(|e| (e.event_type().0, e.code(), e.value())).collect() }
    fn pad(buttons: &[PadButton], axes: [f32; 6]) -> PadState { PadState { buttons: buttons.iter().fold(0, |m, b| m | 1 << b.index()), axes } }

    #[test]
    fn key_table() {
        let codes: BTreeSet<u16> = Key::ALL.iter().map(|&k| key(k).0).collect();
        assert_eq!(codes.len(), Key::ALL.len());
        // udev only tags a device as a keyboard if it has every code from 1 to 31.
        assert!((1..=31).all(|c| codes.contains(&c)));
        // Labels and kernel names agree wherever the two use the same spelling.
        for &k in Key::ALL.iter().filter(|k| k.label().len() == 1 && k.label().as_bytes()[0].is_ascii_alphanumeric()) {
            assert_eq!(format!("{:?}", key(k)), format!("KEY_{}", k.label()));
        }
        assert_eq!(MouseButton::ALL.iter().map(|&b| mouse_button(b).0).collect::<Vec<_>>(), [0x110, 0x111, 0x112, 0x113, 0x114]);
        assert_eq!(PadButton::ALL.iter().filter_map(|&b| pad_button(b)).map(|c| c.0).collect::<Vec<_>>(),
            [0x130, 0x131, 0x133, 0x134, 0x136, 0x137, 0x13a, 0x13b, 0x13c, 0x13d, 0x13e]);
    }
    #[test]
    fn pad_values() {
        assert_eq!(pad_axes(&pad(&[PadButton::DUp, PadButton::DRight], [1.0, -1.0, 0.0, 9.0, 1.0, 0.5])), [32767, -32768, 0, 32767, 255, 128, 1, -1]);
        assert_eq!(pad_axes(&pad(&[PadButton::DUp, PadButton::DDown], [f32::NAN, 0.0, 0.0, 0.0, -1.0, 2.0])), [0, 0, 0, 0, 0, 255, 0, 0]);
    }
    #[test]
    fn only_changes_are_sent() {
        let a = pad(&[PadButton::A], [0.0; 6]);
        assert_eq!(ev(&diff_pad(&PadState::default(), &a)), [(1, 0x130, 1)]);
        assert!(diff_pad(&a, &a).is_empty());
        assert_eq!(ev(&diff_pad(&a, &pad(&[PadButton::DLeft], [0.0; 6]))), [(1, 0x130, 0), (3, 0x10, -1)]);
        let (none, chord) = (BTreeSet::new(), BTreeSet::from([Key::C, Key::LCtrl]));
        assert_eq!(ev(&diff_keys(&none, &chord)), [(1, 29, 1), (1, 46, 1)]);
        assert_eq!(ev(&diff_keys(&chord, &none)), [(1, 46, 0), (1, 29, 0)]);
        let f = OutputFrame { mouse_dx: 3, wheel: -1, mouse_buttons: [MouseButton::Left].into(), ..Default::default() };
        assert_eq!(ev(&diff_mouse(&BTreeSet::new(), &f)), [(2, 0, 3), (2, 8, -1), (2, 11, -120), (1, 0x110, 1)]);
        // Movement repeats every tick, a held button does not.
        assert_eq!(ev(&diff_mouse(&f.mouse_buttons, &f)), [(2, 0, 3), (2, 8, -1), (2, 11, -120)]);
        assert_eq!(ev(&diff_mouse(&f.mouse_buttons, &OutputFrame::default())), [(1, 0x110, 0)]);
    }
    #[test]
    fn permission_error_names_the_fix() {
        assert!(create_error(io::ErrorKind::PermissionDenied.into()).contains("packaging/linux/install-udev.sh"));
    }

    fn node(d: &mut VirtualDevice) -> PathBuf {
        d.enumerate_dev_nodes_blocking().unwrap().flatten().find(|p| p.to_string_lossy().contains("event")).expect("event node")
    }
    /// A capability bitmap from sysfs as a set of codes (64-bit words, highest first).
    fn caps(d: &mut VirtualDevice, kind: &str) -> BTreeSet<u16> {
        let text = std::fs::read_to_string(d.get_syspath().unwrap().join("capabilities").join(kind)).unwrap();
        text.split_whitespace().rev().enumerate().flat_map(|(w, s)| {
            let bits = u64::from_str_radix(s, 16).unwrap();
            (0..64).filter(move |b| bits >> b & 1 == 1).map(move |b| (w * 64 + b) as u16)
        }).collect()
    }
    fn open_grabbed(path: &Path) -> io::Result<evdev::Device> {
        let end = Instant::now() + Duration::from_secs(3);
        loop {
            // udev needs a moment to set the permissions.
            match evdev::Device::open(path).and_then(|mut d| { d.grab()?; d.set_nonblocking(true)?; Ok(d) }) {
                Err(_) if Instant::now() < end => std::thread::sleep(Duration::from_millis(50)),
                r => return r,
            }
        }
    }
    fn read(d: &mut evdev::Device) -> Vec<(u16, u16, i32)> {
        std::thread::sleep(Duration::from_millis(20));
        let events: Vec<_> = d.fetch_events().map(|i| i.collect()).unwrap_or_default();
        ev(&events).into_iter().filter(|e| e.0 != 0).collect()
    }

    /// Only pad events are sent, and only once the pad is grabbed. The keyboard and mouse nodes are
    /// not readable by a normal user, so for those only what the kernel registered is checked.
    #[test]
    #[ignore = "creates real virtual devices"]
    fn live_uinput() {
        let mut s = Sink::new().unwrap();
        assert_eq!(caps(&mut s.keyboard, "key"), Key::ALL.iter().map(|&k| key(k).0).collect());
        assert_eq!(caps(&mut s.mouse, "key"), (0x110..=0x114).collect());
        assert_eq!(caps(&mut s.mouse, "rel"), [0, 1, 8, 11].into());
        assert_eq!(caps(&mut s.pad, "abs"), [0, 1, 2, 3, 4, 5, 16, 17].into());

        let path = node(&mut s.pad);
        let mut d = open_grabbed(&path).expect("open and grab the virtual pad");
        for (what, v) in [("keyboard", &mut s.keyboard), ("mouse", &mut s.mouse)] {
            let n = node(v);
            println!("{what} {n:?} readable: {}", evdev::Device::open(&n).is_ok());
        }
        let id = d.input_id();
        println!("pad {path:?} {:?} {:04x}:{:04x}", d.name(), id.vendor(), id.product());
        assert_eq!((d.name(), id.vendor(), id.product()), (Some("Microsoft X-Box 360 pad"), 0x045e, 0x028e));
        let info: Vec<_> = d.get_absinfo().unwrap().map(|(c, i)| (c.0, i.minimum(), i.maximum())).collect();
        assert_eq!(info, [(0, -32768, 32767), (1, -32768, 32767), (2, 0, 255), (3, -32768, 32767), (4, -32768, 32767), (5, 0, 255), (16, -1, 1), (17, -1, 1)]);

        for &b in PadButton::ALL {
            let f = OutputFrame { pad: pad(&[b], [0.0; 6]), ..Default::default() };
            s.apply(&f).unwrap();
            s.apply(&f).unwrap();
            let down = read(&mut d);
            assert_eq!(down.len(), 1, "{b:?}");
            s.apply(&OutputFrame::default()).unwrap();
            assert_eq!(read(&mut d), [(down[0].0, down[0].1, 0)], "{b:?}");
        }
        s.apply(&OutputFrame { pad: pad(&[PadButton::Y], [1.0, -1.0, 0.5, 0.001, 1.0, 0.5]), ..Default::default() }).unwrap();
        assert_eq!(read(&mut d), [(1, 0x134, 1), (3, 0, 32767), (3, 1, -32768), (3, 3, 16384), (3, 4, 33), (3, 2, 255), (3, 5, 128)]);
        s.apply(&OutputFrame::default()).unwrap();
        assert_eq!(read(&mut d).len(), 7);
        assert_eq!(d.get_key_state().unwrap().iter().count(), 0);
        assert!(d.get_abs_state().unwrap().iter().all(|a| a.value == 0));

        drop(s);
        std::thread::sleep(Duration::from_millis(100));
        assert!(!path.exists());
    }
}
