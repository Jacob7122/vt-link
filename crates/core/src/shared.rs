//! State shared between the I/O thread and the GUI, and the traits that join the crates.
use crate::{model::*, profile::*};
use std::{sync::{Arc, Mutex}, time::Duration};

#[derive(Clone, Debug, Default, PartialEq)]
pub enum LinkStatus {
    /// Not plugged in.
    #[default] Searching,
    /// Found, but the OS refuses access; the text says how to fix it.
    NoAccess(String),
    Online,
    Error(String),
}

/// The physical controller. Must reconnect by itself.
pub trait DeviceLink: Send {
    /// Waits up to `timeout` for a raw report. `None` = nothing new (or offline).
    fn poll(&mut self, timeout: Duration) -> Option<[u8; INPUT_LEN]>;
    fn send_lamps(&mut self, report: [u8; OUTPUT_LEN]);
    fn status(&self) -> LinkStatus;
}

/// Virtual pad + keyboard + mouse. Diffs against the previous frame itself.
pub trait OutputSink: Send {
    fn apply(&mut self, frame: &OutputFrame) -> Result<(), String>;
    /// Called on disarm: release again anything the OS may have silently refused to release.
    fn release_all(&mut self) {}
    /// A lasting partial failure (such as no virtual pad) while the rest keeps working.
    fn warning(&self) -> Option<String> { None }
}

pub struct Shared {
    pub link: LinkStatus,
    /// `Some` = virtual output is unavailable or partly unavailable, with the reason and fix.
    pub sink_error: Option<String>,
    pub input: InputState,
    pub frame: OutputFrame,
    /// GUI writes these; the I/O thread reads them.
    pub profile: Profile,
    pub calibration: Calibration,
    /// Outputs only reach the OS while armed.
    pub armed: bool,
    /// GUI simulator: replaces the hardware input while `Some`.
    pub sim: Option<InputState>,
    /// All lamps full while true.
    pub lamp_test: bool,
}
impl Default for Shared {
    fn default() -> Self {
        Self { link: LinkStatus::default(), sink_error: None, input: InputState::default(), frame: OutputFrame::default(),
            profile: Profile::default(), calibration: Calibration::default(), armed: false, sim: None, lamp_test: false }
    }
}
pub type SharedRef = Arc<Mutex<Shared>>;
