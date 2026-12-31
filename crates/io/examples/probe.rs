//! Talks to the real controller: `cargo run -p vt-io --example probe -- [--lamps] [--watch]`.
//! --lamps lights each lamp in turn; --watch prints every changed control until Ctrl+C.
use std::time::{Duration, Instant};
use vt_core::{model::*, shared::*};

const TICK: Duration = Duration::from_millis(4);
fn parse(r: &[u8]) -> InputState { InputState::parse(r, &Calibration::default()).unwrap() }

fn main() {
    let flag = |name: &str| std::env::args().any(|a| a == name);
    let mut dev = vt_io::open_device();
    let start = Instant::now();
    while dev.status() != LinkStatus::Online {
        dev.poll(TICK);
        if start.elapsed() > Duration::from_secs(3) { return println!("Not online: {:?}", dev.status()); }
    }
    println!("online after {:?}", start.elapsed());

    let (start, mut first, mut last, mut polls, mut changed) = (Instant::now(), None, None, 0, 0);
    while start.elapsed() < Duration::from_secs(3) {
        let Some(r) = dev.poll(TICK) else { continue };
        if first.is_none() {
            println!("first report after {:?}: {r:02x?}\n{:#?}", start.elapsed(), parse(&r));
            first = Some(r);
        }
        polls += 1;
        if last.replace(r).is_some_and(|l| l != r) { changed += 1; }
    }
    println!("{polls} polls returned a report in 3 s ({:.0}/s), {changed} differed from the one before; status {:?}", polls as f32 / 3.0, dev.status());

    if flag("--lamps") {
        for i in 0..38 {
            let mut l = Lamps::default();
            l.0[i] = 8;
            dev.send_lamps(l.encode());
            let t = Instant::now();
            while t.elapsed() < Duration::from_millis(80) { dev.poll(TICK); }
        }
        dev.send_lamps(Lamps::default().encode());
        println!("lamp sweep sent, lamps off; status {:?}", dev.status());
    }
    if flag("--watch") {
        // Ctrl+C kills the process: the kernel releases the interface, but xpad stays off until the next clean run or a replug.
        let mut old = last.map(|r| parse(&r)).unwrap_or_default();
        loop {
            let Some(new) = dev.poll(TICK).map(|r| parse(&r)) else { continue };
            for &b in Button::ALL { if old.pressed(b) != new.pressed(b) { println!("{} {}", b.label(), if new.pressed(b) { "ON" } else { "off" }); } }
            for &a in Axis::ALL {
                // One 10-bit step is 64; the pots jitter by a step or two.
                if (old.raw[a.index()] - new.raw[a.index()]).abs() > 192 { println!("{} raw {} = {:+.3}", a.label(), new.raw[a.index()], new.axis(a)); }
                else { continue }
                old.raw[a.index()] = new.raw[a.index()];
            }
            if (old.tuner, old.gear) != (new.tuner, new.gear) { println!("tuner {} gear {}", new.tuner, new.gear); }
            old = InputState { raw: old.raw, ..new };
        }
    }
}
