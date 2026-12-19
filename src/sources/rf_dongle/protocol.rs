//! Framing of the vendor protocol spoken by 2.4 GHz keyboard dongles such as
//! the AULA S75 Pro's (`05AC:024F`), reverse-engineered by the community
//! (github.com/euriconicacio/aula-s75-macos, github.com/paulcoding810/open-aula).
//!
//! A frame is 32 bytes: `cmd len seq data[28] checksum`, where the checksum is
//! the sum of the first 31 bytes, modulo 256. The battery query is command
//! 0x20; the keyboard answers with a frame starting with the same three bytes
//! and the charge in percent at byte 3. Windows adds a report-id byte (0)
//! in front, since the collection has no report ids.

pub const FRAME_LEN: usize = 32;
const CMD_BATTERY: u8 = 0x20;
const BATTERY_LEN: u8 = 0x01;

pub fn checksum(frame: &[u8]) -> u8 {
    frame.iter().take(FRAME_LEN - 1).fold(0u8, |sum, b| sum.wrapping_add(*b))
}

fn build(cmd: u8, len: u8, seq: u8) -> [u8; FRAME_LEN] {
    let mut f = [0u8; FRAME_LEN];
    f[0] = cmd;
    f[1] = len;
    f[2] = seq;
    f[FRAME_LEN - 1] = checksum(&f);
    f
}

/// The battery query as a Windows output report: report id 0, then the frame.
pub fn battery_query_report() -> Vec<u8> {
    let mut r = Vec::with_capacity(FRAME_LEN + 1);
    r.push(0);
    r.extend_from_slice(&build(CMD_BATTERY, BATTERY_LEN, 0));
    r
}

/// The frame inside an input report, without the report-id byte Windows adds.
fn frame_of(report: &[u8]) -> &[u8] {
    if report.len() == FRAME_LEN + 1 && report[0] == 0 { &report[1..] } else { report }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BatteryReply {
    Percent(u8),
    /// The keyboard answered 0: it has no reading (or is truly empty, which it
    /// could not report anyway).
    NoReading,
}

/// Decode an input report if it answers the battery query. The reply is
/// recognised by its echoed header alone, as the vendor driver does; its
/// checksum is not relied on.
pub fn parse_battery(report: &[u8]) -> Option<BatteryReply> {
    let f = frame_of(report);
    if f.len() < 4 || f[0] != CMD_BATTERY || f[1] != BATTERY_LEN || f[2] != 0 {
        return None;
    }
    Some(match f[3] {
        0 => BatteryReply::NoReading,
        p => BatteryReply::Percent(p.min(100)),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn battery_query_matches_the_documented_bytes() {
        let r = battery_query_report();
        assert_eq!(r.len(), 33);
        assert_eq!(r[0], 0, "report id");
        assert_eq!(&r[1..4], &[0x20, 0x01, 0x00]);
        assert!(r[4..32].iter().all(|&b| b == 0));
        assert_eq!(r[32], 0x21, "checksum of 20 01 00");
    }

    #[test]
    fn checksum_wraps_and_ignores_the_last_byte() {
        let mut f = [0xFFu8; FRAME_LEN];
        f[FRAME_LEN - 1] = 0x12;
        assert_eq!(checksum(&f), (31 * 0xFF % 256) as u8);
    }

    fn reply(percent: u8) -> Vec<u8> {
        let mut f = build(0x20, 0x01, 0x00);
        f[3] = percent;
        f[FRAME_LEN - 1] = checksum(&f);
        let mut r = vec![0];
        r.extend_from_slice(&f);
        r
    }

    #[test]
    fn reply_carries_the_percentage() {
        assert_eq!(parse_battery(&reply(73)), Some(BatteryReply::Percent(73)));
        // Without the report-id byte (other platforms, simulators) too.
        assert_eq!(parse_battery(&reply(73)[1..]), Some(BatteryReply::Percent(73)));
    }

    #[test]
    fn zero_is_no_reading_and_values_are_clamped() {
        assert_eq!(parse_battery(&reply(0)), Some(BatteryReply::NoReading));
        assert_eq!(parse_battery(&reply(180)), Some(BatteryReply::Percent(100)));
    }

    #[test]
    fn other_frames_are_not_battery_replies() {
        let mut other = reply(50);
        other[1] = 0x21;
        assert_eq!(parse_battery(&other), None);
        assert_eq!(parse_battery(&[0, 0x20, 0x01, 0x07, 50]), None, "other sequence number");
        assert_eq!(parse_battery(&[0x20, 0x01]), None, "too short");
    }
}
