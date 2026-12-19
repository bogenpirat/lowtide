//! The UI thread: a hidden top-level window that receives snapshots from the
//! monitor, tray and hotkey input, device and display changes, and drives the
//! two overlays. It also schedules update checks; the network work itself runs
//! on short-lived worker threads (see [`crate::update`]).
//!
//! The two overlays are independent windows. The alert's visibility depends
//! only on battery state; the info popup only on the hotkey and its timer.
//! Neither one ever hides or replaces the other.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use windows::core::{w, Result, HSTRING, PCWSTR};
use windows::Win32::Devices::HumanInterfaceDevice::HidD_GetHidGuid;
use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Direct2D::{D2D1CreateFactory, ID2D1Factory, D2D1_FACTORY_TYPE_SINGLE_THREADED};
use windows::Win32::Graphics::DirectWrite::{DWriteCreateFactory, IDWriteFactory, DWRITE_FACTORY_TYPE_SHARED};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey, UnregisterHotKey};
use windows::Win32::UI::Shell::{NINF_KEY, NIN_SELECT};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
    DispatchMessageW, GetMessageW, KillTimer, PostMessageW, PostQuitMessage, RegisterClassW,
    RegisterDeviceNotificationW, RegisterWindowMessageW, SetForegroundWindow, SetTimer,
    TrackPopupMenuEx, TranslateMessage, UnregisterDeviceNotification, DBT_DEVICEARRIVAL,
    DBT_DEVICEREMOVECOMPLETE, DBT_DEVTYP_DEVICEINTERFACE, DEVICE_NOTIFY_WINDOW_HANDLE,
    DEV_BROADCAST_DEVICEINTERFACE_W, HDEVNOTIFY, MF_CHECKED, MF_GRAYED, MF_SEPARATOR, MF_STRING, MSG,
    TPM_BOTTOMALIGN, TPM_RETURNCMD, TPM_RIGHTBUTTON, WM_APP, WM_CLOSE, WM_CONTEXTMENU, WM_DESTROY,
    WM_DEVICECHANGE, WM_DISPLAYCHANGE, WM_DPICHANGED, WM_HOTKEY, WM_NULL, WM_SETTINGCHANGE,
    WM_TIMER, WNDCLASSW, WS_EX_TOOLWINDOW, WS_POPUP,
};

use windows::Win32::UI::Controls::{
    InitCommonControlsEx, ICC_HOTKEY_CLASS, ICC_LISTVIEW_CLASSES, ICC_STANDARD_CLASSES, ICC_TAB_CLASSES, ICC_UPDOWN_CLASS,
    INITCOMMONCONTROLSEX,
};

use super::overlay::{self, Overlay, Placement};
use super::settings;
use super::statistics;
use super::tray::{IconState, Tray};
use crate::alert::{alert_opacity, alert_text, apply_names, enabled, info_text, AlertState};
use crate::autostart;
use crate::config::{AlertConfig, Anchor, Config};
use crate::history::{device_key, History};
use crate::hotkey::Hotkey;
use crate::i18n::{self, fill, t};
use crate::model::{BatteryInfo, ChargeState, Connection, DeviceId, DeviceState, Snapshot};
use crate::monitor::{Command, Monitor};
use crate::sources::{self, BatterySource};
use crate::update::{self, Release};

pub const MAIN_CLASS: PCWSTR = w!("LowtideMain");
/// Monitor -> UI: a new snapshot is in the shared slot.
const WM_APP_SNAPSHOT: u32 = WM_APP + 1;
const WM_APP_TRAY: u32 = WM_APP + 2;
/// Sent by a second instance: show the status popup instead of starting again.
pub const WM_APP_SHOW_INFO: u32 = WM_APP + 3;
/// Sent by `lowtide --settings` (or posted to ourselves at startup): open the settings dialog.
pub const WM_APP_OPEN_SETTINGS: u32 = WM_APP + 4;
/// Sent by `lowtide --statistics` (or posted to ourselves at startup): open the statistics window.
pub const WM_APP_OPEN_STATISTICS: u32 = WM_APP + 5;
/// Statistics window -> app: recompute its numbers (they age even without new readings).
const WM_APP_REFRESH_STATISTICS: u32 = WM_APP + 6;
/// Update worker -> UI: a check or install finished; the outcome is in the update slot.
const WM_APP_UPDATE_DONE: u32 = WM_APP + 7;

