//! USB link to the controller. Anything that can block (opening, clearing a stall,
//! closing) runs on a short-lived job thread, so the caller's loop never waits for it.
use nusb::{Endpoint, ErrorKind, MaybeFuture, transfer::{Buffer, In, Interrupt, Out, TransferError}};
use std::{sync::mpsc::{Receiver, RecvTimeoutError, channel}, thread, time::{Duration, Instant}};
use vt_core::{model::*, shared::*};

type Report = [u8; INPUT_LEN];
type LampReport = [u8; OUTPUT_LEN];

const RETRY: Duration = Duration::from_secs(1);
/// IN transfers kept queued, so no report is missed between two polls.
const IN_QUEUE: usize = 4;
/// Failed transfers in a row before the link is closed and reopened.
const MAX_FAULTS: u32 = 8;

#[cfg(not(windows))]
const NO_ACCESS: &str = "Controller found, but Linux does not allow this user to open it. Run packaging/linux/install-udev.sh once, then unplug the controller and plug it back in.";
#[cfg(windows)]
const NO_ACCESS: &str = "Controller found, but it has no WinUSB driver. Run Zadig, choose Options > List All Devices, select the device with USB ID 0A7B D000 and install the WinUSB driver.";

/// Why a connection stopped working.
#[derive(Debug, PartialEq)]
enum Fail { Gone, Stalled, Broken(String) }

fn status_for(kind: ErrorKind, os: Option<u32>, text: String) -> LinkStatus {
    match kind {
        ErrorKind::PermissionDenied => LinkStatus::NoAccess(NO_ACCESS.into()),
        ErrorKind::Unsupported if cfg!(windows) => LinkStatus::NoAccess(NO_ACCESS.into()),
        ErrorKind::Disconnected => LinkStatus::Searching,
        // Windows reports a device that is already open as ERROR_ACCESS_DENIED (5).
        _ if kind == ErrorKind::Busy || (cfg!(windows) && os == Some(5)) =>
            LinkStatus::Error("The controller is in use by another program. Close that program; VT-LINK reconnects by itself.".into()),
        _ => LinkStatus::Error(format!("Cannot open the controller: {text}")),
    }
}
fn usb_status(e: nusb::Error) -> LinkStatus { status_for(e.kind(), e.os_error(), e.to_string()) }

/// Short packets are dropped.
fn parse_report(packet: &[u8]) -> Option<Report> { packet.get(..INPUT_LEN)?.try_into().ok() }

/// Waits up to `timeout` for a first valid report, then empties the queue without waiting and
/// returns the last one. `next(wait)`: outer `None` = nothing within `wait`, inner `None` = unusable packet.
fn newest(timeout: Duration, mut next: impl FnMut(Duration) -> Result<Option<Option<Report>>, Fail>) -> Result<Option<Report>, Fail> {
    let end = Instant::now() + timeout;
    let mut best = None;
    // Bounded: transfers that fail at once must not keep us here.
    for _ in 0..2 * IN_QUEUE {
        let wait = if best.is_some() { Duration::ZERO } else { end.saturating_duration_since(Instant::now()) };
        match next(wait)? {
            Some(r) => best = r.or(best),
            None => return Ok(best),
        }
    }
    if best.is_none() { thread::sleep(end.saturating_duration_since(Instant::now())); }
    Ok(best)
}

/// At most one report in flight and one (the newest) waiting.
#[derive(Default)]
struct LampQueue { want: Option<LampReport>, sent: Option<LampReport> }
impl LampQueue {
    fn offer(&mut self, r: LampReport) { self.want = Some(r); }
    /// The report to transmit now, if it differs from the last one. Call only while nothing is in flight.
    fn next(&mut self) -> Option<LampReport> {
        if self.want.is_none() || self.want == self.sent { return None; }
        self.sent = self.want;
        self.want
    }
    /// The next offer of the same report goes out again; a newer waiting one is kept.
    fn failed(&mut self) {
        if self.want == self.sent { self.want = None; }
        self.sent = None;
    }
}

