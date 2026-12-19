//! `--simulate N[,N…]`: fake devices at N % so overlays, stacking, tray and
//! hotkey can be tried without (or with a full) battery.

use std::time::SystemTime;

use windows::Win32::Foundation::HANDLE;

use super::BatterySource;
use crate::model::{BatteryInfo, ChargeState, Connection, DeviceId, DeviceState};

pub struct Simulated {
    levels: Vec<u8>,
}

impl Simulated {
    pub fn new(levels: &[u8]) -> Simulated {
        Simulated { levels: levels.iter().map(|p| (*p).min(100)).collect() }
    }
}

/// `"5,9"` -> `[5, 9]`; anything unparsable gives the default single device at 5 %.
pub fn parse_levels(arg: Option<&str>) -> Vec<u8> {
    let levels: Option<Vec<u8>> = arg.and_then(|a| a.split(',').map(|p| p.trim().parse().ok()).collect());
    levels.filter(|l| !l.is_empty()).unwrap_or_else(|| vec![5])
}

impl BatterySource for Simulated {
    fn name(&self) -> &'static str {
        "simulated"
    }
    fn rescan(&mut self) {}
    fn poll(&mut self) {}
    fn wait_handles(&mut self) -> Vec<HANDLE> {
        Vec::new()
    }
    fn process_pending(&mut self) -> bool {
        false
    }
    fn needs_rescan(&self) -> bool {
        false
    }
    fn devices(&self) -> Vec<DeviceState> {
        let name = crate::i18n::t().simulated_device;
        self.levels
            .iter()
            .enumerate()
            .map(|(i, &percent)| DeviceState {
                id: DeviceId { source: "simulated", key: (i + 1).to_string() },
                name: if self.levels.len() == 1 { name.into() } else { format!("{name} {}", i + 1) },
                kind: Some("mouse".into()),
                connection: Connection::Receiver { receiver_pid: 0, slot: i as u8 + 1 },
                battery: Some(BatteryInfo::new(percent, ChargeState::Discharging)),
                last_update: Some(SystemTime::now()),
                stale: false,
                details: vec![("Firmware".into(), "SIM 00.00.B0000".into())],
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_from_the_command_line() {
        assert_eq!(parse_levels(Some("5,9")), [5, 9]);
        assert_eq!(parse_levels(Some("12")), [12]);
        assert_eq!(parse_levels(Some("x")), [5]);
        assert_eq!(parse_levels(None), [5]);
    }

    #[test]
    fn one_device_per_level() {
        let names: Vec<_> = Simulated::new(&[5, 9]).devices().into_iter().map(|d| (d.id.key, d.battery.unwrap().percent)).collect();
        assert_eq!(names, [("1".to_string(), 5), ("2".to_string(), 9)]);
    }
}
