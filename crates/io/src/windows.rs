//! Virtual output on Windows: ViGEmBus for the Xbox 360 pad, SendInput for keyboard and mouse.
use std::{collections::BTreeSet, sync::mpsc::{Receiver, TryRecvError, channel}, thread, time::{Duration, Instant}};
use vigem_client::{Client, Error, TargetId, XButtons, XGamepad, XTarget};
use vt_core::{profile::{Key, MouseButton, OutputFrame, PadAxis, PadButton, PadState}, shared::OutputSink};

const VIGEM_URL: &str = "https://github.com/nefarius/ViGEmBus/releases";

const PAD_RETRY: Duration = Duration::from_secs(3);

type Opened = Result<XTarget, String>;
enum Pad {
    Ready(XTarget),
    /// `warning()` shows `why` until a retry succeeds.
    Down { why: String, retry_at: Instant },
    /// Connecting can take a while, so retries run on their own thread.
    Opening { why: String, result: Receiver<Opened> },
}

/// Without ViGEmBus only the pad is missing: keyboard and mouse keep working.
pub struct Sink {
    pad: Pad,
    last_pad: XGamepad,
    keys: BTreeSet<Key>,
    buttons: BTreeSet<MouseButton>,
    /// Everything pressed since the last release_all().
    used_keys: BTreeSet<Key>,
    used_buttons: BTreeSet<MouseButton>,
    inject: fn(&[Input]) -> usize,
    open: fn() -> Opened,
}

impl Sink {
    pub fn new() -> Result<Self, String> { Ok(Self::with(send_input, open_pad)) }

    fn with(inject: fn(&[Input]) -> usize, open: fn() -> Opened) -> Self {
        let pad = match open() { Ok(t) => Pad::Ready(t), Err(why) => Pad::down(why) };
        Self { pad, last_pad: XGamepad::default(), keys: BTreeSet::new(), buttons: BTreeSet::new(), used_keys: BTreeSet::new(), used_buttons: BTreeSet::new(), inject, open }
    }

    fn update_pad(&mut self, state: XGamepad) {
        self.pad.reconnect(self.open);
        let Pad::Ready(target) = &mut self.pad else {
            // A new pad starts out neutral.
            self.last_pad = XGamepad::default();
            return;
        };
        if state == self.last_pad { return; }
        match target.update(&state) {
            Ok(()) => self.last_pad = state,
            Err(e) => self.pad = Pad::down(pad_error(e)),
        }
    }

    /// Windows can refuse input (UAC prompt, lock screen). Only what went through counts as held,
    /// so the rest is retried on the next frame. Windows does not report input blocked by a window
    /// that runs as administrator; release_all() covers that.
    fn emit(&mut self, events: &[Event]) {
        if events.is_empty() { return; }
        let inputs: Vec<Input> = events.iter().map(|e| e.input()).collect();
        let sent = (self.inject)(&inputs).min(events.len());
        for e in &events[..sent] {
            match *e {
                Event::Key(k, true) => { self.keys.insert(k); self.used_keys.insert(k); }
                Event::Key(k, false) => { self.keys.remove(&k); }
                Event::Button(b, true) => { self.buttons.insert(b); self.used_buttons.insert(b); }
                Event::Button(b, false) => { self.buttons.remove(&b); }
                Event::Move(..) | Event::Wheel(_) => {}
            }
        }
    }
}

impl OutputSink for Sink {
    fn apply(&mut self, frame: &OutputFrame) -> Result<(), String> {
        self.emit(&diff(&self.keys, &self.buttons, frame));
        self.update_pad(gamepad(&frame.pad));
        Ok(())
    }
    fn release_all(&mut self) {
        let mut keys = std::mem::take(&mut self.used_keys);
        let mut buttons = std::mem::take(&mut self.used_buttons);
        keys.extend(&self.keys);
        buttons.extend(&self.buttons);
        let ups: Vec<Event> = keys.into_iter().map(|k| Event::Key(k, false)).chain(buttons.into_iter().map(|b| Event::Button(b, false))).collect();
        self.emit(&ups);
    }
    fn warning(&self) -> Option<String> {
        match &self.pad { Pad::Ready(_) => None, Pad::Down { why, .. } | Pad::Opening { why, .. } => Some(why.clone()) }
    }
}

