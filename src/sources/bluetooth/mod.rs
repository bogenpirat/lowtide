//! Bluetooth devices with the standard Battery Service. Windows itself reads
//! the level (from the GATT Battery Service, or the hands-free profile of
//! headsets) and keeps it as a device property; this source only reads that
//! property, so it causes no radio traffic and works for any vendor.
//!
//! Windows keeps the last level after a device disconnects, so only devices
//! that are connected are trusted; one that disconnects keeps its last value
//! and is marked stale.

pub mod win32;

use std::collections::BTreeMap;
use std::time::SystemTime;

use windows::Win32::Foundation::HANDLE;

use super::BatterySource;
use crate::model::{BatteryInfo, ChargeState, Connection, DeviceId, DeviceState};

pub const SOURCE_NAME: &str = "bluetooth";

/// One device node below the Bluetooth enumerators (a physical device has many:
/// one per profile or GATT service), with the properties that matter here.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Node {
    pub instance_id: String,
    pub container: Option<String>,
    pub name: Option<String>,
    pub battery: Option<u8>,
    pub connected: bool,
}

pub trait Registry: Send {
    fn nodes(&mut self) -> Vec<Node>;
}

/// One physical device: all nodes of one container, merged.
#[derive(Clone, Debug, PartialEq)]
pub struct Merged {
    pub key: String,
    pub name: String,
    pub battery: Option<u8>,
    pub connected: bool,
}

/// The Bluetooth address in an instance id, e.g. `6CFBED1009CE` in
/// `BTHENUM\{…}_VID&00010067_PID&2E46\7&2C125F3B&0&6CFBED1009CE_C00000000`
/// or `BTHLE\DEV_6CFBED1009CE\7&155D15D3&0&6CFBED1009CE`.
pub fn address(instance_id: &str) -> Option<String> {
    instance_id
        .split(['\\', '&', '_'])
        .find(|t| t.len() == 12 && t.bytes().all(|b| b.is_ascii_hexdigit()) && t.bytes().any(|b| b != b'0'))
        .map(|t| t.to_ascii_uppercase())
}

/// The node that stands for the whole device (named as in Windows Settings).
fn is_device_node(instance_id: &str) -> bool {
    let upper = instance_id.to_ascii_uppercase();
    upper.starts_with(r"BTHENUM\DEV_") || upper.starts_with(r"BTHLE\DEV_")
}

/// Profile nodes are named after the device plus the profile.
fn strip_profile(name: &str) -> &str {
    ["Hands-Free AG", "Hands-Free", "AVRCP-Transport", "Avrcp Transport"]
        .iter()
        .find_map(|suffix| name.strip_suffix(suffix))
        .map_or(name, str::trim_end)
}

/// Group nodes by container; keep devices that have a battery level.
pub fn merge(nodes: &[Node]) -> Vec<Merged> {
    let mut groups: BTreeMap<&str, Vec<&Node>> = BTreeMap::new();
    for n in nodes {
        // The local radio and its virtual ports live in the null container.
        if let Some(c) = n.container.as_deref().filter(|c| !c.starts_with("{00000000-0000-0000-")) {
            groups.entry(c).or_default().push(n);
        }
    }
    groups
        .values()
        .filter_map(|group| {
            let battery = group.iter().find_map(|n| n.battery)?;
            let key = group.iter().find_map(|n| address(&n.instance_id))?;
            let name = group
                .iter()
                .find(|n| is_device_node(&n.instance_id))
                .and_then(|n| n.name.clone())
                .or_else(|| group.iter().find_map(|n| n.name.as_deref().map(|s| strip_profile(s).to_string())))
                .unwrap_or_else(|| key.clone());
            Some(Merged { key, name, battery: Some(battery.min(100)), connected: group.iter().any(|n| n.connected) })
        })
        .collect()
}

struct Tracked {
    name: String,
    percent: u8,
    at: SystemTime,
    stale: bool,
}

pub struct Bluetooth {
    registry: Box<dyn Registry>,
    devices: BTreeMap<String, Tracked>,
}

impl Bluetooth {
    pub fn new(registry: Box<dyn Registry>) -> Self {
        Bluetooth { registry, devices: BTreeMap::new() }
    }
}