/// Keyboard activation of the tray icon (not exported by the windows crate).
const NIN_KEYSELECT: u32 = NIN_SELECT | NINF_KEY;
const HOTKEY_ID: i32 = 1;
const TIMER_INFO: usize = 1;
const TIMER_RESCAN: usize = 2;
const TIMER_UPDATE: usize = 3;
/// The first automatic update check waits this long after start, so the network
/// is up when Lowtide starts with Windows.
const FIRST_UPDATE_CHECK: Duration = Duration::from_secs(60);
/// Plug events come in bursts (one per HID collection); rescan once after they settle.
const RESCAN_DEBOUNCE_MS: u32 = 1500;

const MENU_STATUS: usize = 1;
const MENU_REFRESH: usize = 2;
const MENU_SETTINGS: usize = 3;
const MENU_QUIT: usize = 4;
const MENU_MUTE: usize = 5;
const MENU_STATISTICS: usize = 6;
const MENU_CHECK_UPDATE: usize = 7;
const MENU_UPDATE: usize = 8;

pub struct Options {
    /// `--simulate`: one fake device per charge level instead of real hardware.
    pub simulate: Option<Vec<u8>>,
    pub open_settings: bool,
    pub open_statistics: bool,
    /// Started by an update (`--after-update`).
    pub updated: bool,
}

enum UpdateJob {
    Check { manual: bool },
    Install(Release),
}