impl Drop for Sink {
    /// Dropping `pad` afterwards unplugs the virtual controller.
    fn drop(&mut self) { self.release_all(); }
}

// ---- pad ----

impl Pad {
    fn down(why: String) -> Self { Pad::Down { why, retry_at: Instant::now() + PAD_RETRY } }

    /// Never blocks: starts a retry when one is due, or picks up its result.
    fn reconnect(&mut self, open: fn() -> Opened) {
        *self = match self {
            Pad::Down { why, retry_at } if Instant::now() >= *retry_at => {
                let (tx, result) = channel();
                // If the thread cannot start, `tx` is dropped and the next call schedules another try.
                let _ = thread::Builder::new().name("vt-pad".into()).spawn(move || tx.send(open()));
                Pad::Opening { why: std::mem::take(why), result }
            }
            Pad::Opening { why, result } => match result.try_recv() {
                Ok(Ok(target)) => Pad::Ready(target),
                Ok(Err(why)) => Pad::down(why),
                Err(TryRecvError::Disconnected) => Pad::down(std::mem::take(why)),
                Err(TryRecvError::Empty) => return,
            },
            _ => return,
        }
    }
}

fn open_pad() -> Opened {
    let open = || {
        let mut target = XTarget::new(Client::connect()?, TargetId::XBOX360_WIRED);
        target.plugin()?;
        target.wait_ready()?;
        Ok(target)
    };
    open().map_err(pad_error)
}

fn pad_error(e: Error) -> String {
    match e {
        Error::BusNotFound => format!("The virtual Xbox pad needs the ViGEmBus driver, which is not installed. Get it from {VIGEM_URL} and run the installer; the pad then connects by itself. Keyboard and mouse bindings work without it."),
        Error::BusVersionMismatch => format!("The installed ViGEmBus driver is not compatible. Install the latest release from {VIGEM_URL}."),
        Error::BusAccessFailed(code) => format!("ViGEmBus is installed but refused access (Windows error {code}). Restart the PC, or reinstall it from {VIGEM_URL}."),
        e => format!("The virtual Xbox pad failed ({e}). If this keeps happening, restart the PC or reinstall ViGEmBus from {VIGEM_URL}."),
    }
}

fn gamepad(pad: &PadState) -> XGamepad {
    let raw = PadButton::ALL.iter().filter(|b| pad.buttons >> b.index() & 1 == 1).fold(0, |raw, &b| raw | pad_button(b));
    let axis = |a: PadAxis| pad.axes[a.index()];
    XGamepad {
        buttons: XButtons { raw },
        left_trigger: trigger(axis(PadAxis::LT)),
        right_trigger: trigger(axis(PadAxis::RT)),
        thumb_lx: stick(axis(PadAxis::LX)),
        // Frames are +Y down, XInput is +Y up.
        thumb_ly: stick(-axis(PadAxis::LY)),
        thumb_rx: stick(axis(PadAxis::RX)),
        thumb_ry: stick(-axis(PadAxis::RY)),
    }
}

// Float to integer casts saturate, so out-of-range values cannot wrap.
fn stick(v: f32) -> i16 { (v * if v < 0.0 { 32768.0 } else { 32767.0 }).round() as i16 }
fn trigger(v: f32) -> u8 { (v * 255.0).round() as u8 }

fn pad_button(b: PadButton) -> u16 {
    use PadButton::*;
    match b {
        A => XButtons::A, B => XButtons::B, X => XButtons::X, Y => XButtons::Y,
        LB => XButtons::LB, RB => XButtons::RB, LS => XButtons::LTHUMB, RS => XButtons::RTHUMB,
        Back => XButtons::BACK, Start => XButtons::START, Guide => XButtons::GUIDE,
        DUp => XButtons::UP, DDown => XButtons::DOWN, DLeft => XButtons::LEFT, DRight => XButtons::RIGHT,
    }
}

// ---- keyboard and mouse ----

#[derive(Clone, Copy, Debug, PartialEq)]
enum Event { Key(Key, bool), Button(MouseButton, bool), Move(i32, i32), Wheel(i32) }

