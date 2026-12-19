//! Keyboards on a 2.4 GHz dongle that answer the vendor battery query
//! (see [`protocol`]). Pilot model: AULA S75 Pro. The same keyboard on its USB
//! cable is recognised too and shown as charging, since it reports no charge
//! there; both paths share one device id, so they are merged.

pub mod models;
pub mod protocol;
#[cfg(test)]
mod sim;
pub mod win32;

use std::collections::HashMap;
use std::time::{Duration, Instant, SystemTime};

use windows::Win32::Foundation::HANDLE;

use self::models::CableModel;
use self::protocol::{battery_query_report, parse_battery, BatteryReply};
use super::hid::{HidError, Transport};
use super::BatterySource;
use crate::model::{BatteryInfo, ChargeState, Connection, DeviceId, DeviceState};

pub const SOURCE_NAME: &str = "rf-dongle";
/// A sleeping keyboard does not answer at all; the vendor tools wait one second.
const REPLY_TIMEOUT: Duration = Duration::from_millis(1000);

/// What the bus found: a dongle to query, or a keyboard on its cable.
pub enum Found {
    Dongle { path: String, vid: u16, pid: u16, product: Option<String> },
    Cable(&'static CableModel),
}

pub trait Bus: Send {
    fn enumerate(&mut self) -> Vec<Found>;
    fn open(&mut self, path: &str) -> Result<Box<dyn Transport>, HidError>;
}

struct Dongle {
    key: String,
    name: String,
    vid: u16,
    pid: u16,
    link: Box<dyn Transport>,
    dead: bool,
}

/// Last charge a keyboard reported. Kept across rescans, so a keyboard that is
/// switched to its cable keeps showing its last level.
#[derive(Clone, Debug, PartialEq)]
struct Reading {
    percent: u8,
    at: SystemTime,
    stale: bool,
}

pub struct RfDongle {
    bus: Box<dyn Bus>,
    dongles: Vec<Dongle>,
    cables: Vec<&'static CableModel>,
    readings: HashMap<String, Reading>,
    rescan_needed: bool,
    reply_timeout: Duration,
}

impl RfDongle {
    pub fn new(bus: Box<dyn Bus>) -> Self {
        RfDongle {
            bus,
            dongles: Vec::new(),
            cables: Vec::new(),
            readings: HashMap::new(),
            rescan_needed: false,
            reply_timeout: REPLY_TIMEOUT,
        }
    }

    #[cfg(test)]
    fn with_reply_timeout(mut self, timeout: Duration) -> Self {
        self.reply_timeout = timeout;
        self
    }

    /// Ask one dongle for the charge and record the answer.
    fn query(&mut self, pos: usize) {
        let dongle = &mut self.dongles[pos];
        let result = ask(dongle.link.as_mut(), self.reply_timeout);
        let key = dongle.key.clone();
        match result {
            Ok(Some(reply)) => {
                self.apply(&key, reply);
            }
            Ok(None) | Err(HidError::Timeout) => {
                self.mark_stale(&key);
            }
            Err(HidError::Io(_)) => {
                self.dongles[pos].dead = true;
                self.mark_stale(&key);
            }
        }
    }

    /// Returns true if the shown state changed.
    fn apply(&mut self, key: &str, reply: BatteryReply) -> bool {
        match reply {
            BatteryReply::Percent(percent) => {
                let new = Reading { percent, at: SystemTime::now(), stale: false };
                let old = self.readings.insert(key.to_string(), new);
                old.is_none_or(|o| o.percent != percent || o.stale)
            }
            BatteryReply::NoReading => self.mark_stale(key),
        }
    }

    fn mark_stale(&mut self, key: &str) -> bool {
        match self.readings.get_mut(key) {
            Some(r) => !std::mem::replace(&mut r.stale, true),
            None => false,
        }
    }

    fn dongle_state(&self, d: &Dongle) -> Option<DeviceState> {
        let r = self.readings.get(&d.key)?;
        Some(DeviceState {
            id: DeviceId { source: SOURCE_NAME, key: d.key.clone() },
            name: d.name.clone(),
            kind: Some("keyboard".into()),
            connection: Connection::Dongle { pid: d.pid },
            battery: Some(BatteryInfo::new(r.percent, ChargeState::Unknown)),
            last_update: Some(r.at),
            stale: r.stale,
            details: vec![
                ("Protocol".into(), "2.4 GHz dongle, battery query 0x20".into()),
                ("USB id".into(), format!("{:04X}:{:04X}", d.vid, d.pid)),
            ],
        })
    }

