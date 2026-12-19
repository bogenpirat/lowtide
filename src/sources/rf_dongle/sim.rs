//! In-memory dongles for tests: answer the battery query like the real
//! firmware (with the report-id byte Windows adds), or stay silent when asleep.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::models::CABLES;
use super::protocol::{battery_query_report, FRAME_LEN};
use super::{Bus, Found};
use crate::sources::hid::{HidError, Transport};

#[derive(Clone, Default)]
pub struct SimDongle {
    pub product: Option<String>,
    /// Charge the keyboard reports; None while it sleeps.
    pub level: Arc<Mutex<Option<u8>>>,
    pub input: Arc<Mutex<VecDeque<Vec<u8>>>>,
    pub unplugged: Arc<Mutex<bool>>,
}

impl SimDongle {
    pub fn new(product: &str, level: Option<u8>) -> SimDongle {
        SimDongle { product: Some(product.into()), level: Arc::new(Mutex::new(level)), ..Default::default() }
    }

    pub fn set_level(&self, level: Option<u8>) {
        *self.level.lock().unwrap() = level;
    }

    pub fn unplug(&self) {
        *self.unplugged.lock().unwrap() = true;
    }

    /// Queue an input report as if the keyboard had sent it by itself.
    pub fn push_reply(&self, percent: u8) {
        self.input.lock().unwrap().push_back(reply(percent));
    }

    pub fn push_raw(&self, report: &[u8]) {
        self.input.lock().unwrap().push_back(report.to_vec());
    }
}

pub fn reply(percent: u8) -> Vec<u8> {
    let mut r = vec![0u8; FRAME_LEN + 1];
    r[1..5].copy_from_slice(&[0x20, 0x01, 0x00, percent]);
    r
}

#[derive(Default)]
pub struct SimBus {
    pub dongles: Vec<SimDongle>,
    pub cable: Arc<Mutex<bool>>,
}

impl Bus for SimBus {
    fn enumerate(&mut self) -> Vec<Found> {
        let mut out: Vec<Found> = self
            .dongles
            .iter()
            .enumerate()
            .filter(|(_, d)| !*d.unplugged.lock().unwrap())
            .map(|(i, d)| Found::Dongle { path: format!("sim-{i}"), vid: 0x05AC, pid: 0x024F, product: d.product.clone() })
            .collect();
        if *self.cable.lock().unwrap() {
            out.push(Found::Cable(&CABLES[0]));
            out.push(Found::Cable(&CABLES[0]));
        }
        out
    }

    fn open(&mut self, path: &str) -> Result<Box<dyn Transport>, HidError> {
        let i: usize = path.strip_prefix("sim-").and_then(|n| n.parse().ok()).ok_or(HidError::Io("no such device".into()))?;
        Ok(Box::new(SimLink(self.dongles[i].clone())))
    }
}

struct SimLink(SimDongle);

impl Transport for SimLink {
    fn write(&mut self, report: &[u8]) -> Result<(), HidError> {
        if *self.0.unplugged.lock().unwrap() {
            return Err(HidError::Io("device removed".into()));
        }
        assert_eq!(report, battery_query_report().as_slice(), "only the battery query is ever sent");
        if let Some(p) = *self.0.level.lock().unwrap() {
            // Some other software's traffic first, then the answer.
            self.0.push_raw(&[0, 0x11, 0x05, 0x00, 0x42]);
            self.0.push_reply(p);
        }
        Ok(())
    }

    fn read(&mut self, timeout: Duration) -> Result<Option<Vec<u8>>, HidError> {
        if *self.0.unplugged.lock().unwrap() {
            return Err(HidError::Io("device removed".into()));
        }
        let next = self.0.input.lock().unwrap().pop_front();
        if next.is_none() {
            std::thread::sleep(timeout);
        }
        Ok(next)
    }
}