/// Releases come before presses, and modifiers wrap the keys they modify.
fn diff(keys: &BTreeSet<Key>, buttons: &BTreeSet<MouseButton>, f: &OutputFrame) -> Vec<Event> {
    let mut out: Vec<Event> = keys.difference(&f.keys).map(|&k| Event::Key(k, false))
        .chain(f.keys.difference(keys).map(|&k| Event::Key(k, true))).collect();
    out.sort_by_key(|e| match *e {
        Event::Key(k, down) => (down, is_modifier(k) != down),
        _ => unreachable!("only keys so far"),
    });
    out.extend(buttons.difference(&f.mouse_buttons).map(|&b| Event::Button(b, false)));
    out.extend(f.mouse_buttons.difference(buttons).map(|&b| Event::Button(b, true)));
    if (f.mouse_dx, f.mouse_dy) != (0, 0) { out.push(Event::Move(f.mouse_dx, f.mouse_dy)); }
    if f.wheel != 0 { out.push(Event::Wheel(f.wheel)); }
    out
}

fn is_modifier(k: Key) -> bool { matches!(k, Key::LShift | Key::RShift | Key::LCtrl | Key::RCtrl | Key::LAlt | Key::RAlt) }

impl Event {
    fn input(self) -> Input {
        match self {
            Event::Key(k, down) => {
                let (scan, extended) = scan_code(k);
                let flags = KEYEVENTF_SCANCODE | if extended { KEYEVENTF_EXTENDEDKEY } else { 0 } | if down { 0 } else { KEYEVENTF_KEYUP };
                Input { kind: INPUT_KEYBOARD, data: InputData { key: KeybdInput { vk: 0, scan, flags, time: 0, extra: 0 } } }
            }
            Event::Button(b, down) => {
                let (press, release, data) = match b {
                    MouseButton::Left => (0x0002, 0x0004, 0),
                    MouseButton::Right => (0x0008, 0x0010, 0),
                    MouseButton::Middle => (0x0020, 0x0040, 0),
                    MouseButton::Back => (0x0080, 0x0100, 1), // XBUTTON1
                    MouseButton::Forward => (0x0080, 0x0100, 2), // XBUTTON2
                };
                Input::mouse(0, 0, data, if down { press } else { release })
            }
            Event::Move(dx, dy) => Input::mouse(dx, dy, 0, MOUSEEVENTF_MOVE),
            Event::Wheel(notches) => Input::mouse(0, 0, notches.saturating_mul(WHEEL_DELTA), MOUSEEVENTF_WHEEL),
        }
    }
}

/// Set 1 scan code, and whether it carries the E0 prefix.
fn scan_code(k: Key) -> (u16, bool) {
    use Key::*;
    let extended = matches!(k, RCtrl | RAlt | Up | Down | Left | Right | Insert | Delete | Home | End | PageUp | PageDown | KpDivide | KpEnter);
    let code = match k {
        Escape => 0x01, Num1 => 0x02, Num2 => 0x03, Num3 => 0x04, Num4 => 0x05, Num5 => 0x06, Num6 => 0x07,
        Num7 => 0x08, Num8 => 0x09, Num9 => 0x0A, Num0 => 0x0B, Minus => 0x0C, Equal => 0x0D, Backspace => 0x0E,
        Tab => 0x0F, Q => 0x10, W => 0x11, E => 0x12, R => 0x13, T => 0x14, Y => 0x15, U => 0x16, I => 0x17,
        O => 0x18, P => 0x19, LBracket => 0x1A, RBracket => 0x1B, Enter | KpEnter => 0x1C, LCtrl | RCtrl => 0x1D,
        A => 0x1E, S => 0x1F, D => 0x20, F => 0x21, G => 0x22, H => 0x23, J => 0x24, K => 0x25, L => 0x26,
        Semicolon => 0x27, Apostrophe => 0x28, Grave => 0x29, LShift => 0x2A, Backslash => 0x2B,
        Z => 0x2C, X => 0x2D, C => 0x2E, V => 0x2F, B => 0x30, N => 0x31, M => 0x32,
        Comma => 0x33, Period => 0x34, Slash | KpDivide => 0x35, RShift => 0x36, KpMultiply => 0x37,
        LAlt | RAlt => 0x38, Space => 0x39, CapsLock => 0x3A,
        F1 => 0x3B, F2 => 0x3C, F3 => 0x3D, F4 => 0x3E, F5 => 0x3F, F6 => 0x40, F7 => 0x41, F8 => 0x42, F9 => 0x43, F10 => 0x44,
        Kp7 | Home => 0x47, Kp8 | Up => 0x48, Kp9 | PageUp => 0x49, KpMinus => 0x4A,
        Kp4 | Left => 0x4B, Kp5 => 0x4C, Kp6 | Right => 0x4D, KpPlus => 0x4E,
        Kp1 | End => 0x4F, Kp2 | Down => 0x50, Kp3 | PageDown => 0x51, Kp0 | Insert => 0x52, KpPeriod | Delete => 0x53,
        F11 => 0x57, F12 => 0x58,
    };
    (code, extended)
}