    fn cable_state(&self, c: &CableModel) -> DeviceState {
        let key = models::key(c.dongle.0, c.dongle.1);
        let reading = self.readings.get(&key);
        let battery = reading.map(|r| BatteryInfo {
            // On the cable the keyboard stops answering the dongle, so the
            // last dongle reading is all there is; it is no longer current.
            estimated: r.stale,
            external_power: true,
            ..BatteryInfo::new(r.percent, ChargeState::Charging)
        });
        let mut details = vec![("USB id".into(), format!("{:04X}:{:04X}", c.vid, c.pid))];
        if battery.is_none() {
            details.push(("Battery".into(), "charging; the keyboard reports no level over the cable".into()));
        }
        DeviceState {
            id: DeviceId { source: SOURCE_NAME, key },
            name: c.name.into(),
            kind: Some("keyboard".into()),
            connection: Connection::Wired,
            battery,
            last_update: reading.map(|r| r.at),
            stale: false,
            details,
        }
    }
}

/// Send the battery query and wait for its reply. `Ok(None)`: no reply in time.
/// Unrelated input on the channel (other software talking to the dongle) is skipped.
fn ask(link: &mut dyn Transport, timeout: Duration) -> Result<Option<BatteryReply>, HidError> {
    link.write(&battery_query_report())?;
    let deadline = Instant::now() + timeout;
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Ok(None);
        }
        let Some(report) = link.read(remaining)? else { continue };
        if let Some(reply) = parse_battery(&report) {
            return Ok(Some(reply));
        }
    }
}

impl BatterySource for RfDongle {
    fn name(&self) -> &'static str {
        SOURCE_NAME
    }

    fn rescan(&mut self) {
        self.dongles.clear();
        self.cables.clear();
        self.rescan_needed = false;
        let mut seen: HashMap<String, usize> = HashMap::new();
        for found in self.bus.enumerate() {
            match found {
                Found::Dongle { path, vid, pid, product } => {
                    let Ok(link) = self.bus.open(&path) else { continue };
                    // Two identical dongles get distinct keys; the first keeps
                    // the plain one, which its cable also uses.
                    let base = models::key(vid, pid);
                    let n = seen.entry(base.clone()).or_default();
                    *n += 1;
                    let key = if *n == 1 { base } else { format!("{base}#{n}") };
                    let name = models::dongle_name(product.as_deref());
                    self.dongles.push(Dongle { key, name, vid, pid, link, dead: false });
                }
                // A keyboard may expose its vendor page more than once.
                Found::Cable(model) if !self.cables.iter().any(|c| std::ptr::eq(*c, model)) => self.cables.push(model),
                Found::Cable(_) => {}
            }
        }
        self.poll();
    }

    fn poll(&mut self) {
        for pos in 0..self.dongles.len() {
            if !self.dongles[pos].dead {
                self.query(pos);
            }
        }
        self.rescan_needed |= self.dongles.iter().any(|d| d.dead);
    }

    fn wait_handles(&mut self) -> Vec<HANDLE> {
        self.dongles.iter_mut().filter(|d| !d.dead).filter_map(|d| d.link.wait_handle()).collect()
    }

    fn process_pending(&mut self) -> bool {
        let mut replies = Vec::new();
        for d in self.dongles.iter_mut().filter(|d| !d.dead) {
            loop {
                match d.link.read(Duration::ZERO) {
                    Ok(Some(report)) => replies.extend(parse_battery(&report).map(|r| (d.key.clone(), r))),
                    Ok(None) => break,
                    Err(_) => {
                        d.dead = true;
                        break;
                    }
                }
            }
        }
        self.rescan_needed |= self.dongles.iter().any(|d| d.dead);
        let mut changed = false;
        for (key, reply) in replies {
            changed |= self.apply(&key, reply);
        }
        changed
    }

    fn needs_rescan(&self) -> bool {
        self.rescan_needed
    }

    fn devices(&self) -> Vec<DeviceState> {
        let dongles = self.dongles.iter().filter_map(|d| self.dongle_state(d));
        let cables = self.cables.iter().map(|c| self.cable_state(c));
        dongles.chain(cables).collect()
    }
}

#[cfg(test)]
mod tests;
