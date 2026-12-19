//! User settings, stored as TOML in `%APPDATA%\lowtide\config.toml`.
//! Every field has a default, so partial or older files load fine, and every
//! value is clamped to a sane range on load (all percentages are 0-100).

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::i18n::{t, Language, LanguageSetting};

pub const APP_DIR: &str = "lowtide";

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Anchor {
    TopLeft,
    Top,
    TopRight,
    Left,
    Center,
    Right,
    BottomLeft,
    Bottom,
    BottomRight,
}

impl Anchor {
    pub const ALL: [Anchor; 9] = [
        Anchor::TopLeft,
        Anchor::Top,
        Anchor::TopRight,
        Anchor::Left,
        Anchor::Center,
        Anchor::Right,
        Anchor::BottomLeft,
        Anchor::Bottom,
        Anchor::BottomRight,
    ];

    pub fn label(self) -> &'static str {
        let s = t();
        match self {
            Anchor::TopLeft => s.anchor_top_left,
            Anchor::Top => s.anchor_top,
            Anchor::TopRight => s.anchor_top_right,
            Anchor::Left => s.anchor_left,
            Anchor::Center => s.anchor_center,
            Anchor::Right => s.anchor_right,
            Anchor::BottomLeft => s.anchor_bottom_left,
            Anchor::Bottom => s.anchor_bottom,
            Anchor::BottomRight => s.anchor_bottom_right,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct TextStyle {
    pub font_family: String,
    pub size_pt: f32,
    /// 100 (thin) .. 900 (black); 400 regular, 700 bold.
    pub weight: u16,
    pub italic: bool,
    /// `#RRGGBB`
    pub text_color: String,
    /// 0-100 %
    pub text_opacity: u8,
    /// `#RRGGBB`
    pub background: String,
    /// 0-100 %; 0 means no background box.
    pub background_opacity: u8,
    /// Space between text and box edge, in DIPs.
    pub padding: u16,
    pub corner_radius: u16,
}

impl Default for TextStyle {
    fn default() -> Self {
        TextStyle {
            font_family: "Segoe UI".into(),
            size_pt: 20.0,
            weight: 600,
            italic: false,
            text_color: "#FFFFFF".into(),
            text_opacity: 100,
            background: "#B00020".into(),
            background_opacity: 80,
            padding: 12,
            corner_radius: 8,
        }
    }
}

impl TextStyle {
    fn sanitize(&mut self, fallback: &TextStyle) {
        if self.font_family.trim().is_empty() {
            self.font_family = fallback.font_family.clone();
        }
        if !self.size_pt.is_finite() {
            self.size_pt = fallback.size_pt;
        }
        self.size_pt = self.size_pt.clamp(6.0, 200.0);
        self.weight = self.weight.clamp(100, 900);
        if parse_color(&self.text_color).is_none() {
            self.text_color = fallback.text_color.clone();
        }
        if parse_color(&self.background).is_none() {
            self.background = fallback.background.clone();
        }
        self.text_opacity = self.text_opacity.min(100);
        self.background_opacity = self.background_opacity.min(100);
        self.padding = self.padding.min(200);
        self.corner_radius = self.corner_radius.min(200);
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct AlertConfig {
    /// Placeholders: `{device}`, `{percent}`, `{status}`. One line per low device.
    /// Empty means the default message of the current language.
    pub message: String,
    pub anchor: Anchor,
    /// Distance from the work-area edge, in DIPs.
    pub margin: i32,
    pub style: TextStyle,
    pub fade: FadeConfig,
}

/// Opt-in: the alert fades in as the charge drops. It appears at the alert
/// threshold with `start_opacity` and reaches `end_opacity` at `end_percent`;
/// in between the opacity is interpolated linearly. The fade scales the whole
/// overlay, on top of the text and background opacity of its style.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct FadeConfig {
    pub enabled: bool,
    /// 0-100 %, at the alert threshold.
    pub start_opacity: u8,
    /// 0-100 %, at least `start_opacity`.
    pub end_opacity: u8,
    /// Charge (0-100 %) at which `end_opacity` is reached; at most the threshold.
    pub end_percent: u8,
}

impl Default for FadeConfig {
    fn default() -> Self {
        FadeConfig { enabled: false, start_opacity: 20, end_opacity: 100, end_percent: 5 }
    }
}

impl FadeConfig {
    /// Overlay opacity (0-100 %) at `percent` charge for an alert that starts below `threshold`.
    pub fn opacity(&self, threshold: u8, percent: u8) -> u8 {
        if !self.enabled {
            return 100;
        }
        if percent <= self.end_percent {
            return self.end_opacity;
        }
        if percent >= threshold {
            return self.start_opacity;
        }
        // end_percent < percent < threshold, so the span is never zero.
        let progress = f32::from(threshold - percent) / f32::from(threshold - self.end_percent);
        let span = f32::from(self.end_opacity) - f32::from(self.start_opacity);
        (f32::from(self.start_opacity) + span * progress).round() as u8
    }

    /// Clamp to 0-100 and keep the direction: opacity rises while the charge falls.
    fn sanitize(&mut self, threshold: u8) {
        self.start_opacity = self.start_opacity.min(100);
        self.end_opacity = self.end_opacity.clamp(self.start_opacity, 100);
        self.end_percent = self.end_percent.min(threshold);
    }
}

impl AlertConfig {
    fn sanitize(&mut self, threshold: u8) {
        let defaults = AlertConfig::default();
        self.margin = self.margin.clamp(-2000, 2000);
        self.style.sanitize(&defaults.style);
        self.fade.sanitize(threshold);
        // A default message saved in any language means "default", so it
        // follows a later language change instead of sticking in one language.
        let msg = self.message.trim();
        if Language::ALL.iter().any(|l| l.strings().alert_default_message == msg) {
            self.message.clear();
        }
    }

    /// The template to use: the custom message, or the language's default.
    pub fn effective_message(&self) -> &str {
        if self.message.trim().is_empty() { t().alert_default_message } else { &self.message }
    }
}

impl Default for AlertConfig {
    fn default() -> Self {
        AlertConfig {
            message: String::new(),
            anchor: Anchor::BottomRight,
            margin: 24,
            style: TextStyle::default(),
            fade: FadeConfig::default(),
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct InfoConfig {
    pub anchor: Anchor,
    pub margin: i32,
    /// Extra shift `[x, y]` in DIPs, applied after anchoring.
    pub offset: [i32; 2],
    pub duration_ms: u32,
    pub style: TextStyle,
}

impl Default for InfoConfig {
    fn default() -> Self {
        InfoConfig {
            anchor: Anchor::Center,
            margin: 24,
            offset: [0, 0],
            duration_ms: 2500,
            style: TextStyle {
                size_pt: 16.0,
                weight: 400,
                background: "#202428".into(),
                background_opacity: 88,
                padding: 16,
                ..TextStyle::default()
            },
        }
    }
}

/// Settings of one device, stored under its key (`source:key` of its id).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct DeviceConfig {
    /// Name the device last reported, to label it while it is away.
    pub name: String,
    /// Shown instead of `name` when not empty.
    pub display_name: String,
    /// Off: no alert, and left out of the status popup and the tray, but its
    /// charge is still recorded for the statistics.
    pub enabled: bool,
    /// Show the alert below this charge (0-100 %).
    pub threshold_percent: u8,
    pub suppress_while_charging: bool,
    pub alert: AlertConfig,
}

impl Default for DeviceConfig {
    fn default() -> Self {
        Config::default().template()
    }
}

impl DeviceConfig {
    /// The name to show: the user's choice, else the device's own.
    pub fn label<'a>(&'a self, reported: &'a str) -> &'a str {
        let custom = self.display_name.trim();
        if custom.is_empty() { reported } else { custom }
    }

    fn sanitize(&mut self) {
        self.threshold_percent = self.threshold_percent.min(100);
        self.alert.sanitize(self.threshold_percent);
        self.display_name = self.display_name.trim().to_string();
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Config {
    pub language: LanguageSetting,
    /// For new devices: show the alert below this charge (0-100 %).
    pub threshold_percent: u8,
    /// For new devices.
    pub suppress_while_charging: bool,
    /// e.g. `Ctrl+Alt+Shift+B`; empty disables the hotkey.
    pub hotkey: String,
    pub poll_interval_s: u32,
    /// Look for a new release on GitHub once a day.
    pub check_for_updates: bool,
    /// For new devices.
    pub alert: AlertConfig,
    pub info: InfoConfig,
    /// Per device, by `source:key` of its id. A device gets a copy of the
    /// settings for new devices when it is first seen.
    pub devices: BTreeMap<String, DeviceConfig>,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            language: LanguageSetting::Auto,
            threshold_percent: 15,
            suppress_while_charging: true,
            hotkey: "Ctrl+Alt+Shift+B".into(),
            poll_interval_s: 60,
            check_for_updates: true,
            alert: AlertConfig::default(),
            info: InfoConfig::default(),
            devices: BTreeMap::new(),
        }
    }
}

impl Config {
    pub fn sanitize(mut self) -> Config {
        let defaults = Config::default();
        self.threshold_percent = self.threshold_percent.min(100);
        self.poll_interval_s = self.poll_interval_s.clamp(5, 3600);
        self.alert.sanitize(self.threshold_percent);
        self.info.margin = self.info.margin.clamp(-2000, 2000);
        self.info.offset = self.info.offset.map(|v| v.clamp(-4000, 4000));
        self.info.duration_ms = self.info.duration_ms.clamp(100, 60_000);
        self.info.style.sanitize(&defaults.info.style);
        for d in self.devices.values_mut() {
            d.sanitize();
        }
        self
    }

    /// The settings a newly seen device starts with.
    pub fn template(&self) -> DeviceConfig {
        DeviceConfig {
            name: String::new(),
            display_name: String::new(),
            enabled: true,
            threshold_percent: self.threshold_percent,
            suppress_while_charging: self.suppress_while_charging,
            alert: self.alert.clone(),
        }
    }

    pub fn set_template(&mut self, t: &DeviceConfig) {
        self.threshold_percent = t.threshold_percent;
        self.suppress_while_charging = t.suppress_while_charging;
        self.alert = t.alert.clone();
    }

    /// Settings of the device stored under `key`; the template if it has none yet.
    pub fn device(&self, key: &str) -> Cow<'_, DeviceConfig> {
        match self.devices.get(key) {
            Some(d) => Cow::Borrowed(d),
            None => Cow::Owned(self.template()),
        }
    }

    /// Note a device that is present: a new one gets the template, a known one
    /// its current name. Returns true if anything changed (worth saving).
    pub fn register(&mut self, key: &str, name: &str) -> bool {
        if let Some(d) = self.devices.get_mut(key) {
            if d.name == name {
                return false;
            }
            d.name = name.to_string();
            return true;
        }
        let d = DeviceConfig { name: name.to_string(), ..self.template() };
        self.devices.insert(key.to_string(), d);
        true
    }

    pub fn from_toml(text: &str) -> Result<Config, String> {
        toml::from_str::<Config>(text).map(Config::sanitize).map_err(|e| e.to_string())
    }

    pub fn to_toml(&self) -> String {
        toml::to_string_pretty(self).unwrap_or_default()
    }

    pub fn path() -> Option<PathBuf> {
        std::env::var_os("APPDATA").map(|d| PathBuf::from(d).join(APP_DIR).join("config.toml"))
    }

    /// Load the config, creating the file with defaults on first run.
    /// A broken file is left untouched (so edits are not lost) and defaults are used.
    pub fn load() -> (Config, Option<String>) {
        let Some(path) = Config::path() else {
            return (Config::default(), None);
        };
        match std::fs::read_to_string(&path) {
            Ok(text) => match Config::from_toml(&text) {
                Ok(cfg) => (cfg, None),
                Err(e) => (Config::default(), Some(format!("{}: {e}", path.display()))),
            },
            Err(_) => {
                let cfg = Config::default();
                let _ = cfg.save();
                (cfg, None)
            }
        }
    }

    /// Write atomically: temp file, then rename over the old one.
    pub fn save(&self) -> std::io::Result<()> {
        let path = Config::path().ok_or(std::io::ErrorKind::NotFound)?;
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = path.with_extension("toml.tmp");
        std::fs::write(&tmp, self.to_toml())?;
        std::fs::rename(&tmp, &path)
    }
}

/// `#RRGGBB` -> (r, g, b)
pub fn parse_color(s: &str) -> Option<(u8, u8, u8)> {
    let hex = s.trim().strip_prefix('#')?;
    if hex.len() != 6 || !hex.is_ascii() {
        return None;
    }
    let v = u32::from_str_radix(hex, 16).ok()?;
    Some(((v >> 16) as u8, (v >> 8) as u8, v as u8))
}

pub fn format_color((r, g, b): (u8, u8, u8)) -> String {
    format!("#{r:02X}{g:02X}{b:02X}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_round_trip() {
        let cfg = Config::default();
        assert_eq!(Config::from_toml(&cfg.to_toml()).unwrap(), cfg);
    }

    #[test]
    fn partial_file_falls_back_to_defaults() {
        let cfg = Config::from_toml("threshold_percent = 30\n[alert]\nanchor = \"top_left\"\n").unwrap();
        assert_eq!(cfg.threshold_percent, 30);
        assert_eq!(cfg.alert.anchor, Anchor::TopLeft);
        assert_eq!(cfg.alert.message, AlertConfig::default().message);
        assert_eq!(cfg.info, InfoConfig::default());
        assert!(cfg.check_for_updates);
    }

    #[test]
    fn a_file_from_before_per_device_settings_becomes_the_template() {
        let cfg = Config::from_toml("threshold_percent = 25\nsuppress_while_charging = false\n[alert]\nanchor = \"top\"\n").unwrap();
        assert!(cfg.devices.is_empty());
        let d = cfg.device("logitech-hidpp:unit:1234");
        assert_eq!((d.enabled, d.threshold_percent, d.suppress_while_charging), (true, 25, false));
        assert_eq!(d.alert.anchor, Anchor::Top);
    }

    #[test]
    fn new_devices_get_a_copy_of_the_template_and_keep_it() {
        let mut cfg = Config { threshold_percent: 20, ..Config::default() };
        assert!(cfg.register("rf-dongle:05ac:024f", "AULA S75 Pro"));
        assert!(!cfg.register("rf-dongle:05ac:024f", "AULA S75 Pro"), "nothing new");
        cfg.threshold_percent = 40;
        assert_eq!(cfg.device("rf-dongle:05ac:024f").threshold_percent, 20, "the template changed later");
        assert!(cfg.register("rf-dongle:05ac:024f", "S75"), "renamed by the device");
        assert_eq!(cfg.devices["rf-dongle:05ac:024f"].name, "S75");
    }

    #[test]
    fn device_settings_round_trip_and_are_sanitized() {
        let mut cfg = Config::default();
        cfg.register("bluetooth:6CFBED1009CE", "Jabra");
        let d = cfg.devices.get_mut("bluetooth:6CFBED1009CE").unwrap();
        d.enabled = false;
        d.display_name = "Headset".into();
        d.alert.anchor = Anchor::TopLeft;
        assert_eq!(Config::from_toml(&cfg.to_toml()).unwrap(), cfg);

        let text = "[devices.\"t:1\"]\nthreshold_percent = 180\ndisplay_name = \"  Desk  \"\n[devices.\"t:1\".alert]\nmessage = \"{device} battery low: {percent}%\"\n";
        let cfg = Config::from_toml(text).unwrap();
        let d = &cfg.devices["t:1"];
        assert_eq!((d.threshold_percent, d.display_name.as_str(), d.alert.message.as_str()), (100, "Desk", ""));
        assert!(d.enabled, "missing fields default to on");
        assert_eq!(d.label("reported"), "Desk");
    }

    #[test]
    fn update_checks_can_be_turned_off() {
        assert!(!Config::from_toml("check_for_updates = false").unwrap().check_for_updates);
    }

    #[test]
    fn percentages_are_clamped_to_0_100() {
        let cfg = Config::from_toml(
            "threshold_percent = 250\n[alert.style]\ntext_opacity = 180\nbackground_opacity = 101\n",
        )
        .unwrap();
        assert_eq!(cfg.threshold_percent, 100);
        assert_eq!(cfg.alert.style.text_opacity, 100);
        assert_eq!(cfg.alert.style.background_opacity, 100);
    }

    #[test]
    fn out_of_range_values_are_rejected_or_clamped() {
        // Negative percentages cannot even be represented: the file is rejected.
        assert!(Config::from_toml("threshold_percent = -5").is_err());
        let cfg = Config::from_toml("poll_interval_s = 0\n[info]\nduration_ms = 5\n").unwrap();
        assert_eq!(cfg.poll_interval_s, 5);
        assert_eq!(cfg.info.duration_ms, 100);
    }

    #[test]
    fn bad_colors_fall_back() {
        let cfg = Config::from_toml("[alert.style]\ntext_color = \"red\"\nbackground = \"#12345\"\n").unwrap();
        assert_eq!(cfg.alert.style.text_color, "#FFFFFF");
        assert_eq!(cfg.alert.style.background, "#B00020");
    }

    #[test]
    fn saved_default_message_follows_the_language() {
        let cfg = Config::from_toml("[alert]
message = \"{device} battery low: {percent}%\"
").unwrap();
        assert_eq!(cfg.alert.message, "");
        let custom = Config::from_toml("[alert]
message = \"Charge {device}!\"
").unwrap();
        assert_eq!(custom.alert.effective_message(), "Charge {device}!");
    }

    #[test]
    fn language_defaults_to_auto() {
        assert_eq!(Config::from_toml("").unwrap().language, LanguageSetting::Auto);
        assert_eq!(Config::from_toml("language = \"swabian\"").unwrap().language, LanguageSetting::Swabian);
    }

    fn fade(start_opacity: u8, end_opacity: u8, end_percent: u8) -> FadeConfig {
        FadeConfig { enabled: true, start_opacity, end_opacity, end_percent }
    }

    #[test]
    fn fade_is_off_by_default_and_then_fully_opaque() {
        let f = FadeConfig::default();
        assert!(!f.enabled);
        assert_eq!(f.opacity(15, 14), 100);
        assert_eq!(f.opacity(15, 0), 100);
    }

    #[test]
    fn fade_interpolates_linearly_between_threshold_and_end_charge() {
        let f = fade(20, 100, 5);
        assert_eq!(f.opacity(15, 15), 20);
        assert_eq!(f.opacity(15, 14), 28);
        assert_eq!(f.opacity(15, 10), 60);
        assert_eq!(f.opacity(15, 6), 92);
        assert_eq!(f.opacity(15, 5), 100);
    }

    #[test]
    fn fade_holds_its_ends_outside_the_range() {
        let f = fade(30, 90, 5);
        // Hysteresis keeps the alert up to 2 points above the threshold.
        assert_eq!(f.opacity(15, 16), 30);
        assert_eq!(f.opacity(15, 2), 90);
        assert_eq!(f.opacity(15, 0), 90);
    }

    #[test]
    fn fade_with_no_charge_span_jumps_to_the_end_opacity() {
        let f = fade(20, 80, 15);
        assert_eq!(f.opacity(15, 15), 80);
        assert_eq!(f.opacity(15, 14), 80);
        assert_eq!(fade(20, 80, 0).opacity(0, 0), 80);
    }

    #[test]
    fn fade_is_sanitized_to_rising_opacity_and_falling_charge() {
        let cfg = Config::from_toml(
            "threshold_percent = 15
[alert.fade]
enabled = true
start_opacity = 120
end_opacity = 50
end_percent = 40
",
        )
        .unwrap();
        assert_eq!(cfg.alert.fade, fade(100, 100, 15));
        let cfg = Config::from_toml("[alert.fade]
start_opacity = 60
end_opacity = 40
").unwrap();
        assert_eq!((cfg.alert.fade.start_opacity, cfg.alert.fade.end_opacity), (60, 60));
    }

    #[test]
    fn color_parsing() {
        assert_eq!(parse_color("#B00020"), Some((0xB0, 0x00, 0x20)));
        assert_eq!(parse_color(" #ffffff "), Some((255, 255, 255)));
        assert_eq!(parse_color("B00020"), None);
        assert_eq!(format_color((0xB0, 0, 0x20)), "#B00020");
    }
}