// ---- user32 ----

const INPUT_MOUSE: u32 = 0;
const INPUT_KEYBOARD: u32 = 1;
const KEYEVENTF_EXTENDEDKEY: u32 = 0x0001;
const KEYEVENTF_KEYUP: u32 = 0x0002;
const KEYEVENTF_SCANCODE: u32 = 0x0008;
const MOUSEEVENTF_MOVE: u32 = 0x0001;
const MOUSEEVENTF_WHEEL: u32 = 0x0800;
const WHEEL_DELTA: i32 = 120;

/// Win32 `INPUT`. `HARDWAREINPUT` is left out: it is smaller than the other two.
#[repr(C)]
#[derive(Clone, Copy)]
struct Input { kind: u32, data: InputData }
#[repr(C)]
#[derive(Clone, Copy)]
union InputData { mouse: MouseInput, key: KeybdInput }
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
struct MouseInput { dx: i32, dy: i32, data: i32, flags: u32, time: u32, extra: usize }
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
struct KeybdInput { vk: u16, scan: u16, flags: u32, time: u32, extra: usize }

impl Input {
    fn mouse(dx: i32, dy: i32, data: i32, flags: u32) -> Self {
        Self { kind: INPUT_MOUSE, data: InputData { mouse: MouseInput { dx, dy, data, flags, time: 0, extra: 0 } } }
    }
}

#[link(name = "user32")]
unsafe extern "system" {
    fn SendInput(count: u32, inputs: *const Input, size: i32) -> u32;
}

/// Returns how many events Windows accepted.
fn send_input(inputs: &[Input]) -> usize {
    // SAFETY: pointer and count describe a live slice of correctly laid out INPUT structs.
    unsafe { SendInput(inputs.len() as u32, inputs.as_ptr(), size_of::<Input>() as i32) as usize }
}

/// Nothing here injects real input: sinks under test use a fake `inject`.
#[cfg(test)]
mod tests {
    use super::*;
    use std::{mem::offset_of, os::windows::io::FromRawHandle};

    fn accept(i: &[Input]) -> usize { i.len() }
    fn sink(inject: fn(&[Input]) -> usize) -> Sink { Sink::with(inject, || Err(pad_error(Error::BusNotFound))) }
    /// Not plugged in, so every update fails, like a pad whose bus was removed.
    fn dead_pad() -> Opened { Ok(unsafe { XTarget::new(Client::from_raw_handle(std::ptr::null_mut()), TargetId::XBOX360_WIRED) }) }
    fn pressed() -> OutputFrame { OutputFrame { pad: PadState { buttons: 1, ..Default::default() }, ..Default::default() } }
    fn frame(keys: &[Key], buttons: &[MouseButton]) -> OutputFrame {
        OutputFrame { keys: keys.iter().copied().collect(), mouse_buttons: buttons.iter().copied().collect(), ..Default::default() }
    }
    fn key(e: Event) -> (u32, KeybdInput) { let i = e.input(); (i.kind, unsafe { i.data.key }) }
    fn mouse(e: Event) -> (u32, MouseInput) { let i = e.input(); (i.kind, unsafe { i.data.mouse }) }

