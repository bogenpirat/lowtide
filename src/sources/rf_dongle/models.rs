//! Which hardware this source talks to. Only collections listed here are ever
//! written to: usage page 0xFF60 / usage 0x61 is also the raw-HID channel of
//! every QMK/VIA keyboard, which must never receive these vendor commands.

/// A 2.4 GHz dongle that answers the battery query.
pub struct DongleModel {
    pub vid: u16,
    pub pid: u16,
    pub usage_page: u16,
    pub usage: u16,
}

/// A keyboard on its USB cable. It reports no charge there, but being on the
/// cable means it is charging. Matched by product string as well, because
/// the vendor/product id is a generic one of the chip maker.
pub struct CableModel {
    pub vid: u16,
    pub pid: u16,
    pub usage_page: u16,
    pub product: &'static str,
    pub name: &'static str,
    /// The dongle of the same keyboard, so both show up as one device.
    pub dongle: (u16, u16),
}

/// SONiX-based dongle with the "2.4G Dongle" firmware: AULA S75 Pro and
/// F108 Pro, AJAZZ AF82 and others.
pub const DONGLES: &[DongleModel] = &[DongleModel { vid: 0x05AC, pid: 0x024F, usage_page: 0xFF60, usage: 0x61 }];

pub const CABLES: &[CableModel] = &[CableModel {
    vid: 0x0C45,
    pid: 0x800A,
    usage_page: 0xFF13,
    product: "AULA-S75Pro",
    name: "AULA S75 Pro",
    dongle: (0x05AC, 0x024F),
}];

pub fn dongle_for(vid: u16, pid: u16, usage_page: u16, usage: u16) -> Option<&'static DongleModel> {
    DONGLES.iter().find(|m| (m.vid, m.pid, m.usage_page, m.usage) == (vid, pid, usage_page, usage))
}

pub fn cable_for(vid: u16, pid: u16, usage_page: u16, product: Option<&str>) -> Option<&'static CableModel> {
    let product = product?;
    CABLES.iter().find(|m| (m.vid, m.pid, m.usage_page) == (vid, pid, usage_page) && m.product == product)
}

/// Device name from the dongle's USB product string. The S75 Pro dongle
/// calls itself just "2.4G Dongle"; others carry the model, e.g. "F108Pro Dongle".
pub fn dongle_name(product: Option<&str>) -> String {
    match product.map(str::trim) {
        None | Some("") | Some("2.4G Dongle") => "AULA S75 Pro".into(),
        Some("F108Pro Dongle") => "AULA F108 Pro".into(),
        Some(p) => {
            let name = p.strip_suffix("Dongle").unwrap_or(p).trim();
            if name.is_empty() { p.to_string() } else { name.to_string() }
        }
    }
}

/// Device key shared by a dongle and the cable of the same keyboard.
pub fn key(vid: u16, pid: u16) -> String {
    format!("{vid:04x}:{pid:04x}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_listed_dongle_collection_matches() {
        assert!(dongle_for(0x05AC, 0x024F, 0xFF60, 0x61).is_some());
        assert!(dongle_for(0x05AC, 0x024F, 0xFF59, 0x61).is_none(), "other collection of the dongle");
        assert!(dongle_for(0xFEED, 0x6060, 0xFF60, 0x61).is_none(), "a QMK keyboard");
    }

    #[test]
    fn cable_needs_the_product_string() {
        assert!(cable_for(0x0C45, 0x800A, 0xFF13, Some("AULA-S75Pro")).is_some());
        assert!(cable_for(0x0C45, 0x800A, 0xFF13, Some("USB Keyboard")).is_none());
        assert!(cable_for(0x0C45, 0x800A, 0xFF13, None).is_none());
    }

    #[test]
    fn names_from_product_strings() {
        assert_eq!(dongle_name(Some("2.4G Dongle")), "AULA S75 Pro");
        assert_eq!(dongle_name(Some("F108Pro Dongle")), "AULA F108 Pro");
        assert_eq!(dongle_name(Some("AF82 Dongle")), "AF82");
        assert_eq!(dongle_name(Some("Dongle")), "Dongle");
        assert_eq!(dongle_name(None), "AULA S75 Pro");
    }

    #[test]
    fn cable_and_dongle_share_a_key() {
        let c = &CABLES[0];
        assert_eq!(key(c.dongle.0, c.dongle.1), key(DONGLES[0].vid, DONGLES[0].pid));
    }
}