enum UpdateOutcome {
    Checked { manual: bool, result: std::result::Result<Option<Release>, String> },
    Installed(std::result::Result<(), String>),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum UpdateBusy {
    Idle,
    Checking,
    Installing,
}

struct Updates {
    /// The newest release above our version, from the last successful check.
    available: Option<Release>,
    busy: UpdateBusy,
    /// Worker -> UI hand-over, like the snapshot slot.
    slot: Arc<Mutex<Option<UpdateOutcome>>>,
    /// Off for `--simulate`, which may run beside the real instance.
    automatic: bool,
}

/// What the tray menu shows; gathered before the menu's modal loop starts.
struct MenuState {
    /// None when nothing is low (greyed out), otherwise whether it is checked.
    mute: Option<bool>,
    /// Tag of an available update.
    update: Option<String>,
    update_busy: UpdateBusy,
}

/// One alert overlay to show: a low device with its own settings.
struct AlertBox {
    id: DeviceId,
    text: String,
    alert: AlertConfig,
    opacity: u8,
}

struct App {
    hwnd: HWND,
    config: Config,
    d2d: ID2D1Factory,
    dwrite: IDWriteFactory,
    /// One overlay per device in alert; boxes at the same corner are stacked.
    alerts: BTreeMap<DeviceId, Overlay>,
    info: Overlay,
    /// Off for `--simulate`: simulated devices must not be added to the saved settings.
    persist_devices: bool,
    alert_state: AlertState,
    shared: Arc<Mutex<Snapshot>>,
    snapshot: Snapshot,
    monitor: Monitor,
    tray: Tray,
    hotkey_registered: bool,
    taskbar_created: u32,
    devnotify: Option<HDEVNOTIFY>,
    history: History,
    /// A failed history write is reported once, not on every snapshot.
    history_error_shown: bool,
    updates: Updates,
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

/// Run `f` on the app unless it is already borrowed further up the stack
/// (modal loops such as menus and dialogs dispatch messages re-entrantly).
fn with_app<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    APP.with(|cell| cell.try_borrow_mut().ok().and_then(|mut app| app.as_mut().map(f)))
}

/// HWND is a raw pointer and not `Send`; the monitor only needs it to post messages.
#[derive(Clone, Copy)]
struct PostTarget(usize);

impl PostTarget {
    fn post(self, msg: u32) {
        unsafe {
            let _ = PostMessageW(Some(HWND(self.0 as *mut _)), msg, WPARAM(0), LPARAM(0));
        }
    }
}

pub fn run(opts: Options) -> Result<()> {
    unsafe {
        let icc = INITCOMMONCONTROLSEX {
            dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_STANDARD_CLASSES | ICC_HOTKEY_CLASS | ICC_UPDOWN_CLASS | ICC_LISTVIEW_CLASSES | ICC_TAB_CLASSES,
        };
        let _ = InitCommonControlsEx(&icc);
        let instance = GetModuleHandleW(None)?;
        let wc = WNDCLASSW {
            lpfnWndProc: Some(main_wndproc),
            hInstance: instance.into(),
            lpszClassName: MAIN_CLASS,
            ..Default::default()
        };
        RegisterClassW(&wc);
        overlay::register_class()?;

        // A real (never shown) top-level window: message-only windows miss the
        // broadcasts we need (display changes, theme changes, TaskbarCreated).
        let hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW,
            MAIN_CLASS,
            w!("Lowtide"),
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(instance.into()),
            None,
        )?;

        let d2d: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
        let dwrite: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
        let (config, config_error) = Config::load();
        i18n::set_language(config.language.resolve());

        let shared = Arc::new(Mutex::new(Snapshot::default()));
        let sources: Vec<Box<dyn BatterySource>> = match &opts.simulate {
            Some(levels) => vec![Box::new(sources::simulated::Simulated::new(levels))],
            None => sources::all(),
        };
        let target = PostTarget(hwnd.0 as usize);
        let slot = shared.clone();
        let monitor = Monitor::spawn(sources, Duration::from_secs(config.poll_interval_s.into()), move |snap| {
            *slot.lock().unwrap() = snap;
            target.post(WM_APP_SNAPSHOT);
        });

        let mut tray = Tray::new(hwnd, WM_APP_TRAY);
        tray.set(IconState::Unknown, t().tray_scanning, true);

        let mut app = App {
            hwnd,
            alerts: BTreeMap::new(),
            info: Overlay::new(d2d.clone(), dwrite.clone())?,
            d2d,
            dwrite,
            persist_devices: opts.simulate.is_none(),
            config,
            alert_state: AlertState::default(),
            shared,
            snapshot: Snapshot::default(),
            monitor,
            tray,
            hotkey_registered: false,
            taskbar_created: RegisterWindowMessageW(w!("TaskbarCreated")),
            devnotify: register_hid_arrival(hwnd),
            // A simulated device must not end up in the real history.
            history: if opts.simulate.is_some() { History::in_memory() } else { History::load() },
            history_error_shown: false,
            updates: Updates {
                available: None,
                busy: UpdateBusy::Idle,
                slot: Arc::new(Mutex::new(None)),
                automatic: opts.simulate.is_none(),
            },
        };
        if opts.updated {
            app.tray.inform(t().notify_updated, &fill!(t().notify_updated_text, version = update::VERSION));
        }
        app.schedule_update_check(None);
        if let Some(e) = config_error {
            app.tray.notify(t().notify_config_error, &e);
        }
        if let Err(e) = app.register_hotkey() {
            app.tray.notify(t().notify_hotkey_unavailable, &e);
        }
        APP.with(|cell| *cell.borrow_mut() = Some(app));
        if opts.open_settings {
            let _ = PostMessageW(Some(hwnd), WM_APP_OPEN_SETTINGS, WPARAM(0), LPARAM(0));
        }
        if opts.open_statistics {
            let _ = PostMessageW(Some(hwnd), WM_APP_OPEN_STATISTICS, WPARAM(0), LPARAM(0));
        }

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).into() {
            if statistics::is_dialog_message(&msg) {
                continue;
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        // Dropping the app stops the monitor thread and removes the tray icon.
        APP.with(|cell| cell.borrow_mut().take());
    }
    Ok(())
}

/// The alert of one low device, with that device's settings in `cfg`.
fn alert_box(cfg: &Config, d: &DeviceState) -> AlertBox {
    let dc = cfg.device(&device_key(&d.id));
    AlertBox {
        id: d.id.clone(),
        text: alert_text(dc.alert.effective_message(), d),
        alert: dc.alert.clone(),
        opacity: alert_opacity(&dc, d),
    }
}

fn register_hid_arrival(hwnd: HWND) -> Option<HDEVNOTIFY> {
    unsafe {
        let filter = DEV_BROADCAST_DEVICEINTERFACE_W {
            dbcc_size: size_of::<DEV_BROADCAST_DEVICEINTERFACE_W>() as u32,
            dbcc_devicetype: DBT_DEVTYP_DEVICEINTERFACE.0,
            dbcc_classguid: HidD_GetHidGuid(),
            ..Default::default()
        };
        RegisterDeviceNotificationW(
            HANDLE(hwnd.0),
            (&filter as *const DEV_BROADCAST_DEVICEINTERFACE_W).cast(),
            DEVICE_NOTIFY_WINDOW_HANDLE,
        )
        .ok()
    }
}

impl App {
    fn register_hotkey(&mut self) -> std::result::Result<(), String> {
        unsafe {
            if self.hotkey_registered {
                let _ = UnregisterHotKey(Some(self.hwnd), HOTKEY_ID);
                self.hotkey_registered = false;
            }
            let Some(hk) = Hotkey::parse(&self.config.hotkey)? else { return Ok(()) };
            RegisterHotKey(Some(self.hwnd), HOTKEY_ID, hk.modifiers(), u32::from(hk.vk))
                .map_err(|_| fill!(t().hotkey_in_use, hotkey = hk))?;
            self.hotkey_registered = true;
        }
        Ok(())
    }

