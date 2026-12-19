//! Reads the Bluetooth device nodes and their properties through SetupAPI.

use windows::core::{GUID, HSTRING};
use windows::Win32::Devices::DeviceAndDriverInstallation::{
    SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInfo, SetupDiGetClassDevsW, SetupDiGetDeviceInstanceIdW,
    SetupDiGetDevicePropertyW, DIGCF_ALLCLASSES, DIGCF_PRESENT, HDEVINFO, SP_DEVINFO_DATA,
};
use windows::Win32::Devices::Properties::{
    DEVPKEY_Device_ContainerId, DEVPKEY_Device_FriendlyName, DEVPROPTYPE, DEVPROP_TYPE_BOOLEAN, DEVPROP_TYPE_BYTE,
    DEVPROP_TYPE_GUID, DEVPROP_TYPE_STRING,
};
use windows::Win32::Foundation::DEVPROPKEY;

use super::{Node, Registry};

/// Battery level in percent, set by Windows' Bluetooth stack (byte).
const DEVPKEY_BLUETOOTH_BATTERY: DEVPROPKEY =
    DEVPROPKEY { fmtid: GUID::from_u128(0x104ea319_6ee2_4701_bd47_8ddbf425bbe5), pid: 2 };
/// True while the device is connected (boolean).
const DEVPKEY_BLUETOOTH_CONNECTED: DEVPROPKEY =
    DEVPROPKEY { fmtid: GUID::from_u128(0x83da6326_97a6_4088_9453_a1923f573b29), pid: 15 };

const ENUMERATORS: [&str; 3] = ["BTHENUM", "BTHLE", "BTHLEDEVICE"];

pub struct Win32Registry;

impl Registry for Win32Registry {
    fn nodes(&mut self) -> Vec<Node> {
        ENUMERATORS.iter().flat_map(|e| nodes_of(e)).collect()
    }
}

fn nodes_of(enumerator: &str) -> Vec<Node> {
    let mut out = Vec::new();
    unsafe {
        let Ok(set) = SetupDiGetClassDevsW(None, &HSTRING::from(enumerator), None, DIGCF_ALLCLASSES | DIGCF_PRESENT) else {
            return out;
        };
        for index in 0.. {
            let mut info = SP_DEVINFO_DATA { cbSize: size_of::<SP_DEVINFO_DATA>() as u32, ..Default::default() };
            if SetupDiEnumDeviceInfo(set, index, &mut info).is_err() {
                break;
            }
            let Some(instance_id) = instance_id(set, &info) else { continue };
            out.push(Node {
                instance_id,
                container: property(set, &info, &DEVPKEY_Device_ContainerId, DEVPROP_TYPE_GUID)
                    .and_then(|b| guid(&b))
                    .map(|g| format!("{{{g:?}}}")),
                name: property(set, &info, &DEVPKEY_Device_FriendlyName, DEVPROP_TYPE_STRING).and_then(|b| wide_string(&b)),
                battery: property(set, &info, &DEVPKEY_BLUETOOTH_BATTERY, DEVPROP_TYPE_BYTE).and_then(|b| b.first().copied()),
                connected: property(set, &info, &DEVPKEY_BLUETOOTH_CONNECTED, DEVPROP_TYPE_BOOLEAN)
                    .and_then(|b| b.first().copied())
                    .is_some_and(|b| b != 0),
            });
        }
        let _ = SetupDiDestroyDeviceInfoList(set);
    }
    out
}

/// A GUID as stored in memory: Data1..3 little-endian, then 8 bytes.
fn guid(b: &[u8]) -> Option<GUID> {
    let b: &[u8; 16] = b.try_into().ok()?;
    Some(GUID {
        data1: u32::from_le_bytes([b[0], b[1], b[2], b[3]]),
        data2: u16::from_le_bytes([b[4], b[5]]),
        data3: u16::from_le_bytes([b[6], b[7]]),
        data4: [b[8], b[9], b[10], b[11], b[12], b[13], b[14], b[15]],
    })
}

fn wide_string(b: &[u8]) -> Option<String> {
    let wide: Vec<u16> = b.as_chunks::<2>().0.iter().map(|&c| u16::from_le_bytes(c)).take_while(|&c| c != 0).collect();
    let s = String::from_utf16_lossy(&wide).trim().to_string();
    (!s.is_empty()).then_some(s)
}

unsafe fn instance_id(set: HDEVINFO, info: &SP_DEVINFO_DATA) -> Option<String> {
    let mut buf = [0u16; 512];
    unsafe { SetupDiGetDeviceInstanceIdW(set, info, Some(&mut buf), None).ok()? };
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    Some(String::from_utf16_lossy(&buf[..len]))
}

/// Raw bytes of a property, if present and of the expected type.
unsafe fn property(set: HDEVINFO, info: &SP_DEVINFO_DATA, key: &DEVPROPKEY, expected: DEVPROPTYPE) -> Option<Vec<u8>> {
    let mut ty = DEVPROPTYPE::default();
    let mut buf = vec![0u8; 512];
    let mut needed = 0u32;
    unsafe { SetupDiGetDevicePropertyW(set, info, key, &mut ty, Some(&mut buf), Some(&mut needed), 0).ok()? };
    if ty != expected {
        return None;
    }
    buf.truncate(needed as usize);
    Some(buf)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guid_from_memory_layout() {
        // {F80E3312-BF48-5F3F-AA18-7DD4776F0AF8} as stored in memory.
        let mem = [0x12, 0x33, 0x0E, 0xF8, 0x48, 0xBF, 0x3F, 0x5F, 0xAA, 0x18, 0x7D, 0xD4, 0x77, 0x6F, 0x0A, 0xF8];
        let g = guid(&mem).unwrap();
        assert_eq!(g, GUID::from_u128(0xF80E3312_BF48_5F3F_AA18_7DD4776F0AF8));
        assert_eq!(format!("{{{g:?}}}"), "{F80E3312-BF48-5F3F-AA18-7DD4776F0AF8}");
        assert_eq!(guid(&mem[..15]), None);
    }

    /// Prints what this machine's Bluetooth nodes look like:
    /// `cargo test print_bluetooth_nodes -- --ignored --nocapture`
    #[test]
    #[ignore = "reads real hardware"]
    fn print_bluetooth_nodes() {
        for n in Win32Registry.nodes().iter().filter(|n| n.battery.is_some() || n.name.is_some()) {
            println!("{n:?}");
        }
        println!("{:#?}", super::super::merge(&Win32Registry.nodes()));
    }
}