/// An open, claimed controller.
struct Conn {
    input: Endpoint<Interrupt, In>,
    output: Endpoint<Interrupt, Out>,
    lamps: LampQueue,
    lamp_stalls: u32,
    faults: u32,
    gone: bool,
}
impl Conn {
    fn open() -> Result<Self, LinkStatus> {
        let info = nusb::list_devices().wait().map_err(usb_status)?
            .find(|d| d.vendor_id() == VID && d.product_id() == PID).ok_or(LinkStatus::Searching)?;
        let dev = info.open().wait().map_err(usb_status)?;
        // On Linux this also gives the interface back to xpad once both endpoints are dropped.
        let iface = dev.detach_and_claim_interface(0).wait().map_err(usb_status)?;
        let mut c = Self {
            input: iface.endpoint(EP_IN).map_err(usb_status)?, output: iface.endpoint(EP_OUT).map_err(usb_status)?,
            lamps: LampQueue::default(), lamp_stalls: 0, faults: 0, gone: false,
        };
        c.fill();
        Ok(c)
    }
    fn fill(&mut self) {
        while self.input.pending() < IN_QUEUE { self.input.submit(Buffer::new(self.input.max_packet_size())); }
    }

    fn read(&mut self, timeout: Duration) -> Result<Option<Report>, Fail> {
        self.pump_lamps(Duration::ZERO)?;
        newest(timeout, |wait| {
            let Some(c) = self.input.wait_next_complete(wait) else { return Ok(None) };
            let report = match c.status {
                Ok(()) => { self.faults = 0; parse_report(&c.buffer[..c.actual_len]) }
                Err(TransferError::Disconnected) => return Err(Fail::Gone),
                Err(e) => {
                    self.faults += 1;
                    if self.faults > MAX_FAULTS { return Err(Fail::Broken(e.to_string())); }
                    if e == TransferError::Stall { return Err(Fail::Stalled); }
                    None
                }
            };
            self.fill();
            Ok(Some(report))
        })
    }

    /// Collects the finished lamp transfer (waiting up to `wait`) and starts the next one.
    fn pump_lamps(&mut self, wait: Duration) -> Result<(), Fail> {
        if self.output.pending() > 0 {
            match self.output.wait_next_complete(wait).map(|c| c.status) {
                None => return Ok(()),
                Some(Ok(())) => {}
                Some(Err(e)) => {
                    self.lamps.failed();
                    if e == TransferError::Stall {
                        self.lamp_stalls += 1;
                        // Recover once; after that go without lamps rather than keep interrupting the input.
                        if self.lamp_stalls == 1 { return Err(Fail::Stalled); }
                    }
                }
            }
        }
        if self.lamp_stalls < 2 && let Some(r) = self.lamps.next() { self.output.submit(r.into()); }
        Ok(())
    }

    /// Cancels everything in flight and waits for it to come back.
    fn quiesce(&mut self) -> bool {
        self.input.cancel_all();
        self.output.cancel_all();
        let end = Instant::now() + Duration::from_millis(200);
        let left = || end.saturating_duration_since(Instant::now());
        while self.input.pending() > 0 && self.input.wait_next_complete(left()).is_some() {}
        while self.output.pending() > 0 && self.output.wait_next_complete(left()).is_some() {}
        self.input.pending() + self.output.pending() == 0
    }

    fn recover(mut self) -> Result<Self, LinkStatus> {
        if !self.quiesce() { return Err(LinkStatus::Error("The controller stopped responding. Unplug it and plug it back in.".into())); }
        self.input.clear_halt().wait().map_err(usb_status)?;
        self.output.clear_halt().wait().map_err(usb_status)?;
        self.lamps.sent = None;
        self.fill();
        Ok(self)
    }
}
impl Drop for Conn {
    fn drop(&mut self) {
        // Lamps-off must get out before the endpoint closes.
        let end = Instant::now() + Duration::from_millis(100);
        while !self.gone && Instant::now() < end {
            if self.pump_lamps(Duration::from_millis(10)).is_err() || self.output.pending() == 0 { break; }
        }
        // A transfer still in flight would keep the interface claimed, and xpad detached, after we exit.
        self.quiesce();
    }
}

type JobResult = Result<Conn, LinkStatus>;

