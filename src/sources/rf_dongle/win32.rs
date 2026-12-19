//! Finds listed dongles and cabled keyboards among all HID collections.

use super::models::{cable_for, dongle_for, CABLES};
use super::{Bus, Found};
use crate::sources::hid::win32::{collections, product_string, HidHandle};
use crate::sources::hid::{HidError, Transport};

pub struct Win32Bus;

impl Bus for Win32Bus {
    fn enumerate(&mut self) -> Vec<Found> {
        let mut out = Vec::new();
        for c in collections() {
            if dongle_for(c.vid, c.pid, c.usage_page, c.usage).is_some() {
                let product = product_string(&c.path);
                out.push(Found::Dongle { path: c.path, vid: c.vid, pid: c.pid, product });
            } else if CABLES.iter().any(|m| (m.vid, m.pid, m.usage_page) == (c.vid, c.pid, c.usage_page)) {
                // Only now is the product string worth reading.
                if let Some(model) = cable_for(c.vid, c.pid, c.usage_page, product_string(&c.path).as_deref()) {
                    out.push(Found::Cable(model));
                }
            }
        }
        out
    }

    fn open(&mut self, path: &str) -> Result<Box<dyn Transport>, HidError> {
        Ok(Box::new(HidHandle::open(path)?))
    }
}