    #[test]
    #[cfg(target_pointer_width = "64")]
    fn input_layout_matches_win32() {
        assert_eq!((size_of::<Input>(), align_of::<Input>(), offset_of!(Input, data)), (40, 8, 8));
        assert_eq!((size_of::<MouseInput>(), size_of::<KeybdInput>()), (32, 24));
        assert_eq!((offset_of!(MouseInput, data), offset_of!(MouseInput, flags), offset_of!(MouseInput, time), offset_of!(MouseInput, extra)), (8, 12, 16, 24));
        assert_eq!((offset_of!(KeybdInput, scan), offset_of!(KeybdInput, flags), offset_of!(KeybdInput, time), offset_of!(KeybdInput, extra)), (2, 4, 8, 16));
    }

    #[test]
    fn send_input_links() { assert_eq!(send_input(&[]), 0); }

    #[test]
    fn keys_are_unique_scan_codes() {
        let codes: BTreeSet<_> = Key::ALL.iter().map(|&k| scan_code(k)).collect();
        assert_eq!(codes.len(), Key::ALL.len());
        let expect = |scan, flags| (INPUT_KEYBOARD, KeybdInput { vk: 0, scan, flags, time: 0, extra: 0 });
        assert_eq!(key(Event::Key(Key::W, true)), expect(0x11, 0x8));
        assert_eq!(key(Event::Key(Key::W, false)), expect(0x11, 0xA));
        assert_eq!(key(Event::Key(Key::Up, true)), expect(0x48, 0x9));
        assert_eq!(key(Event::Key(Key::Kp8, true)), expect(0x48, 0x8));
        assert_eq!(key(Event::Key(Key::KpEnter, false)), expect(0x1C, 0xB));
    }

    #[test]
    fn mouse_events() {
        let expect = |dx, dy, data, flags| (INPUT_MOUSE, MouseInput { dx, dy, data, flags, time: 0, extra: 0 });
        assert_eq!(mouse(Event::Move(-3, 7)), expect(-3, 7, 0, 0x1));
        assert_eq!(mouse(Event::Wheel(-2)), expect(0, 0, -240, 0x800));
        assert_eq!(mouse(Event::Button(MouseButton::Left, true)), expect(0, 0, 0, 0x2));
        assert_eq!(mouse(Event::Button(MouseButton::Right, false)), expect(0, 0, 0, 0x10));
        assert_eq!(mouse(Event::Button(MouseButton::Middle, true)), expect(0, 0, 0, 0x20));
        assert_eq!(mouse(Event::Button(MouseButton::Back, true)), expect(0, 0, 1, 0x80));
        assert_eq!(mouse(Event::Button(MouseButton::Forward, false)), expect(0, 0, 2, 0x100));
    }

    #[test]
    fn diff_orders_and_skips_held() {
        use Event::Key as K;
        let none = BTreeSet::new();
        let held: BTreeSet<_> = [Key::X, Key::LShift, Key::Z].into();
        assert_eq!(diff(&BTreeSet::new(), &none, &frame(&[Key::X, Key::LShift], &[])), [K(Key::LShift, true), K(Key::X, true)]);
        assert_eq!(diff(&held, &none, &frame(&[Key::Z, Key::A], &[])), [K(Key::X, false), K(Key::LShift, false), K(Key::A, true)]);
        let mut f = frame(&[Key::X, Key::LShift, Key::Z], &[MouseButton::Left]);
        assert_eq!(diff(&held, &[MouseButton::Left].into(), &f), []);
        (f.mouse_dy, f.wheel) = (4, 1);
        assert_eq!(diff(&held, &[MouseButton::Left].into(), &f), [Event::Move(0, 4), Event::Wheel(1)]);
    }

    #[test]
    fn pad_conversion() {
        let mut p = PadState { buttons: 0, axes: [-1.0, -1.0, 1.0, 1.0, 1.0, 0.5] };
        for b in [PadButton::A, PadButton::DUp, PadButton::RS] { p.buttons |= 1 << b.index(); }
        let g = gamepad(&p);
        assert_eq!((g.thumb_lx, g.thumb_ly, g.thumb_rx, g.thumb_ry), (-32768, 32767, 32767, -32768));
        assert_eq!((g.left_trigger, g.right_trigger, g.buttons.raw), (255, 128, 0x1081));
        assert_eq!((stick(9.0), stick(-9.0), stick(f32::NAN), trigger(-1.0), trigger(9.0)), (32767, -32768, 0, 0, 255));
        assert_eq!(gamepad(&PadState::default()), XGamepad::default());
        let all = PadButton::ALL.iter().fold(0u16, |raw, &b| raw + pad_button(b));
        assert_eq!(all, 0xF7FF);
    }