pub struct UsbLink {
    conn: Option<Conn>,
    job: Option<Receiver<JobResult>>,
    next_try: Instant,
    status: LinkStatus,
    /// Last lamp report asked for, sent as soon as the controller is back.
    lamps: Option<LampReport>,
}
impl UsbLink {
    pub fn new() -> Self {
        #[cfg(windows)]
        fine_timer();
        Self { conn: None, job: None, next_try: Instant::now(), status: LinkStatus::Searching, lamps: None }
    }
    fn start(&mut self, work: impl FnOnce() -> JobResult + Send + 'static) {
        let (tx, rx) = channel();
        self.next_try = Instant::now() + RETRY;
        if thread::Builder::new().name("vt-usb".into()).spawn(move || { let _ = tx.send(work()); }).is_ok() { self.job = Some(rx); }
    }
    fn failed(&mut self, why: Fail) {
        let Some(mut conn) = self.conn.take() else { return };
        if why == Fail::Stalled {
            self.status = LinkStatus::Error("Controller stalled, recovering.".into());
            return self.start(move || conn.recover());
        }
        self.status = match why {
            Fail::Broken(e) => LinkStatus::Error(format!("USB connection lost: {e}")),
            _ => { conn.gone = true; LinkStatus::Searching }
        };
        let status = self.status.clone();
        self.start(move || { drop(conn); Err(status) });
    }
    fn poll_offline(&mut self, timeout: Duration) {
        let end = Instant::now() + timeout;
        if self.job.is_none() && Instant::now() >= self.next_try { self.start(Conn::open); }
        if let Some(rx) = &self.job {
            let res = match rx.recv_timeout(timeout) {
                Ok(r) => r,
                Err(RecvTimeoutError::Timeout) => return,
                Err(RecvTimeoutError::Disconnected) => Err(LinkStatus::Error("Opening the controller failed unexpectedly.".into())),
            };
            self.job = None;
            match res {
                Ok(mut c) => {
                    if let Some(r) = self.lamps { c.lamps.offer(r); }
                    self.conn = Some(c);
                    self.status = LinkStatus::Online;
                    return;
                }
                Err(s) => { self.status = s; self.next_try = Instant::now() + RETRY; }
            }
        }
        thread::sleep(end.saturating_duration_since(Instant::now()));
    }
}
impl DeviceLink for UsbLink {
    fn poll(&mut self, timeout: Duration) -> Option<Report> {
        let Some(conn) = &mut self.conn else { self.poll_offline(timeout); return None };
        conn.read(timeout).unwrap_or_else(|why| { self.failed(why); None })
    }
    fn send_lamps(&mut self, report: LampReport) {
        self.lamps = Some(report);
        let Some(conn) = &mut self.conn else { return };
        conn.lamps.offer(report);
        if let Err(why) = conn.pump_lamps(Duration::ZERO) { self.failed(why); }
    }
    fn status(&self) -> LinkStatus { self.status.clone() }
}
impl Drop for UsbLink {
    fn drop(&mut self) {
        // Exiting halfway through an open or close would leave the kernel driver detached.
        if let Some(Ok(Ok(mut conn))) = self.job.take().map(|rx| rx.recv_timeout(Duration::from_secs(2)))
            && let Some(r) = self.lamps { conn.lamps.offer(r); }
    }
}

