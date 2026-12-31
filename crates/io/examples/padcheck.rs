//! Plays a fixed script on the virtual pad, to check what games see. Never touches keyboard or mouse.
//! `cargo run -p vt-io --example padcheck -- [--wait MS] [--hold MS]`
//! Prints `STEP <n> <name> buttons=<hex, PadButton order> axes=<PadAxis order, +Y is down>` once each step is sent.
use std::{thread::sleep, time::Duration};
use vt_core::profile::*;

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().collect();
    let ms = |name: &str, default| Duration::from_millis(args.iter().position(|a| a == name)
        .and_then(|i| args.get(i + 1)?.parse().ok()).unwrap_or(default));
    let (wait, hold) = (ms("--wait", 3000), ms("--hold", 400));

    let bits = |b: &[PadButton]| b.iter().fold(0u16, |m, b| m | 1 << b.index());
    let neutral = || ("neutral".to_string(), PadState::default());
    let mut steps = vec![neutral()];
    for &b in PadButton::ALL {
        steps.push((format!("{b:?}"), PadState { buttons: bits(&[b]), ..Default::default() }));
        steps.push(neutral());
    }
    for &a in PadAxis::ALL {
        let values: &[f32] = if matches!(a, PadAxis::LT | PadAxis::RT) { &[0.1, 0.25, 0.5, 0.6, 0.75, 1.0, 0.5, 0.0] } else { &[-1.0, 0.0, 0.5, 1.0, 0.0] };
        for &v in values {
            let mut p = PadState::default();
            p.axes[a.index()] = v;
            steps.push((format!("{a:?}={v}"), p));
        }
    }
    use PadButton::*;
    for pair in [[DUp, DRight], [DDown, DRight], [DDown, DLeft], [DUp, DLeft]] {
        steps.push((format!("{:?}+{:?}", pair[0], pair[1]), PadState { buttons: bits(&pair), ..Default::default() }));
    }
    steps.push(neutral());

    let mut sink = vt_io::open_sink()?;
    if let Some(w) = sink.warning() { println!("WARNING {w}"); }
    println!("READY {} steps", steps.len());
    sleep(wait);
    for (n, (name, pad)) in steps.into_iter().enumerate() {
        let axes = pad.axes.map(|v| v.to_string()).join(",");
        let buttons = pad.buttons;
        sink.apply(&OutputFrame { pad, ..Default::default() })?;
        println!("STEP {n} {name} buttons={buttons:04x} axes={axes}");
        sleep(hold);
    }
    println!("DONE");
    Ok(())
}