    fn on_snapshot(&mut self) {
        let mut snap = self.shared.lock().unwrap().clone();
        let mut new_devices = false;
        for d in &snap.devices {
            new_devices |= self.config.register(&device_key(&d.id), &d.name);
        }
        if new_devices
            && self.persist_devices
            && let Err(e) = self.config.save()
        {
            self.tray.notify(t().notify_config_error, &e.to_string());
        }
        apply_names(&mut snap, &self.config);
        self.snapshot = snap;
        // Every device is recorded, switched off or not.
        self.record_history();
        self.update_alert();
        self.update_tray();
        if self.info.is_visible() {
            self.render_info();
        }
        self.refresh_statistics();
    }

    fn record_history(&mut self) {
        match self.history.record(&self.snapshot, SystemTime::now()) {
            Ok(()) => self.history_error_shown = false,
            Err(e) if !self.history_error_shown => {
                self.history_error_shown = true;
                self.tray.notify(t().notify_history_failed, &e.to_string());
            }
            Err(_) => {}
        }
    }

    fn statistics_input(&self) -> statistics::Input {
        statistics::Input::build(self.history.samples(), &self.snapshot, &self.config)
    }

    fn open_statistics(&mut self) {
        if let Err(e) = statistics::open(self.hwnd, WM_APP_REFRESH_STATISTICS, self.statistics_input()) {
            self.tray.notify(t().stats_title, &e);
        }
    }

    /// New numbers for the statistics window, if it is open.
    fn refresh_statistics(&mut self) {
        if statistics::is_open() {
            statistics::update(self.statistics_input());
        }
    }

    fn update_alert(&mut self) {
        let low = self.alert_state.update(&self.snapshot, &self.config);
        let boxes = low.into_iter().map(|d| alert_box(&self.config, d)).collect();
        self.show_alerts(boxes);
    }

    /// Show exactly these alerts, each in its own overlay; boxes anchored at
    /// the same corner are stacked instead of covering each other.
    fn show_alerts(&mut self, boxes: Vec<AlertBox>) {
        self.alerts.retain(|id, _| boxes.iter().any(|b| &b.id == id));
        let screen = overlay::primary_screen();
        for anchor in Anchor::ALL {
            let group: Vec<&AlertBox> = boxes.iter().filter(|b| b.alert.anchor == anchor).collect();
            if group.is_empty() {
                continue;
            }
            let mut items = Vec::new();
            for b in &group {
                if !self.alerts.contains_key(&b.id) {
                    match Overlay::new(self.d2d.clone(), self.dwrite.clone()) {
                        Ok(o) => {
                            self.alerts.insert(b.id.clone(), o);
                        }
                        Err(_) => continue,
                    }
                }
                let size = self.alerts[&b.id].measure(&b.text, &b.alert.style).unwrap_or((1, 1));
                items.push((b, (size, screen.px(b.alert.margin))));
            }
            let sizes: Vec<_> = items.iter().map(|(_, item)| *item).collect();
            let positions = overlay::stack(anchor, screen.work, &sizes, screen.px(overlay::STACK_GAP));
            for ((b, _), at) in items.into_iter().zip(positions) {
                let placement = Placement { anchor, margin: b.alert.margin, offset: [0, 0] };
                if let Some(o) = self.alerts.get_mut(&b.id) {
                    let _ = o.show_at(&b.text, &b.alert.style, &placement, b.opacity, at);
                }
            }
        }
        if !boxes.is_empty() && self.info.is_visible() {
            // A changed alert must not cover the popup the user just asked for.
            self.info.raise();
        }
    }

    /// Tray "mute": silence the current alert until the device is charged back up,
    /// or bring a muted alert back. Not saved anywhere, so a restart starts unmuted.
    fn toggle_mute(&mut self) {
        if self.alert_state.is_muted() {
            self.alert_state.unmute();
        } else {
            self.alert_state.mute();
        }
        self.update_alert();
        self.update_tray();
    }

    /// Menu state of the mute entry: None when nothing is low (greyed out),
    /// otherwise whether it is checked.
    fn mute_menu_state(&self) -> Option<bool> {
        self.alert_state.any_alerting().then(|| self.alert_state.is_muted())
    }