/// Windows timers default to 15.6 ms steps, which would turn a 4 ms poll into 16 ms.
#[cfg(windows)]
fn fine_timer() {
    #[link(name = "winmm")]
    unsafe extern "system" { fn timeBeginPeriod(ms: u32) -> u32; }
    unsafe { timeBeginPeriod(1); }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;

    const MS: Duration = Duration::from_millis(1);
    fn rep(n: u8) -> Report { [n; INPUT_LEN] }

    #[test]
    fn short_packets_are_dropped() {
        assert_eq!(parse_report(&[1; 25]), None);
        assert_eq!(parse_report(&[]), None);
        assert_eq!(parse_report(&[1; 26]), Some(rep(1)));
        assert_eq!(parse_report(&[1; 32]), Some(rep(1)));
    }
    #[test]
    fn newest_report_wins_and_only_the_first_wait_blocks() {
        let mut q = VecDeque::from([None, Some(rep(1)), Some(rep(2)), None]);
        let mut waits = vec![];
        let r = newest(50 * MS, |w| { waits.push(!w.is_zero()); Ok(q.pop_front()) });
        assert_eq!(r, Ok(Some(rep(2))));
        assert_eq!(waits, [true, true, false, false, false]);
    }
    #[test]
    fn poll_time_is_bounded() {
        let t = Instant::now();
        assert_eq!(newest(20 * MS, |_| Ok(Some(None))), Ok(None));
        assert!(t.elapsed() >= 20 * MS && t.elapsed() < 200 * MS);
        let mut n = 0;
        assert_eq!(newest(20 * MS, |_| { n += 1; Ok(Some(Some(rep(n)))) }), Ok(Some(rep(8))));
        assert_eq!(newest(20 * MS, |_| Err(Fail::Gone)), Err(Fail::Gone));
    }
    #[test]
    fn lamps_dedupe_and_keep_only_the_newest() {
        let (a, b, c) = ([1; OUTPUT_LEN], [2; OUTPUT_LEN], [3; OUTPUT_LEN]);
        let mut q = LampQueue::default();
        assert_eq!(q.next(), None);
        q.offer(a);
        assert_eq!(q.next(), Some(a));
        q.offer(a);
        assert_eq!(q.next(), None);
        q.offer(b); q.offer(c);
        assert_eq!((q.next(), q.next()), (Some(c), None));
        // A failed report is retried when offered again, not in a tight loop.
        q.failed();
        assert_eq!(q.next(), None);
        q.offer(c);
        assert_eq!(q.next(), Some(c));
        // A newer report that was waiting survives the failure of the older one.
        q.offer(a);
        q.failed();
        assert_eq!(q.next(), Some(a));
    }
    #[test]
    fn open_errors_map_to_status() {
        let s = |k| status_for(k, None, "x".into());
        let LinkStatus::NoAccess(help) = s(ErrorKind::PermissionDenied) else { panic!() };
        assert!(help.contains(if cfg!(windows) { "Zadig" } else { "packaging/linux/install-udev.sh" }));
        assert_eq!(s(ErrorKind::Disconnected), LinkStatus::Searching);
        assert!(matches!(s(ErrorKind::Busy), LinkStatus::Error(t) if t.contains("another program")));
        assert!(matches!(s(ErrorKind::Other), LinkStatus::Error(t) if t.ends_with(": x")));
    }

    /// Polls like runtime.rs does. Any link state is fine; what is checked is that poll keeps its time.
    #[test]
    #[ignore = "talks to the real controller"]
    fn live_poll_timing() {
        let mut link = UsbLink::new();
        let (start, mut slowest, mut early, mut polls) = (Instant::now(), Duration::ZERO, 0, 0);
        while start.elapsed() < 2500 * MS {
            let t = Instant::now();
            let r = link.poll(4 * MS);
            polls += 1;
            slowest = slowest.max(t.elapsed());
            if r.is_none() && t.elapsed() < 4 * MS { early += 1; }
        }
        println!("{:?}: polls {polls}, slowest {slowest:?}, early {early}", link.status());
        assert!(slowest < 30 * MS);
        assert!(early <= 4);
    }

    /// The lamps cannot be read back, so this checks that the controller took every report,
    /// including one still queued when the connection closes. Nothing else may hold it.
    #[test]
    #[ignore = "talks to the real controller"]
    fn live_lamps() {
        let mut c = Conn::open().map_err(|s| format!("{s:?}")).unwrap();
        let on = Lamps([2; 38]).encode();
        let off = Lamps::default().encode();
        c.lamps.offer(on);
        assert_eq!(c.pump_lamps(Duration::ZERO), Ok(()));
        c.lamps.offer(off);
        // Same steps as Drop, with the results checked.
        while c.output.pending() > 0 { assert_eq!(c.pump_lamps(100 * MS), Ok(())); }
        assert_eq!((c.lamps.sent, c.lamp_stalls, c.faults), (Some(off), 0, 0));
        assert!(c.quiesce());
    }
}
