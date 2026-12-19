//! Raw HID access shared by every USB source: the byte-level [`Transport`]
//! (a real handle, or a simulator in tests) and Windows enumeration.

pub mod win32;

use std::fmt;
use std::time::Duration;

use windows::Win32::Foundation::HANDLE;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HidError {
    Timeout,
    Io(String),
}

impl fmt::Display for HidError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            HidError::Timeout => f.write_str("no response"),
            HidError::Io(e) => write!(f, "I/O error: {e}"),
        }
    }
}

/// One open HID collection.
pub trait Transport: Send {
    fn write(&mut self, report: &[u8]) -> Result<(), HidError>;

    /// Wait up to `timeout` for one input report. `Ok(None)` on timeout.
    fn read(&mut self, timeout: Duration) -> Result<Option<Vec<u8>>, HidError>;

    /// A handle that is signaled once input is ready (arms a read if needed).
    fn wait_handle(&mut self) -> Option<HANDLE> {
        None
    }
}

/// Identity of one top-level HID collection, read without opening it for I/O.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Collection {
    pub path: String,
    pub vid: u16,
    pub pid: u16,
    pub usage_page: u16,
    pub usage: u16,
}
