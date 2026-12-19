use std::time::Duration;

use super::sim::{SimBus, SimDongle};
use super::RfDongle;
use crate::model::{ChargeState, Connection, Snapshot};
use crate::sources::BatterySource;

fn source(bus: SimBus) -> RfDongle {
    RfDongle::new(Box::new(bus)).with_reply_timeout(Duration::from_millis(30))
}

fn snapshot(src: &RfDongle) -> Snapshot {
    Snapshot::from_devices(src.devices())
}

#[test]
fn s75_pro_on_its_dongle() {
    let mut src = source(SimBus { dongles: vec![SimDongle::new("2.4G Dongle", Some(73))], ..Default::default() });
    src.rescan();
    let snap = snapshot(&src);
    assert_eq!(snap.devices.len(), 1);
    let d = &snap.devices[0];
    assert_eq!(d.name, "AULA S75 Pro");
    assert_eq!(d.kind.as_deref(), Some("keyboard"));
    assert_eq!(d.connection, Connection::Dongle { pid: 0x024F });
    assert_eq!(d.id.key, "05ac:024f");
    let b = d.battery.as_ref().unwrap();
    assert_eq!((b.percent, b.estimated, b.charge), (73, false, ChargeState::Unknown));
    assert!(!d.stale);
}

#[test]
fn a_dongle_without_an_answering_keyboard_is_not_a_device() {
    let mut src = source(SimBus { dongles: vec![SimDongle::new("2.4G Dongle", None)], ..Default::default() });
    src.rescan();
    assert!(src.devices().is_empty());
}

#[test]
fn zero_percent_is_no_reading() {
    let mut src = source(SimBus { dongles: vec![SimDongle::new("2.4G Dongle", Some(0))], ..Default::default() });
    src.rescan();
    assert!(src.devices().is_empty(), "never had a real reading");
}

#[test]
fn sleeping_keyboard_keeps_last_value_and_goes_stale() {
    let dongle = SimDongle::new("2.4G Dongle", Some(40));
    let mut src = source(SimBus { dongles: vec![dongle.clone()], ..Default::default() });
    src.rescan();
    dongle.set_level(None);
    src.poll();
    let d = &snapshot(&src).devices[0];
    assert!(d.stale);
    assert_eq!(d.battery.as_ref().unwrap().percent, 40);

    dongle.set_level(Some(38));
    src.poll();
    let d = &snapshot(&src).devices[0];
    assert!(!d.stale);
    assert_eq!(d.battery.as_ref().unwrap().percent, 38);
}

#[test]
fn unsolicited_reply_updates_without_polling() {
    let dongle = SimDongle::new("2.4G Dongle", Some(60));
    let mut src = source(SimBus { dongles: vec![dongle.clone()], ..Default::default() });
    src.rescan();
    dongle.push_raw(&[0, 0x11, 0x05]);
    assert!(!src.process_pending(), "unrelated input changes nothing");
    dongle.push_reply(59);
    assert!(src.process_pending());
    assert_eq!(snapshot(&src).devices[0].battery.as_ref().unwrap().percent, 59);
    dongle.push_reply(59);
    assert!(!src.process_pending(), "same value again is no change");
}

#[test]
fn keyboard_on_its_cable_is_charging_with_the_last_dongle_level() {
    let dongle = SimDongle::new("2.4G Dongle", Some(22));
    let bus = SimBus { dongles: vec![dongle.clone()], ..Default::default() };
    let cable = bus.cable.clone();
    let mut src = source(bus);
    src.rescan();

    // Switched to cable mode: the dongle stays plugged in but gets no answer.
    dongle.set_level(None);
    *cable.lock().unwrap() = true;
    src.rescan();
    let snap = snapshot(&src);
    assert_eq!(snap.devices.len(), 1, "cable and dongle are one keyboard");
    let d = &snap.devices[0];
    assert_eq!(d.connection, Connection::Wired);
    assert_eq!(d.name, "AULA S75 Pro");
    let b = d.battery.as_ref().unwrap();
    assert_eq!((b.percent, b.charge, b.estimated, b.external_power), (22, ChargeState::Charging, true, true));
}

#[test]
fn cable_without_any_reading_has_no_battery() {
    let bus = SimBus::default();
    *bus.cable.lock().unwrap() = true;
    let mut src = source(bus);
    src.rescan();
    let snap = snapshot(&src);
    assert_eq!(snap.devices.len(), 1);
    assert!(snap.devices[0].battery.is_none());
    assert!(!snap.devices[0].stale);
}

#[test]
fn unplugged_dongle_asks_for_a_rescan() {
    let dongle = SimDongle::new("2.4G Dongle", Some(50));
    let mut src = source(SimBus { dongles: vec![dongle.clone()], ..Default::default() });
    src.rescan();
    assert!(!src.needs_rescan());
    dongle.unplug();
    src.poll();
    assert!(src.needs_rescan());
    src.rescan();
    assert!(src.devices().is_empty());
    assert!(!src.needs_rescan());
}

#[test]
fn two_dongles_get_distinct_ids() {
    let bus = SimBus {
        dongles: vec![SimDongle::new("2.4G Dongle", Some(50)), SimDongle::new("F108Pro Dongle", Some(80))],
        ..Default::default()
    };
    let mut src = source(bus);
    src.rescan();
    let snap = snapshot(&src);
    let ids: Vec<_> = snap.devices.iter().map(|d| (d.name.as_str(), d.id.key.as_str())).collect();
    assert_eq!(ids, [("AULA F108 Pro", "05ac:024f#2"), ("AULA S75 Pro", "05ac:024f")]);
}