    fn update_tray(&mut self) {
        // Muting hides the overlay, not the fact that a battery is low.
        let alerting = self.alert_state.any_alerting();
        let shown = enabled(&self.snapshot, &self.config);
        let lowest = shown
            .devices
            .iter()
            .filter_map(|d| d.battery.as_ref().map(|b| (d, b)))
            .min_by_key(|(_, b)| b.percent);
        let state = match lowest {
            None => IconState::Unknown,
            Some((_, b)) if alerting => IconState::Alert(b.percent),
            Some((_, b)) if b.charge.is_charging() => IconState::Charging(b.percent),
            Some((_, b)) => IconState::Normal(b.percent),
        };
        let s = t();
        let header = if shown.devices.is_empty() {
            s.tray_no_devices
        } else if self.alert_state.is_muted() {
            s.tray_muted
        } else {
            "Lowtide"
        };
        let mut tip = String::from(header);
        // Right below the header, so a long device list cannot cut it off.
        if let Some(r) = &self.updates.available {
            let line = if self.updates.busy == UpdateBusy::Installing { s.tray_updating } else { s.tray_update_available };
            tip.push('\n');
            tip.push_str(&fill!(line, version = r.tag));
        }
        self.tray.set_update_available(self.updates.available.is_some());
        for d in &shown.devices {
            tip.push('\n');
            match &d.battery {
                Some(b) => tip.push_str(&fill!(s.tray_device, device = d.name, percent = b.percent, status = b.charge.label())),
                None => tip.push_str(&format!("{}: {}", d.name, s.info_no_battery)),
            }
            if d.stale {
                tip.push_str(s.tray_not_responding);
            }
        }
        self.tray.set(state, &tip, false);
    }

    fn render_info(&mut self) {
        let text = info_text(&enabled(&self.snapshot, &self.config), SystemTime::now());
        let i = &self.config.info;
        let placement = Placement { anchor: i.anchor, margin: i.margin, offset: i.offset };
        let _ = self.info.show(&text, &i.style, &placement, 100);
    }

    /// Hotkey or tray click: show the popup now, restart its timer, and ask for
    /// fresh readings (the popup updates in place when they arrive).
    fn show_info(&mut self) {
        self.render_info();
        unsafe {
            SetTimer(Some(self.hwnd), TIMER_INFO, self.config.info.duration_ms, None);
        }
        self.monitor.send(Command::RefreshNow);
    }

    /// Settings dialog "Preview": both overlays with unsaved settings and sample data.
    fn preview(&mut self, cfg: &Config) {
        // Every switched-on device that is here, just below its own threshold,
        // so the stacking shows too; a sample device when there is none.
        let mut devices: Vec<DeviceState> = self
            .snapshot
            .devices
            .iter()
            .filter_map(|d| {
                let key = device_key(&d.id);
                let dc = cfg.device(&key);
                dc.enabled.then(|| DeviceState {
                    name: cfg.devices.get(&key).map_or(d.name.clone(), |c| c.label(&c.name).to_string()),
                    battery: Some(BatteryInfo::new(dc.threshold_percent.saturating_sub(1), ChargeState::Discharging)),
                    stale: false,
                    ..d.clone()
                })
            })
            .collect();
        if devices.is_empty() {
            devices.push(DeviceState {
                id: DeviceId { source: "preview", key: "1".into() },
                name: t().sample_device.into(),
                kind: Some("mouse".into()),
                connection: Connection::Receiver { receiver_pid: 0xC539, slot: 1 },
                battery: Some(BatteryInfo::new(cfg.threshold_percent.saturating_sub(1), ChargeState::Discharging)),
                last_update: Some(SystemTime::now()),
                stale: false,
                details: vec![],
            });
        }
        let boxes = devices.iter().map(|d| alert_box(cfg, d)).collect();
        self.show_alerts(boxes);

        let snap = if self.snapshot.devices.is_empty() { Snapshot { devices } } else { enabled(&self.snapshot, cfg) };
        let i = &cfg.info;
        let placement = Placement { anchor: i.anchor, margin: i.margin, offset: i.offset };
        let _ = self.info.show(&info_text(&snap, SystemTime::now()), &i.style, &placement, 100);
        unsafe {
            SetTimer(Some(self.hwnd), TIMER_INFO, i.duration_ms, None);
        }
    }

    /// Back from a preview to what the real battery state says.
    fn end_preview(&mut self) {
        self.update_alert();
    }

    /// Activate and save new settings. On a hotkey conflict nothing changes.
    fn apply_config(&mut self, mut new: Config, start_with_windows: bool) -> std::result::Result<(), String> {
        // Devices that showed up while the dialog was open are not in its copy.
        // Only devices that are away can be removed there, so a connected one
        // missing from it is new, not removed.
        for d in &self.snapshot.devices {
            let key = device_key(&d.id);
            if let Some(dc) = self.config.devices.get(&key) {
                new.devices.entry(key).or_insert_with(|| dc.clone());
            }
        }
        let old = std::mem::replace(&mut self.config, new);
        i18n::set_language(self.config.language.resolve());
        if let Err(e) = self.register_hotkey() {
            self.config = old;
            i18n::set_language(self.config.language.resolve());
            let _ = self.register_hotkey();
            return Err(e);
        }
        if start_with_windows != autostart::is_enabled() {
            autostart::set(start_with_windows)
                .map_err(|e| fill!(t().autostart_failed, error = e.message()))?;
        }
        self.config.save().map_err(|e| fill!(t().save_failed, error = e))?;
        if old.check_for_updates != self.config.check_for_updates {
            self.schedule_update_check(None);
        }
        if old.poll_interval_s != self.config.poll_interval_s {
            self.monitor
                .send(Command::SetPollInterval(Duration::from_secs(self.config.poll_interval_s.into())));
        }
        // Names, thresholds, switched-off devices and the language show up
        // everywhere: rebuild from the last readings.
        self.on_snapshot();
        Ok(())
    }