impl BatterySource for Bluetooth {
    fn name(&self) -> &'static str {
        SOURCE_NAME
    }

    fn rescan(&mut self) {
        self.poll();
    }

    fn poll(&mut self) {
        let merged = merge(&self.registry.nodes());
        let now = SystemTime::now();
        for (key, dev) in self.devices.iter_mut() {
            if !merged.iter().any(|m| &m.key == key && m.connected) {
                dev.stale = true;
            }
        }
        for m in merged.into_iter().filter(|m| m.connected) {
            let percent = m.battery.unwrap_or(0);
            self.devices.insert(m.key, Tracked { name: m.name, percent, at: now, stale: false });
        }
    }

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
        self.devices
            .iter()
            .map(|(key, d)| DeviceState {
                id: DeviceId { source: SOURCE_NAME, key: key.clone() },
                name: d.name.clone(),
                kind: None,
                connection: Connection::Bluetooth,
                battery: Some(BatteryInfo::new(d.percent, ChargeState::Unknown)),
                last_update: Some(d.at),
                stale: d.stale,
                details: vec![("Bluetooth address".into(), key.clone())],
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::*;

    const JABRA: &str = "{F80E3312-BF48-5F3F-AA18-7DD4776F0AF8}";

    fn node(id: &str, container: &str, name: Option<&str>, battery: Option<u8>, connected: bool) -> Node {
        Node {
            instance_id: id.into(),
            container: Some(container.into()),
            name: name.map(Into::into),
            battery,
            connected,
        }
    }

    fn headset(battery: u8, connected: bool) -> Vec<Node> {
        vec![
            node(
                r"BTHENUM\{0000111E-0000-1000-8000-00805F9B34FB}_VID&00010067_PID&2E46\7&2C125F3B&0&6CFBED1009CE_C00000000",
                JABRA,
                Some("Jabra Elite 8 Active Gen 2 Hands-Free AG"),
                Some(battery),
                connected,
            ),
            node(r"BTHENUM\DEV_6CFBED1009CE\7&2C125F3B&0&BLUETOOTHDEVICE_6CFBED1009CE", JABRA, Some("Jabra Elite 8 Active Gen 2"), None, false),
            node(r"BTHENUM\{00001101-0000-1000-8000-00805F9B34FB}_LOCALMFG&0000\7&7145A2A&0&000000000000_00000000", "{00000000-0000-0000-FFFF-FFFFFFFFFFFF}", Some("COM3"), Some(5), true),
        ]
    }

    #[test]
    fn addresses_from_instance_ids() {
        assert_eq!(address(r"BTHLE\DEV_6cfbed1009ce\7&155D15D3&0&6CFBED1009CE").as_deref(), Some("6CFBED1009CE"));
        assert_eq!(
            address(r"BTHENUM\{0000111E-0000-1000-8000-00805F9B34FB}_VID&00010094_PID&0004\7&2C125F3B&0&00BB4392B462_C00000000").as_deref(),
            Some("00BB4392B462")
        );
        assert_eq!(address(r"BTHENUM\{00001101-0000-1000-8000-00805F9B34FB}_LOCALMFG&0000\7&7145A2A&0&000000000000_00000000"), None);
    }

    #[test]
    fn nodes_of_one_container_are_one_device_named_like_in_settings() {
        let merged = merge(&headset(80, true));
        assert_eq!(
            merged,
            [Merged { key: "6CFBED1009CE".into(), name: "Jabra Elite 8 Active Gen 2".into(), battery: Some(80), connected: true }]
        );
    }

    #[test]
    fn without_the_device_node_the_profile_suffix_is_dropped() {
        let nodes = vec![headset(80, true).remove(0)];
        assert_eq!(merge(&nodes)[0].name, "Jabra Elite 8 Active Gen 2");
    }

    struct Fake(Arc<Mutex<Vec<Node>>>);
    impl Registry for Fake {
        fn nodes(&mut self) -> Vec<Node> {
            self.0.lock().unwrap().clone()
        }
    }

    #[test]
    fn only_connected_devices_appear_and_disconnecting_makes_them_stale() {
        let nodes = Arc::new(Mutex::new(headset(80, false)));
        let mut src = Bluetooth::new(Box::new(Fake(nodes.clone())));
        src.rescan();
        assert!(src.devices().is_empty(), "the level of a disconnected device is old");

        *nodes.lock().unwrap() = headset(75, true);
        src.poll();
        let d = &src.devices()[0];
        assert_eq!((d.battery.as_ref().unwrap().percent, d.stale), (75, false));
        assert_eq!(d.connection, Connection::Bluetooth);
        assert_eq!(d.id.key, "6CFBED1009CE");

        *nodes.lock().unwrap() = headset(75, false);
        src.poll();
        assert!(src.devices()[0].stale);

        *nodes.lock().unwrap() = vec![];
        src.poll();
        assert!(src.devices()[0].stale, "unpaired: still the last known value");
    }
}
