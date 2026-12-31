//! The I/O thread: controller -> engine -> virtual devices, and lamps back.
use std::{sync::{Arc, atomic::{AtomicBool, Ordering}}, thread::JoinHandle, time::{Duration, Instant}};
use vt_core::{engine::Engine, model::*, profile::{OutputFrame, Profile}, shared::*};

const TICK: Duration = Duration::from_millis(4);
const LAMP_TICK: Duration = Duration::from_millis(33);
const SINK_RETRY: Duration = Duration::from_secs(2);

pub struct Runtime { stop: Arc<AtomicBool>, done: Arc<AtomicBool>, thread: Option<JoinHandle<()>> }
impl Runtime {
    pub fn start(shared: SharedRef) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let done = Arc::new(AtomicBool::new(false));
        let (flag, finished) = (stop.clone(), done.clone());
        let thread = std::thread::Builder::new().name("vt-io".into()).spawn(move || {
            let s = shared.clone();
            if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(shared, flag))).is_err() {
                s.clear_poison();
                let mut s = s.lock().unwrap();
                s.armed = false;
                s.link = LinkStatus::Error("The controller link crashed. Restart VT-LINK.".into());
                s.frame = OutputFrame::default();
            }
            finished.store(true, Ordering::Release);
        }).expect("spawn I/O thread");
        Self { stop, done, thread: Some(thread) }
    }
    /// For signal handlers: asks the I/O thread to clean up and waits briefly for it.
    /// Without this a killed app leaves the kernel driver detached and keys held.
    pub fn quit_hook(&self) -> impl Fn() + Send + 'static {
        let (stop, done) = (self.stop.clone(), self.done.clone());
        move || {
            stop.store(true, Ordering::Relaxed);
            for _ in 0..100 { if done.load(Ordering::Acquire) { break; } std::thread::sleep(Duration::from_millis(10)); }
        }
    }
}
/// Releases every held output and turns the lamps off, also when the GUI panics.
impl Drop for Runtime {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() { let _ = t.join(); }
    }
}

fn run(shared: SharedRef, stop: Arc<AtomicBool>) {
    let mut dev = vt_io::open_device();
    let mut sink: Option<Box<dyn OutputSink>> = None;
    let mut next_sink = Instant::now();
    let mut engine = Engine::new();
    let mut active = Profile::default();
    let mut last_report: Option<[u8; INPUT_LEN]> = None;
    let mut was_armed = false;
    let mut origin = (false, false);
    let (mut last, mut last_lamps) = (Instant::now(), Instant::now());

    while !stop.load(Ordering::Relaxed) {
        if let Some(r) = dev.poll(TICK) { last_report = Some(r); }
        let link = dev.status();
        // A vanished controller must not leave its last inputs held.
        if link != LinkStatus::Online { last_report = None; }
        let now = Instant::now();
        let dt = (now - last).min(Duration::from_millis(50));
        last = now;

        let (input, armed, lamp_test) = {
            let mut s = shared.lock().unwrap();
            s.link = link;
            s.input = match (&s.sim, &last_report) {
                (Some(sim), _) => sim.clone(),
                (None, Some(r)) => InputState::parse(r, &s.calibration).unwrap_or_default(),
                (None, None) => InputState { gear: -1, ..Default::default() },
            };
            // Switching between hardware, simulator and nothing is not a pilot action:
            // flip switches and gears that jump must not fire taps.
            let now_origin = (s.sim.is_some(), last_report.is_some());
            if now_origin != origin { origin = now_origin; engine.reset(); }
            if s.profile != active { active = s.profile.clone(); engine.reset(); }
            (s.input.clone(), s.armed, s.lamp_test)
        };
        if armed != was_armed {
            engine.reset();
            was_armed = armed;
            if let (false, Some(s)) = (armed, &mut sink) { let _ = s.apply(&OutputFrame::default()); s.release_all(); }
        }
        // No controller, no output: a placeholder input would hold "neutral gear" or "tuner 0" bindings.
        let frame = if origin == (false, false) { OutputFrame::default() } else { engine.tick(&input, &active, dt) };

        if sink.is_none() && now >= next_sink {
            next_sink = now + SINK_RETRY;
            match vt_io::open_sink() {
                Ok(s) => { shared.lock().unwrap().sink_error = s.warning(); sink = Some(s); }
                Err(e) => shared.lock().unwrap().sink_error = Some(e),
            }
        }
        if let Some(s) = &mut sink {
            let res = if armed { s.apply(&frame) } else { s.apply(&OutputFrame::default()) };
            match res {
                Ok(()) => { let w = s.warning(); let mut sh = shared.lock().unwrap(); if sh.sink_error != w { sh.sink_error = w; } }
                Err(e) => { shared.lock().unwrap().sink_error = Some(e); sink = None; next_sink = now + SINK_RETRY; }
            }
        }
        if now - last_lamps >= LAMP_TICK {
            let lamps = engine.lamps(&input, &active, now - last_lamps);
            last_lamps = now;
            dev.send_lamps(if lamp_test { Lamps([15; 38]) } else { lamps }.encode());
        }
        shared.lock().unwrap().frame = frame;
    }
    if let Some(s) = &mut sink { let _ = s.apply(&OutputFrame::default()); }
    dev.send_lamps(Lamps::default().encode());
    std::thread::sleep(Duration::from_millis(30));
}