    #[test]
    fn missing_driver_keeps_keyboard_and_mouse() {
        let mut s = sink(accept);
        let f = OutputFrame { pad: pressed().pad, ..frame(&[Key::W], &[MouseButton::Left]) };
        assert_eq!(s.apply(&f), Ok(()));
        assert_eq!((s.keys.len(), s.buttons.len()), (1, 1));
        let w = s.warning().unwrap();
        assert!(w.contains("not installed") && w.contains(VIGEM_URL), "{w}");
    }

    #[test]
    fn pad_reconnects_in_the_background() {
        let mut s = sink(accept);
        s.open = || { thread::sleep(Duration::from_millis(300)); dead_pad() };
        s.apply(&OutputFrame::default()).unwrap();
        assert!(matches!(s.pad, Pad::Down { .. }), "retried too early");
        let Pad::Down { retry_at, .. } = &mut s.pad else { unreachable!() };
        *retry_at = Instant::now();
        let start = Instant::now();
        s.apply(&OutputFrame::default()).unwrap();
        s.apply(&OutputFrame::default()).unwrap();
        assert!(start.elapsed() < Duration::from_millis(200), "apply waited for the driver");
        assert!(matches!(s.pad, Pad::Opening { .. }) && s.warning().is_some());
        while s.warning().is_some() {
            assert!(start.elapsed() < Duration::from_secs(5), "never reconnected");
            thread::sleep(Duration::from_millis(5));
            s.apply(&OutputFrame::default()).unwrap();
        }
        assert!(matches!(s.pad, Pad::Ready(_)));
    }

    #[test]
    fn pad_failing_later_only_warns() {
        let mut s = Sink::with(accept, dead_pad);
        assert_eq!(s.warning(), None);
        s.apply(&frame(&[Key::W], &[])).unwrap();
        s.apply(&OutputFrame { pad: pressed().pad, ..frame(&[Key::W], &[]) }).unwrap();
        assert!(s.warning().unwrap().contains(VIGEM_URL));
        assert_eq!((s.keys.len(), s.last_pad), (1, XGamepad::default()));
    }

    #[test]
    fn refused_input_is_retried() {
        let mut s = sink(|i| i.len().min(1));
        let f = frame(&[Key::A, Key::B], &[]);
        s.apply(&f).unwrap();
        assert_eq!(s.keys, [Key::A].into());
        s.apply(&f).unwrap();
        assert_eq!(s.keys, f.keys);
        s.inject = |_| 0;
        s.apply(&OutputFrame::default()).unwrap();
        assert_eq!(s.keys, f.keys);
    }

    #[test]
    fn drop_releases_everything() {
        use std::sync::Mutex;
        static SEEN: Mutex<Vec<(u32, u32)>> = Mutex::new(vec![]);
        let mut s = sink(|i| {
            SEEN.lock().unwrap().extend(i.iter().map(|i| (i.kind, unsafe { if i.kind == INPUT_KEYBOARD { i.data.key.flags } else { i.data.mouse.flags } })));
            i.len()
        });
        s.apply(&frame(&[Key::W], &[MouseButton::Forward])).unwrap();
        SEEN.lock().unwrap().clear();
        drop(s);
        assert_eq!(*SEEN.lock().unwrap(), [(INPUT_KEYBOARD, 0xA), (INPUT_MOUSE, 0x100)]);
    }

    /// Asks the real SetupAPI for the driver. Passes on machines that have it, too.
    #[test]
    fn real_driver_lookup() {
        match Client::connect() {
            Err(Error::BusNotFound) => {
                let mut s = Sink::with(accept, open_pad);
                assert_eq!(s.apply(&pressed()), Ok(()));
                let w = s.warning().unwrap();
                println!("driver missing: {w}");
                assert!(w.contains(VIGEM_URL));
            }
            other => println!("driver lookup: {other:?}"),
        }
    }
}
