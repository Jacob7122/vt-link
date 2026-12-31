//! OS side: USB link to the controller and virtual output devices.
use vt_core::shared::{DeviceLink, OutputSink};
pub mod device;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(windows)]
mod windows;

pub fn open_device() -> Box<dyn DeviceLink> { Box::new(device::UsbLink::new()) }
/// Err = reason plus how to fix it; the caller retries.
pub fn open_sink() -> Result<Box<dyn OutputSink>, String> {
    #[cfg(target_os = "linux")]
    return linux::Sink::new().map(|s| Box::new(s) as _);
    #[cfg(windows)]
    return windows::Sink::new().map(|s| Box::new(s) as _);
}