    fn relayout(&mut self) {
        // Positions depend on the work area and DPI: lay the stacks out again.
        self.alerts.clear();
        self.update_alert();
        self.info.relayout();
        if self.info.is_visible() {
            self.info.raise();
        }
        self.tray.redraw();
    }

    fn on_timer(&mut self, id: usize) {
        unsafe {
            let _ = KillTimer(Some(self.hwnd), id);
        }
        match id {
            TIMER_INFO => self.info.hide(),
            TIMER_RESCAN => self.monitor.send(Command::Rescan),
            TIMER_UPDATE => {
                if self.updates.busy == UpdateBusy::Idle {
                    self.start_update_job(UpdateJob::Check { manual: false });
                } else {
                    // A manual check or an install is running; look again later.
                    self.schedule_update_check(Some(update::RETRY_INTERVAL));
                }
            }
            _ => {}
        }
    }

    fn menu_state(&self) -> MenuState {
        MenuState {
            mute: self.mute_menu_state(),
            update: self.updates.available.as_ref().map(|r| r.tag.clone()),
            update_busy: self.updates.busy,
        }
    }

    // ---- updates ------------------------------------------------------------------------

    /// Arm the automatic check `delay` from now; with None, whenever the next
    /// daily check is due, but not before [`FIRST_UPDATE_CHECK`]. Turned off in
    /// the settings, no automatic check runs (manual ones still do).
    fn schedule_update_check(&mut self, delay: Option<Duration>) {
        unsafe {
            if !(self.config.check_for_updates && self.updates.automatic) {
                let _ = KillTimer(Some(self.hwnd), TIMER_UPDATE);
                return;
            }
            let delay = delay.unwrap_or_else(|| {
                update::next_check_delay(update::last_check(), SystemTime::now()).max(FIRST_UPDATE_CHECK)
            });
            let ms = u32::try_from(delay.as_millis()).unwrap_or(u32::MAX);
            SetTimer(Some(self.hwnd), TIMER_UPDATE, ms, None);
        }
    }

    /// Tray "Check for updates".
    fn check_for_updates_now(&mut self) {
        if self.updates.busy == UpdateBusy::Idle {
            self.start_update_job(UpdateJob::Check { manual: true });
        }
    }

    /// Tray "Update to vX".
    fn install_update(&mut self) {
        if self.updates.busy != UpdateBusy::Idle {
            return;
        }
        if let Some(release) = self.updates.available.clone() {
            self.start_update_job(UpdateJob::Install(release));
        }
    }

    fn start_update_job(&mut self, job: UpdateJob) {
        self.updates.busy = match job {
            UpdateJob::Check { .. } => UpdateBusy::Checking,
            UpdateJob::Install(_) => UpdateBusy::Installing,
        };
        self.update_tray();
        let slot = self.updates.slot.clone();
        let target = PostTarget(self.hwnd.0 as usize);
        let spawned = std::thread::Builder::new().name("lowtide-update".into()).spawn(move || {
            let outcome = match job {
                UpdateJob::Check { manual } => UpdateOutcome::Checked { manual, result: update::check() },
                UpdateJob::Install(release) => UpdateOutcome::Installed(update::download_and_install(&release)),
            };
            *slot.lock().unwrap() = Some(outcome);
            target.post(WM_APP_UPDATE_DONE);
        });
        if let Err(e) = spawned {
            self.updates.busy = UpdateBusy::Idle;
            self.update_tray();
            self.tray.notify(t().notify_update_failed, &e.to_string());
        }
    }

