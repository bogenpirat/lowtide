//! Finds Logitech HID++ collections among all HID collections and opens them
//! with the shared Windows HID layer.

use std::collections::HashMap;

use super::frame::HidppError;
use super::transport::{Bus, InterfaceDesc};
use crate::sources::hid::win32::{collections, HidHandle};
use crate::sources::hid::Transport;

const LOGITECH_VID: u16 = 0x046D;
/// Receivers and older wired devices: vendor page 0xFF00, usage 1 = short, 2 = long reports.
const RECEIVER_PAGE: u16 = 0xFF00;
const USAGE_SHORT: u16 = 0x0001;
const USAGE_LONG: u16 = 0x0002;
/// Directly attached newer gaming devices (e.g. PRO 2 LIGHTSPEED by cable).
const DIRECT_PAGE: u16 = 0xFF43;
const DIRECT_USAGE_LONG: u16 = 0x0302;

pub struct Win32Bus;

impl Bus for Win32Bus {
    fn enumerate(&mut self) -> Vec<InterfaceDesc> {
        let mut longs = Vec::new();
        let mut shorts = HashMap::new();
        for c in collections() {
            if c.vid != LOGITECH_VID {
                continue;
            }
            match (c.usage_page, c.usage) {
                (RECEIVER_PAGE, USAGE_LONG) => longs.push((c.path, c.pid, false)),
                (DIRECT_PAGE, DIRECT_USAGE_LONG) => longs.push((c.path, c.pid, true)),
                (RECEIVER_PAGE, USAGE_SHORT) => {
                    shorts.insert(sibling_key(&c.path), c.path);
                }
                _ => {}
            }
        }
        let mut out: Vec<InterfaceDesc> = longs
            .into_iter()
            .map(|(long_path, pid, direct)| InterfaceDesc {
                short_path: shorts.get(&sibling_key(&long_path)).cloned(),
                long_path,
                pid,
                direct,
            })
            .collect();
        out.sort_by_key(|d| !d.direct);
        out
    }

    fn open(&mut self, path: &str) -> Result<Box<dyn Transport>, HidppError> {
        Ok(Box::new(HidHandle::open(path)?))
    }
}

/// Paths of collections on the same USB interface differ only in `&colNN` and in
/// the last component of the instance id; strip both to pair them up.
/// `\\?\hid#vid_046d&pid_c543&mi_02&col02#8&71cd9ff&0&0001#{guid}`
fn sibling_key(path: &str) -> String {
    let lower = path.to_ascii_lowercase();
    let parts: Vec<&str> = lower.split('#').collect();
    if parts.len() < 3 {
        return lower;
    }
    let hw = match parts[1].find("&col") {
        Some(i) => &parts[1][..i],
        None => parts[1],
    };
    let instance = parts[2].rsplit_once('&').map_or(parts[2], |(head, _)| head);
    format!("{hw}#{instance}")
}

#[cfg(test)]
mod tests {
    use super::sibling_key;

    #[test]
    fn sibling_collections_share_a_key() {
        let long = r"\\?\hid#vid_046d&pid_c543&mi_02&col02#8&71cd9ff&0&0001#{4d1e55b2-f16f-11cf-88cb-001111000030}";
        let short = r"\\?\HID#VID_046D&PID_C543&MI_02&Col01#8&71cd9ff&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}";
        let other = r"\\?\hid#vid_046d&pid_c543&mi_01&col02#8&1cba63c3&0&0001#{4d1e55b2-f16f-11cf-88cb-001111000030}";
        assert_eq!(sibling_key(long), sibling_key(short));
        assert_ne!(sibling_key(long), sibling_key(other));
    }
}