    fn on_update_done(&mut self) {
        let Some(outcome) = self.updates.slot.lock().unwrap().take() else { return };
        self.updates.busy = UpdateBusy::Idle;
        let s = t();
        match outcome {
            UpdateOutcome::Checked { manual, result: Ok(found) } => {
                let _ = update::record_check(SystemTime::now());
                self.schedule_update_check(Some(update::CHECK_INTERVAL));
                if manual {
                    match &found {
                        Some(r) => self.tray.inform(
                            &fill!(s.notify_update_available, version = r.tag),
                            &fill!(s.notify_update_hint, version = r.tag),
                        ),
                        None => self.tray.inform(s.notify_up_to_date, &fill!(s.notify_up_to_date_text, version = update::VERSION)),
                    }
                }
                self.updates.available = found;
            }
            UpdateOutcome::Checked { manual, result: Err(e) } => {
                if manual {
                    self.tray.notify(s.notify_update_check_failed, &e);
                } else {
                    self.schedule_update_check(Some(update::RETRY_INTERVAL));
                }
            }
            UpdateOutcome::Installed(Ok(())) => {
                // The new exe is starting and waits for us to exit; the normal
                // shutdown removes the tray icon and stops the monitor.
                unsafe {
                    let _ = PostMessageW(Some(self.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
                }
            }
            UpdateOutcome::Installed(Err(e)) => self.tray.notify(s.notify_update_failed, &e),
        }
        self.update_tray();
    }
}

impl Drop for App {
    fn drop(&mut self) {
        unsafe {
            if self.hotkey_registered {
                let _ = UnregisterHotKey(Some(self.hwnd), HOTKEY_ID);
            }
            if let Some(n) = self.devnotify.take() {
                let _ = UnregisterDeviceNotification(n);
            }
        }
    }
}

fn show_tray_menu(hwnd: HWND, at: POINT, state: &MenuState) -> usize {
    unsafe {
        let Ok(menu) = CreatePopupMenu() else { return 0 };
        let s = t();
        let _ = AppendMenuW(menu, MF_STRING, MENU_STATUS, &HSTRING::from(s.menu_status));
        let _ = AppendMenuW(menu, MF_STRING, MENU_REFRESH, &HSTRING::from(s.menu_refresh));
        let mute_flags = match state.mute {
            None => MF_STRING | MF_GRAYED,
            Some(true) => MF_STRING | MF_CHECKED,
            Some(false) => MF_STRING,
        };
        let _ = AppendMenuW(menu, mute_flags, MENU_MUTE, &HSTRING::from(s.menu_mute));
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        // Both update entries are always there, side by side: one only asks
        // GitHub, the other installs what a check found.
        let enabled = |on: bool| if on { MF_STRING } else { MF_STRING | MF_GRAYED };
        let checkable = state.update_busy == UpdateBusy::Idle;
        let _ = AppendMenuW(menu, enabled(checkable), MENU_CHECK_UPDATE, &HSTRING::from(s.menu_check_update));
        let (label, installable) = update_entry(state);
        let _ = AppendMenuW(menu, enabled(installable), MENU_UPDATE, &HSTRING::from(label));
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        let _ = AppendMenuW(menu, MF_STRING, MENU_STATISTICS, &HSTRING::from(s.menu_statistics));
        let _ = AppendMenuW(menu, MF_STRING, MENU_SETTINGS, &HSTRING::from(s.menu_settings));
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        // Quitting halfway through swapping the exe could leave no exe behind.
        let quit_flags = if state.update_busy == UpdateBusy::Installing { MF_STRING | MF_GRAYED } else { MF_STRING };
        let _ = AppendMenuW(menu, quit_flags, MENU_QUIT, &HSTRING::from(s.menu_quit));
        // Required so the menu closes when the user clicks elsewhere.
        let _ = SetForegroundWindow(hwnd);
        let cmd = TrackPopupMenuEx(
            menu,
            (TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_BOTTOMALIGN).0,
            at.x,
            at.y,
            hwnd,
            None,
        );
        let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(menu);
        cmd.0 as usize
    }
}

/// Label of the "Update" entry and whether it can be clicked: greyed out until a
/// check has found a newer release, and while a check or install is running.
fn update_entry(state: &MenuState) -> (String, bool) {
    let s = t();
    match &state.update {
        Some(tag) => (fill!(s.menu_update, version = tag), state.update_busy == UpdateBusy::Idle),
        None => (s.menu_update_none.to_string(), false),
    }
}

fn run_menu_command(hwnd: HWND, cmd: usize) {
    match cmd {
        MENU_STATUS => {
            with_app(|a| a.show_info());
        }
        MENU_REFRESH => {
            with_app(|a| a.monitor.send(Command::RefreshNow));
        }
        MENU_MUTE => {
            with_app(|a| a.toggle_mute());
        }
        MENU_STATISTICS => {
            with_app(|a| a.open_statistics());
        }
        MENU_CHECK_UPDATE => {
            with_app(|a| a.check_for_updates_now());
        }
        MENU_UPDATE => {
            with_app(|a| a.install_update());
        }
        MENU_SETTINGS => open_settings(hwnd),
        MENU_QUIT => unsafe {
            let _ = DestroyWindow(hwnd);
        },
        _ => {}
    }
}

/// The dialog runs its own modal loop, so no app borrow may be held across it;
/// each hook borrows the app only for its own duration.
fn open_settings(hwnd: HWND) {
    let Some((cfg, present)) =
        with_app(|a| (a.config.clone(), a.snapshot.devices.iter().map(|d| device_key(&d.id)).collect::<Vec<_>>()))
    else {
        return;
    };
    let preview = |c: &Config| {
        with_app(|a| a.preview(c));
    };
    let end_preview = || {
        with_app(|a| a.end_preview());
    };
    let apply = |c: &Config, autostart: bool| {
        with_app(|a| a.apply_config(c.clone(), autostart)).unwrap_or_else(|| Err(t().app_busy.into()))
    };
    settings::show(hwnd, cfg, &present, settings::Hooks { preview: &preview, end_preview: &end_preview, apply: &apply });
}

extern "system" fn main_wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let handled = match msg {
        WM_APP_SNAPSHOT => with_app(|a| a.on_snapshot()).is_some(),
        WM_APP_SHOW_INFO | WM_HOTKEY => with_app(|a| a.show_info()).is_some(),
        WM_APP_OPEN_SETTINGS => {
            open_settings(hwnd);
            true
        }
        WM_APP_OPEN_STATISTICS => with_app(|a| a.open_statistics()).is_some(),
        WM_APP_REFRESH_STATISTICS => with_app(|a| a.refresh_statistics()).is_some(),
        WM_APP_UPDATE_DONE => with_app(|a| a.on_update_done()).is_some(),
        WM_APP_TRAY => {
            // NOTIFYICON_VERSION_4: event in LOWORD(lparam), anchor point in wparam.
            let event = (lparam.0 & 0xFFFF) as u32;
            let at = POINT { x: (wparam.0 & 0xFFFF) as i16 as i32, y: ((wparam.0 >> 16) & 0xFFFF) as i16 as i32 };
            match event {
                WM_CONTEXTMENU => {
                    // No app borrow is held while the menu's modal loop runs.
                    let state = with_app(|a| a.menu_state())
                        .unwrap_or(MenuState { mute: None, update: None, update_busy: UpdateBusy::Idle });
                    let cmd = show_tray_menu(hwnd, at, &state);
                    run_menu_command(hwnd, cmd);
                }
                NIN_SELECT | NIN_KEYSELECT => {
                    with_app(|a| a.show_info());
                }
                _ => {}
            }
            true
        }
        WM_TIMER => with_app(|a| a.on_timer(wparam.0)).is_some(),
        WM_DEVICECHANGE => {
            if matches!(wparam.0 as u32, DBT_DEVICEARRIVAL | DBT_DEVICEREMOVECOMPLETE) {
                unsafe {
                    SetTimer(Some(hwnd), TIMER_RESCAN, RESCAN_DEBOUNCE_MS, None);
                }
            }
            true
        }
        WM_DISPLAYCHANGE | WM_SETTINGCHANGE | WM_DPICHANGED => {
            with_app(|a| a.relayout());
            false // let DefWindowProc see these too
        }
        WM_DESTROY => {
            unsafe { PostQuitMessage(0) };
            true
        }
        _ => {
            let taskbar = with_app(|a| a.taskbar_created).unwrap_or(0);
            if taskbar != 0 && msg == taskbar {
                with_app(|a| a.tray.add());
                true
            } else {
                false
            }
        }
    };
    if handled { LRESULT(0) } else { unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) } }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn menu(update: Option<&str>, busy: UpdateBusy) -> MenuState {
        MenuState { mute: None, update: update.map(str::to_string), update_busy: busy }
    }

    #[test]
    fn update_entry_is_greyed_until_an_update_is_found() {
        assert_eq!(update_entry(&menu(None, UpdateBusy::Idle)), (t().menu_update_none.to_string(), false));
        assert_eq!(update_entry(&menu(None, UpdateBusy::Checking)), (t().menu_update_none.to_string(), false));
    }

    #[test]
    fn update_entry_names_the_version_found() {
        let label = fill!(t().menu_update, version = "v1.1.0");
        assert_eq!(update_entry(&menu(Some("v1.1.0"), UpdateBusy::Idle)), (label.clone(), true));
        // Not twice at once: greyed while a check or the install runs.
        assert_eq!(update_entry(&menu(Some("v1.1.0"), UpdateBusy::Checking)), (label.clone(), false));
        assert_eq!(update_entry(&menu(Some("v1.1.0"), UpdateBusy::Installing)), (label, false));
    }
}
