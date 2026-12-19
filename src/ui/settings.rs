//! Native settings dialog (template `IDD_SETTINGS` in res/app.rc).
//! It knows nothing about the app: it edits a [`Config`] copy and reports
//! through [`Hooks`] (preview, apply). Fonts and colours use the system pickers.
//!
//! Alert settings are per device: a tab control lists the devices (and a last
//! tab with the settings for new devices), and one child page
//! (`IDD_DEVICE_PAGE`) shows the selected one. Switching tabs stores the page
//! into the working copy and loads the next device.

use std::cell::Cell;

use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CreateSolidBrush, DeleteObject, DrawFocusRect, FillRect, FrameRect, GetSysColorBrush,
    InvalidateRect, MapWindowPoints, COLOR_BTNSHADOW, LOGFONTW,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::Dialogs::{
    ChooseColorW, ChooseFontW, CC_FULLOPEN, CC_RGBINIT, CF_INITTOLOGFONTSTRUCT, CF_NOSCRIPTSEL,
    CF_NOVERTFONTS, CF_SCREENFONTS, CHOOSECOLORW, CHOOSEFONTW,
};
use windows::Win32::UI::Controls::{
    CheckDlgButton, EnableThemeDialogTexture, IsDlgButtonChecked, BST_CHECKED, BST_UNCHECKED, DRAWITEMSTRUCT,
    EM_SETCUEBANNER, HKCOMB_NONE, HKCOMB_S, HKM_GETHOTKEY, HKM_SETHOTKEY, HKM_SETRULES, HOTKEYF_ALT, HOTKEYF_CONTROL,
    NMHDR, ODS_FOCUS, TCIF_TEXT, TCITEMW, TCM_ADJUSTRECT, TCM_DELETEALLITEMS, TCM_GETCURSEL, TCM_INSERTITEMW,
    TCM_SETCURSEL, TCN_SELCHANGE, TCN_SELCHANGING, UDM_SETRANGE32,
};
use windows::Win32::UI::HiDpi::GetDpiForSystem;
use windows::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, SetFocus};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateDialogParamW, DialogBoxParamW, EndDialog, GetDlgItem, GetDlgItemInt, GetDlgItemTextW, GetParent,
    GetWindowLongPtrW, GetWindowRect, LoadIconW, MessageBoxW, SendDlgItemMessageW, SendMessageW, SetDlgItemInt,
    SetDlgItemTextW, SetForegroundWindow, SetWindowLongPtrW, SetWindowPos, SetWindowTextW, ShowWindow, CB_ADDSTRING,
    CB_GETCURSEL, CB_RESETCONTENT, CB_SETCURSEL, ICON_BIG, ICON_SMALL, IDCANCEL, IDOK, MB_ICONWARNING, SWP_NOACTIVATE,
    SW_HIDE, SW_SHOW, WINDOW_LONG_PTR_INDEX, WM_COMMAND, WM_DESTROY, WM_DRAWITEM, WM_INITDIALOG, WM_NOTIFY,
    WM_SETICON,
};

use crate::autostart;
use crate::config::{format_color, parse_color, AlertConfig, Anchor, Config, DeviceConfig, FadeConfig, TextStyle};
use crate::hotkey::Hotkey;
use crate::i18n::{fill, t, LanguageSetting};

/// Control ids, mirrored from res/resource.h.
mod ids {
    pub const IDI_APP: u16 = 1;
    pub const IDD_SETTINGS: u16 = 100;
    pub const IDD_DEVICE_PAGE: u16 = 102;
    pub const DEVICE_TABS: i32 = 1500;
    pub const DEV_ENABLED: i32 = 1501;
    pub const DEV_REMOVE: i32 = 1502;
    pub const DEV_NAME: i32 = 1503;
    pub const L_DEV_NAME: i32 = 1504;
    pub const THRESHOLD: i32 = 1001;
    pub const THRESHOLD_SPIN: i32 = 1002;
    pub const SUPPRESS: i32 = 1003;
    pub const POLL: i32 = 1004;
    pub const POLL_SPIN: i32 = 1005;
    pub const HOTKEY: i32 = 1006;
    pub const AUTOSTART: i32 = 1007;
    pub const LANGUAGE: i32 = 1008;
    pub const UPDATES: i32 = 1009;
    pub const ALERT_MSG: i32 = 1010;
    pub const ALERT_ANCHOR: i32 = 1011;
    pub const ALERT_MARGIN: i32 = 1012;
    pub const ALERT_MARGIN_SPIN: i32 = 1013;
    pub const FADE: i32 = 1030;
    pub const FADE_START: i32 = 1031;
    pub const FADE_START_SPIN: i32 = 1032;
    pub const FADE_END: i32 = 1033;
    pub const FADE_END_SPIN: i32 = 1034;
    pub const FADE_CHARGE: i32 = 1035;
    pub const FADE_CHARGE_SPIN: i32 = 1036;
    pub const INFO_ANCHOR: i32 = 1020;
    pub const INFO_MARGIN: i32 = 1021;
    pub const INFO_MARGIN_SPIN: i32 = 1022;
    pub const INFO_OFFX: i32 = 1023;
    pub const INFO_OFFX_SPIN: i32 = 1024;
    pub const INFO_OFFY: i32 = 1025;
    pub const INFO_OFFY_SPIN: i32 = 1026;
    pub const INFO_DURATION: i32 = 1027;
    pub const INFO_DURATION_SPIN: i32 = 1028;
    pub const ALERT_STYLE: i32 = 1100;
    pub const INFO_STYLE: i32 = 1200;
    pub const PREVIEW: i32 = 1300;
    pub const APPLY: i32 = 1301;
    pub const L_GENERAL: i32 = 1401;
    pub const L_THRESHOLD: i32 = 1402;
    pub const L_POLL: i32 = 1403;
    pub const L_SECONDS: i32 = 1404;
    pub const L_HOTKEY: i32 = 1405;
    pub const L_LANGUAGE: i32 = 1406;
    pub const L_ALERT_GROUP: i32 = 1407;
    pub const L_MESSAGE: i32 = 1408;
    pub const L_PLACEHOLDERS: i32 = 1409;
    pub const L_ALERT_POSITION: i32 = 1410;
    pub const L_ALERT_MARGIN: i32 = 1411;
    pub const L_FADE_DOWN_TO: i32 = 1412;
    pub const L_FADE_CHARGE_UNIT: i32 = 1413;
    pub const L_FADE_FROM: i32 = 1414;
    pub const L_FADE_TO: i32 = 1415;
    pub const L_FADE_START_UNIT: i32 = 1416;
    pub const L_FADE_END_UNIT: i32 = 1417;
    pub const L_INFO_GROUP: i32 = 1420;
    pub const L_INFO_POSITION: i32 = 1421;
    pub const L_INFO_MARGIN: i32 = 1422;
    pub const L_OFFSET_X: i32 = 1423;
    pub const L_SHOW_FOR: i32 = 1424;
}

/// Fade fields, greyed out while fading is off.
const FADE_CONTROLS: [i32; 12] = [
    ids::L_FADE_DOWN_TO,
    ids::FADE_CHARGE,
    ids::FADE_CHARGE_SPIN,
    ids::L_FADE_CHARGE_UNIT,
    ids::L_FADE_FROM,
    ids::FADE_START,
    ids::FADE_START_SPIN,
    ids::L_FADE_START_UNIT,
    ids::L_FADE_TO,
    ids::FADE_END,
    ids::FADE_END_SPIN,
    ids::L_FADE_END_UNIT,
];

/// Controls on the device page that only matter while the device is tracked.
const ALERT_CONTROLS: [i32; 30] = [
    ids::L_THRESHOLD,
    ids::THRESHOLD,
    ids::THRESHOLD_SPIN,
    ids::SUPPRESS,
    ids::L_MESSAGE,
    ids::ALERT_MSG,
    ids::L_ALERT_POSITION,
    ids::ALERT_ANCHOR,
    ids::L_ALERT_MARGIN,
    ids::ALERT_MARGIN,
    ids::ALERT_MARGIN_SPIN,
    ids::ALERT_STYLE + STYLE_FONT,
    ids::ALERT_STYLE + STYLE_FONT_LABEL,
    ids::ALERT_STYLE + STYLE_TEXT_COLOR,
    ids::ALERT_STYLE + STYLE_TEXT_OPACITY,
    ids::ALERT_STYLE + STYLE_TEXT_OPACITY_SPIN,
    ids::ALERT_STYLE + STYLE_BG_COLOR,
    ids::ALERT_STYLE + STYLE_BG_OPACITY,
    ids::ALERT_STYLE + STYLE_BG_OPACITY_SPIN,
    ids::ALERT_STYLE + STYLE_PADDING,
    ids::ALERT_STYLE + STYLE_PADDING_SPIN,
    ids::ALERT_STYLE + STYLE_RADIUS,
    ids::ALERT_STYLE + STYLE_RADIUS_SPIN,
    ids::ALERT_STYLE + STYLE_L_TEXT_COLOR,
    ids::ALERT_STYLE + STYLE_L_TEXT_OPACITY,
    ids::ALERT_STYLE + STYLE_L_PADDING,
    ids::ALERT_STYLE + STYLE_L_BACKGROUND,
    ids::ALERT_STYLE + STYLE_L_BG_OPACITY,
    ids::ALERT_STYLE + STYLE_L_RADIUS,
    ids::FADE,
];

// Offsets within a text-style block.
const STYLE_FONT: i32 = 0;
const STYLE_FONT_LABEL: i32 = 1;
const STYLE_TEXT_COLOR: i32 = 2;
const STYLE_TEXT_OPACITY: i32 = 3;
const STYLE_TEXT_OPACITY_SPIN: i32 = 4;
const STYLE_BG_COLOR: i32 = 5;
const STYLE_BG_OPACITY: i32 = 6;
const STYLE_BG_OPACITY_SPIN: i32 = 7;
const STYLE_PADDING: i32 = 8;
const STYLE_PADDING_SPIN: i32 = 9;
const STYLE_RADIUS: i32 = 10;
const STYLE_RADIUS_SPIN: i32 = 11;
const STYLE_L_TEXT_COLOR: i32 = 12;
const STYLE_L_TEXT_OPACITY: i32 = 13;
const STYLE_L_PADDING: i32 = 14;
const STYLE_L_BACKGROUND: i32 = 15;
const STYLE_L_BG_OPACITY: i32 = 16;
const STYLE_L_RADIUS: i32 = 17;

pub struct Hooks<'a> {
    /// Show both overlays with these (unsaved) settings.
    pub preview: &'a dyn Fn(&Config),
    /// Dialog closed after a preview: go back to the real state.
    pub end_preview: &'a dyn Fn(),
    /// Save and activate; an error (e.g. hotkey taken) keeps the dialog open.
    pub apply: &'a dyn Fn(&Config, bool) -> Result<(), String>,
}

/// What a tab stands for.
#[derive(Clone, Debug, PartialEq)]
enum Tab {
    /// A device, by its key in `Config::devices`; `present` if connected now.
    Device { key: String, present: bool },
    /// The settings new devices start with.
    Template,
}

struct State<'a> {
    /// Working copy; fonts and colours are edited here directly.
    cfg: Config,
    tabs: Vec<Tab>,
    /// Index into `tabs` of the device on the page.
    current: usize,
    /// The child dialog with the per-device controls.
    page: HWND,
    /// Hotkey control value at open, to keep a Win-key hotkey the control cannot show.
    initial_hotkey_control: u16,
    initial_hotkey: String,
    hooks: Hooks<'a>,
    previewed: bool,
}

thread_local! {
    static OPEN: Cell<isize> = const { Cell::new(0) };
}

/// Show the dialog modally. If it is already open, bring it to the front.
/// `present`: keys of the devices connected now; they come first and cannot be removed.
pub fn show(owner: HWND, cfg: Config, present: &[String], hooks: Hooks<'_>) {
    let open = OPEN.with(Cell::get);
    if open != 0 {
        unsafe {
            let _ = SetForegroundWindow(HWND(open as *mut _));
        }
        return;
    }
    let mut state = State {
        initial_hotkey_control: 0,
        initial_hotkey: cfg.hotkey.clone(),
        tabs: tabs_for(&cfg, present),
        current: 0,
        page: HWND::default(),
        cfg,
        hooks,
        previewed: false,
    };
    unsafe {
        let instance = GetModuleHandleW(None).ok().map(Into::into);
        let r = DialogBoxParamW(
            instance,
            PCWSTR(ids::IDD_SETTINGS as usize as *const u16),
            Some(owner),
            Some(dialog_proc),
            LPARAM(&mut state as *mut State as isize),
        );
        if r == -1 {
            let e = windows::core::Error::from_thread();
            warn(owner, &fill!(t().dlg_open_failed, error = e.message()));
        }
    }
    if state.previewed {
        (state.hooks.end_preview)();
    }
}

/// DWLP_USER: the slot after DWLP_MSGRESULT and DWLP_DLGPROC.
const DWLP_USER: WINDOW_LONG_PTR_INDEX = WINDOW_LONG_PTR_INDEX((2 * size_of::<isize>()) as i32);
const DWLP_MSGRESULT: WINDOW_LONG_PTR_INDEX = WINDOW_LONG_PTR_INDEX(0);
/// Tab-page background for the child page (ETDT_ENABLE | ETDT_USETABTEXTURE).
const ETDT_ENABLETAB: u32 = 6;

/// The device page hands its buttons and owner-drawn swatches to the dialog,
/// which owns all state.
unsafe extern "system" fn page_proc(page: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> isize {
    match msg {
        WM_COMMAND | WM_DRAWITEM => unsafe {
            match GetParent(page) {
                Ok(dialog) => SendMessageW(dialog, msg, Some(wparam), Some(lparam)).0,
                Err(_) => 0,
            }
        },
        _ => 0,
    }
}

unsafe extern "system" fn dialog_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> isize {
    unsafe {
        if msg == WM_INITDIALOG {
            SetWindowLongPtrW(hwnd, DWLP_USER, lparam.0);
            OPEN.with(|o| o.set(hwnd.0 as isize));
            let state = &mut *(lparam.0 as *mut State);
            init_controls(hwnd, state);
            let _ = SetForegroundWindow(hwnd);
            return 1;
        }
        let ptr = GetWindowLongPtrW(hwnd, DWLP_USER) as *mut State;
        if ptr.is_null() {
            return 0;
        }
        let state = &mut *ptr;
        match msg {
            WM_COMMAND => {
                let id = (wparam.0 & 0xFFFF) as i32;
                on_command(hwnd, state, id);
                1
            }
            WM_NOTIFY => {
                let hdr = &*(lparam.0 as *const NMHDR);
                if hdr.idFrom != ids::DEVICE_TABS as usize {
                    return 0;
                }
                match hdr.code {
                    // Keep the tab while the page has invalid input.
                    TCN_SELCHANGING => {
                        let blocked = !store_page_or_warn(hwnd, state);
                        SetWindowLongPtrW(hwnd, DWLP_MSGRESULT, isize::from(blocked));
                        1
                    }
                    TCN_SELCHANGE => {
                        let i = send(hwnd, ids::DEVICE_TABS, TCM_GETCURSEL, 0, 0);
                        state.current = (i.max(0) as usize).min(state.tabs.len() - 1);
                        load_page(state);
                        1
                    }
                    _ => 0,
                }
            }
            WM_DRAWITEM => {
                let item = &*(lparam.0 as *const DRAWITEMSTRUCT);
                draw_swatch(state, item);
                1
            }
            WM_DESTROY => {
                OPEN.with(|o| o.set(0));
                0
            }
            _ => 0,
        }
    }
}

fn on_command(hwnd: HWND, state: &mut State, id: i32) {
    match id {
        x if x == IDOK.0 => {
            if apply(hwnd, state) {
                unsafe {
                    let _ = EndDialog(hwnd, 1);
                }
            }
        }
        x if x == IDCANCEL.0 => unsafe {
            let _ = EndDialog(hwnd, 0);
        },
        ids::APPLY => {
            apply(hwnd, state);
        }
        ids::FADE => enable_fade_controls(state.page),
        ids::DEV_ENABLED => enable_alert_controls(state.page),
        ids::DEV_REMOVE => remove_current(hwnd, state),
        ids::PREVIEW => {
            if let Some((cfg, _)) = read_controls(hwnd, state) {
                (state.hooks.preview)(&cfg);
                state.previewed = true;
            }
        }
        _ => {
            for (base, alert) in [(ids::ALERT_STYLE, true), (ids::INFO_STYLE, false)] {
                // The alert style lives on the device page.
                let window = if alert { state.page } else { hwnd };
                let style = if alert { &mut page_alert(state).style } else { &mut state.cfg.info.style };
                match id - base {
                    STYLE_FONT => {
                        if pick_font(hwnd, style) {
                            set_text(window, base + STYLE_FONT_LABEL, &font_label(style));
                        }
                    }
                    STYLE_TEXT_COLOR => pick_color(window, &mut style.text_color, base + STYLE_TEXT_COLOR),
                    STYLE_BG_COLOR => pick_color(window, &mut style.background, base + STYLE_BG_COLOR),
                    _ => {}
                }
            }
        }
    }
}

/// Validate and hand the settings to the app. Returns true on success.
fn apply(hwnd: HWND, state: &mut State) -> bool {
    let Some((cfg, autostart)) = read_controls(hwnd, state) else { return false };
    match (state.hooks.apply)(&cfg, autostart) {
        Ok(()) => {
            let language_changed = cfg.language != state.cfg.language;
            state.cfg = cfg;
            if language_changed {
                // The app switched languages in `apply`; follow it right away.
                translate(hwnd, state);
            }
            true
        }
        Err(e) => {
            warn(hwnd, &e);
            false
        }
    }
}

fn warn(hwnd: HWND, text: &str) {
    let wide: Vec<u16> = text.encode_utf16().chain(Some(0)).collect();
    unsafe {
        MessageBoxW(Some(hwnd), PCWSTR(wide.as_ptr()), &HSTRING::from(t().dlg_title), MB_ICONWARNING);
    }
}

// ---- reading and writing controls -------------------------------------------------------

/// Give a dialog the app icon (title bar and Alt-Tab).
pub(super) fn set_app_icon(hwnd: HWND) {
    unsafe {
        if let Ok(icon) = LoadIconW(GetModuleHandleW(None).ok().map(Into::into), PCWSTR(ids::IDI_APP as usize as *const u16)) {
            SendMessageW(hwnd, WM_SETICON, Some(WPARAM(ICON_BIG as usize)), Some(LPARAM(icon.0 as isize)));
            SendMessageW(hwnd, WM_SETICON, Some(WPARAM(ICON_SMALL as usize)), Some(LPARAM(icon.0 as isize)));
        }
    }
}

pub(super) fn send(hwnd: HWND, id: i32, msg: u32, wparam: usize, lparam: isize) -> isize {
    unsafe { SendDlgItemMessageW(hwnd, id, msg, WPARAM(wparam), LPARAM(lparam)).0 }
}

pub(super) fn set_text(hwnd: HWND, id: i32, text: &str) {
    let wide: Vec<u16> = text.encode_utf16().chain(Some(0)).collect();
    unsafe {
        let _ = SetDlgItemTextW(hwnd, id, PCWSTR(wide.as_ptr()));
    }
}

fn get_text(hwnd: HWND, id: i32) -> String {
    let mut buf = [0u16; 512];
    let n = unsafe { GetDlgItemTextW(hwnd, id, &mut buf) } as usize;
    String::from_utf16_lossy(&buf[..n])
}

fn set_int(hwnd: HWND, id: i32, spin: i32, value: i32, min: i32, max: i32) {
    send(hwnd, spin, UDM_SETRANGE32, min as usize, max as isize);
    unsafe {
        let _ = SetDlgItemInt(hwnd, id, value as u32, true);
    }
}

/// Integer field within `min..=max`, or a message naming the field.
fn get_int(hwnd: HWND, id: i32, name: &str, min: i32, max: i32) -> Result<i32, (i32, String)> {
    let mut ok = windows::core::BOOL(0);
    let v = unsafe { GetDlgItemInt(hwnd, id, Some(&mut ok), true) } as i32;
    if !ok.as_bool() || v < min || v > max {
        return Err((id, fill!(t().err_range, field = name, min = min, max = max)));
    }
    Ok(v)
}

fn enable_fade_controls(hwnd: HWND) {
    let on = get_check(hwnd, ids::FADE) && get_check(hwnd, ids::DEV_ENABLED);
    for id in FADE_CONTROLS {
        unsafe {
            if let Ok(ctrl) = GetDlgItem(Some(hwnd), id) {
                let _ = EnableWindow(ctrl, on);
            }
        }
    }
}

/// The fade fields, checked against each other and the threshold:
/// opacity rises (or stays) and the charge falls while fading in.
fn read_fade(hwnd: HWND, threshold: u8) -> Result<FadeConfig, (i32, String)> {
    let n = t();
    let fade = FadeConfig {
        enabled: get_check(hwnd, ids::FADE),
        start_opacity: get_int(hwnd, ids::FADE_START, n.field_fade_start, 0, 100)? as u8,
        end_opacity: get_int(hwnd, ids::FADE_END, n.field_fade_end, 0, 100)? as u8,
        end_percent: get_int(hwnd, ids::FADE_CHARGE, n.field_fade_charge, 0, 100)? as u8,
    };
    if fade.end_opacity < fade.start_opacity {
        return Err((ids::FADE_END, n.err_fade_opacity.into()));
    }
    if fade.end_percent >= threshold && threshold > 0 {
        return Err((ids::FADE_CHARGE, fill!(n.err_fade_charge, threshold = threshold)));
    }
    Ok(fade)
}

fn set_check(hwnd: HWND, id: i32, on: bool) {
    unsafe {
        let _ = CheckDlgButton(hwnd, id, if on { BST_CHECKED } else { BST_UNCHECKED });
    }
}

fn get_check(hwnd: HWND, id: i32) -> bool {
    unsafe { IsDlgButtonChecked(hwnd, id) == BST_CHECKED.0 }
}

fn fill_anchor_combo(hwnd: HWND, id: i32, current: Anchor) {
    send(hwnd, id, CB_RESETCONTENT, 0, 0);
    for a in Anchor::ALL {
        let wide: Vec<u16> = a.label().encode_utf16().chain(Some(0)).collect();
        send(hwnd, id, CB_ADDSTRING, 0, wide.as_ptr() as isize);
    }
    let index = Anchor::ALL.iter().position(|&a| a == current).unwrap_or(0);
    send(hwnd, id, CB_SETCURSEL, index, 0);
}

fn get_anchor(hwnd: HWND, id: i32) -> Anchor {
    let i = send(hwnd, id, CB_GETCURSEL, 0, 0);
    Anchor::ALL.get(i.max(0) as usize).copied().unwrap_or(Anchor::Center)
}

fn fill_language_combo(hwnd: HWND, current: LanguageSetting) {
    send(hwnd, ids::LANGUAGE, CB_RESETCONTENT, 0, 0);
    for l in LanguageSetting::ALL {
        let wide: Vec<u16> = l.label().encode_utf16().chain(Some(0)).collect();
        send(hwnd, ids::LANGUAGE, CB_ADDSTRING, 0, wide.as_ptr() as isize);
    }
    let index = LanguageSetting::ALL.iter().position(|&l| l == current).unwrap_or(0);
    send(hwnd, ids::LANGUAGE, CB_SETCURSEL, index, 0);
}

fn get_language(hwnd: HWND) -> LanguageSetting {
    let i = send(hwnd, ids::LANGUAGE, CB_GETCURSEL, 0, 0);
    LanguageSetting::ALL.get(i.max(0) as usize).copied().unwrap_or_default()
}

/// Put the active language on every label, button and list, keeping selections.
fn translate(hwnd: HWND, state: &State) {
    let s = t();
    unsafe {
        let _ = SetWindowTextW(hwnd, &HSTRING::from(s.dlg_title));
    }
    for (id, text) in [
        (ids::L_THRESHOLD, s.dlg_threshold),
        (ids::SUPPRESS, s.dlg_suppress),
        (ids::L_MESSAGE, s.dlg_message),
        (ids::L_PLACEHOLDERS, s.dlg_placeholders),
        (ids::L_ALERT_POSITION, s.dlg_position),
        (ids::L_ALERT_MARGIN, s.dlg_margin),
        (ids::FADE, s.dlg_fade),
        (ids::L_FADE_DOWN_TO, s.dlg_fade_down_to),
        (ids::L_FADE_CHARGE_UNIT, s.dlg_fade_charge_unit),
        (ids::L_FADE_FROM, s.dlg_fade_from),
        (ids::L_FADE_TO, s.dlg_fade_to),
        (ids::ALERT_STYLE + STYLE_FONT, s.dlg_font_alert),
        (ids::DEV_ENABLED, s.dlg_dev_enabled),
        (ids::DEV_REMOVE, s.dlg_dev_remove),
        (ids::L_DEV_NAME, s.dlg_dev_name),
    ] {
        set_text(state.page, id, text);
    }
    for (id, text) in [
        (ids::L_GENERAL, s.dlg_general),
        (ids::L_POLL, s.dlg_poll),
        (ids::L_SECONDS, s.dlg_seconds),
        (ids::L_HOTKEY, s.dlg_hotkey),
        (ids::AUTOSTART, s.dlg_autostart),
        (ids::UPDATES, s.dlg_check_updates),
        (ids::L_LANGUAGE, s.dlg_language),
        (ids::L_ALERT_GROUP, s.dlg_alert_group),
        (ids::L_INFO_GROUP, s.dlg_info_group),
        (ids::L_INFO_POSITION, s.dlg_position),
        (ids::L_INFO_MARGIN, s.dlg_margin),
        (ids::L_OFFSET_X, s.dlg_offset_x),
        (ids::L_SHOW_FOR, s.dlg_show_for),
        (ids::INFO_STYLE + STYLE_FONT, s.dlg_font_info),
        (ids::PREVIEW, s.dlg_preview),
        (IDOK.0, s.dlg_ok),
        (IDCANCEL.0, s.dlg_cancel),
        (ids::APPLY, s.dlg_apply),
    ] {
        set_text(hwnd, id, text);
    }
    let alert_style = &page_config(state).alert.style;
    for (window, base, style) in [(state.page, ids::ALERT_STYLE, alert_style), (hwnd, ids::INFO_STYLE, &state.cfg.info.style)] {
        set_text(window, base + STYLE_FONT_LABEL, &font_label(style));
        set_text(window, base + STYLE_L_TEXT_COLOR, s.dlg_text_color);
        set_text(window, base + STYLE_L_TEXT_OPACITY, s.dlg_opacity);
        set_text(window, base + STYLE_L_PADDING, s.dlg_padding);
        set_text(window, base + STYLE_L_BACKGROUND, s.dlg_background);
        set_text(window, base + STYLE_L_BG_OPACITY, s.dlg_opacity);
        set_text(window, base + STYLE_L_RADIUS, s.dlg_radius);
    }
    // Lists are rebuilt in the new language with the current choice kept.
    fill_anchor_combo(state.page, ids::ALERT_ANCHOR, get_anchor(state.page, ids::ALERT_ANCHOR));
    fill_anchor_combo(hwnd, ids::INFO_ANCHOR, get_anchor(hwnd, ids::INFO_ANCHOR));
    fill_language_combo(hwnd, get_language(hwnd));
    // A default message is shown in the language it will be displayed in.
    if page_config(state).alert.message.is_empty() {
        set_text(state.page, ids::ALERT_MSG, s.alert_default_message);
    }
    fill_tabs(hwnd, state);
}

fn init_style(hwnd: HWND, base: i32, s: &TextStyle) {
    set_text(hwnd, base + STYLE_FONT_LABEL, &font_label(s));
    set_int(hwnd, base + STYLE_TEXT_OPACITY, base + STYLE_TEXT_OPACITY_SPIN, s.text_opacity.into(), 0, 100);
    set_int(hwnd, base + STYLE_BG_OPACITY, base + STYLE_BG_OPACITY_SPIN, s.background_opacity.into(), 0, 100);
    set_int(hwnd, base + STYLE_PADDING, base + STYLE_PADDING_SPIN, s.padding.into(), 0, 200);
    set_int(hwnd, base + STYLE_RADIUS, base + STYLE_RADIUS_SPIN, s.corner_radius.into(), 0, 200);
}

fn read_style(hwnd: HWND, base: i32, s: &mut TextStyle) -> Result<(), (i32, String)> {
    let n = t();
    s.text_opacity = get_int(hwnd, base + STYLE_TEXT_OPACITY, n.field_text_opacity, 0, 100)? as u8;
    s.background_opacity = get_int(hwnd, base + STYLE_BG_OPACITY, n.field_bg_opacity, 0, 100)? as u8;
    s.padding = get_int(hwnd, base + STYLE_PADDING, n.field_padding, 0, 200)? as u16;
    s.corner_radius = get_int(hwnd, base + STYLE_RADIUS, n.field_radius, 0, 200)? as u16;
    Ok(())
}

fn init_controls(hwnd: HWND, state: &mut State) {
    set_app_icon(hwnd);
    // Tabs first: the page is fitted below their header row.
    fill_tabs(hwnd, state);
    state.page = create_page(hwnd);
    load_page(state);
    let c = &state.cfg;
    set_int(hwnd, ids::POLL, ids::POLL_SPIN, c.poll_interval_s as i32, 5, 3600);
    set_check(hwnd, ids::AUTOSTART, autostart::is_enabled());
    set_check(hwnd, ids::UPDATES, c.check_for_updates);
    fill_language_combo(hwnd, c.language);

    // Hotkey control: require Ctrl or Alt, like the config parser does.
    send(hwnd, ids::HOTKEY, HKM_SETRULES, (HKCOMB_NONE | HKCOMB_S) as usize, (HOTKEYF_CONTROL | HOTKEYF_ALT) as isize);
    let control_value = Hotkey::parse(&c.hotkey).ok().flatten().map_or(0, |h| h.to_control());
    send(hwnd, ids::HOTKEY, HKM_SETHOTKEY, control_value as usize, 0);
    state.initial_hotkey_control = control_value;

    fill_anchor_combo(hwnd, ids::INFO_ANCHOR, c.info.anchor);
    set_int(hwnd, ids::INFO_MARGIN, ids::INFO_MARGIN_SPIN, c.info.margin, -2000, 2000);
    set_int(hwnd, ids::INFO_OFFX, ids::INFO_OFFX_SPIN, c.info.offset[0], -4000, 4000);
    set_int(hwnd, ids::INFO_OFFY, ids::INFO_OFFY_SPIN, c.info.offset[1], -4000, 4000);
    set_int(hwnd, ids::INFO_DURATION, ids::INFO_DURATION_SPIN, c.info.duration_ms as i32, 100, 60_000);
    init_style(hwnd, ids::INFO_STYLE, &c.info.style);
    translate(hwnd, state);
}

/// All dialog values as a config plus the autostart flag. On invalid input,
/// tells the user, focuses the field and returns None.
fn read_controls(hwnd: HWND, state: &State) -> Option<(Config, bool)> {
    let result = (|| -> Result<Config, (i32, String)> {
        let n = t();
        let mut c = state.cfg.clone();
        store_page(state, &mut c)?;
        c.language = get_language(hwnd);
        c.check_for_updates = get_check(hwnd, ids::UPDATES);
        c.poll_interval_s = get_int(hwnd, ids::POLL, n.field_poll, 5, 3600)? as u32;
        let hk = send(hwnd, ids::HOTKEY, HKM_GETHOTKEY, 0, 0) as u16;
        c.hotkey = if hk == state.initial_hotkey_control {
            state.initial_hotkey.clone()
        } else {
            Hotkey::from_control(hk).map(|h| h.to_string()).unwrap_or_default()
        };
        if let Err(e) = Hotkey::parse(&c.hotkey) {
            return Err((ids::HOTKEY, fill!(n.err_hotkey, error = e)));
        }

        c.info.anchor = get_anchor(hwnd, ids::INFO_ANCHOR);
        c.info.margin = get_int(hwnd, ids::INFO_MARGIN, n.field_info_margin, -2000, 2000)?;
        c.info.offset = [
            get_int(hwnd, ids::INFO_OFFX, n.field_offset_x, -4000, 4000)?,
            get_int(hwnd, ids::INFO_OFFY, n.field_offset_y, -4000, 4000)?,
        ];
        c.info.duration_ms = get_int(hwnd, ids::INFO_DURATION, n.field_duration, 100, 60_000)? as u32;
        read_style(hwnd, ids::INFO_STYLE, &mut c.info.style)?;
        Ok(c.sanitize())
    })();
    match result {
        Ok(c) => Some((c, get_check(hwnd, ids::AUTOSTART))),
        Err((id, msg)) => {
            warn(hwnd, &msg);
            focus(hwnd, state.page, id);
            None
        }
    }
}

/// Focus a control of the dialog or of the device page.
fn focus(hwnd: HWND, page: HWND, id: i32) {
    unsafe {
        if let Ok(ctrl) = GetDlgItem(Some(hwnd), id).or_else(|_| GetDlgItem(Some(page), id)) {
            let _ = SetFocus(Some(ctrl));
        }
    }
}

// ---- device tabs ------------------------------------------------------------------------

/// Connected devices first, then the others by name, then the template.
fn tabs_for(cfg: &Config, present: &[String]) -> Vec<Tab> {
    let label = |key: &String| cfg.devices.get(key).map(|d| d.label(&d.name).to_lowercase()).unwrap_or_default();
    let mut here: Vec<&String> = present.iter().filter(|k| cfg.devices.contains_key(*k)).collect();
    here.sort_by_key(|k| label(k));
    let mut away: Vec<&String> = cfg.devices.keys().filter(|k| !present.contains(k)).collect();
    away.sort_by_key(|k| label(k));
    here.into_iter()
        .map(|k| Tab::Device { key: k.clone(), present: true })
        .chain(away.into_iter().map(|k| Tab::Device { key: k.clone(), present: false }))
        .chain(std::iter::once(Tab::Template))
        .collect()
}

fn tab_label(cfg: &Config, tab: &Tab) -> String {
    match tab {
        Tab::Device { key, .. } => cfg.devices.get(key).map_or(key.clone(), |d| d.label(&d.name).to_string()),
        Tab::Template => t().dlg_dev_template.into(),
    }
}

fn fill_tabs(hwnd: HWND, state: &State) {
    send(hwnd, ids::DEVICE_TABS, TCM_DELETEALLITEMS, 0, 0);
    for (i, tab) in state.tabs.iter().enumerate() {
        let mut text: Vec<u16> = tab_label(&state.cfg, tab).encode_utf16().chain(Some(0)).collect();
        let item = TCITEMW { mask: TCIF_TEXT, pszText: windows::core::PWSTR(text.as_mut_ptr()), ..Default::default() };
        send(hwnd, ids::DEVICE_TABS, TCM_INSERTITEMW, i, &item as *const TCITEMW as isize);
    }
    send(hwnd, ids::DEVICE_TABS, TCM_SETCURSEL, state.current, 0);
}

/// Create the device page inside the tab control's display area, just above
/// the tab control in z-order (it must paint over it) and in tab order.
fn create_page(hwnd: HWND) -> HWND {
    unsafe {
        let instance = GetModuleHandleW(None).ok().map(Into::into);
        let Ok(page) = CreateDialogParamW(
            instance,
            PCWSTR(ids::IDD_DEVICE_PAGE as usize as *const u16),
            Some(hwnd),
            Some(page_proc),
            LPARAM(0),
        ) else {
            return HWND::default();
        };
        let _ = EnableThemeDialogTexture(page, ETDT_ENABLETAB);
        if let Ok(tabs) = GetDlgItem(Some(hwnd), ids::DEVICE_TABS) {
            let mut rc = RECT::default();
            let _ = GetWindowRect(tabs, &mut rc);
            send(hwnd, ids::DEVICE_TABS, TCM_ADJUSTRECT, 0, &mut rc as *mut RECT as isize);
            let mut corners = [
                windows::Win32::Foundation::POINT { x: rc.left, y: rc.top },
                windows::Win32::Foundation::POINT { x: rc.right, y: rc.bottom },
            ];
            MapWindowPoints(None, Some(hwnd), &mut corners);
            let after = GetDlgItem(Some(hwnd), ids::L_ALERT_GROUP).ok();
            let _ = SetWindowPos(
                page,
                after,
                corners[0].x,
                corners[0].y,
                corners[1].x - corners[0].x,
                corners[1].y - corners[0].y,
                SWP_NOACTIVATE,
            );
        }
        let _ = ShowWindow(page, SW_SHOW);
        page
    }
}

/// Settings of the device on the page (the template on its tab).
fn page_config(state: &State) -> DeviceConfig {
    match &state.tabs[state.current] {
        Tab::Device { key, .. } => state.cfg.device(key).into_owned(),
        Tab::Template => state.cfg.template(),
    }
}

/// The alert settings on the page, for editing fonts and colours in place.
fn page_alert<'s>(state: &'s mut State) -> &'s mut AlertConfig {
    match &state.tabs[state.current] {
        Tab::Device { key, .. } => {
            let template = state.cfg.template();
            &mut state.cfg.devices.entry(key.clone()).or_insert(template).alert
        }
        Tab::Template => &mut state.cfg.alert,
    }
}

fn set_page_config(cfg: &mut Config, tab: &Tab, d: DeviceConfig) {
    match tab {
        Tab::Device { key, .. } => {
            cfg.devices.insert(key.clone(), d);
        }
        Tab::Template => cfg.set_template(&d),
    }
}

/// Show the current tab's settings on the page.
fn load_page(state: &State) {
    let page = state.page;
    let d = page_config(state);
    let template = state.tabs[state.current] == Tab::Template;
    let removable = matches!(state.tabs[state.current], Tab::Device { present: false, .. });
    set_check(page, ids::DEV_ENABLED, d.enabled);
    set_text(page, ids::DEV_NAME, &d.display_name);
    // The device's own name shows greyed while no name of one's own is set.
    let cue: Vec<u16> = d.name.encode_utf16().chain(Some(0)).collect();
    send(page, ids::DEV_NAME, EM_SETCUEBANNER, 1, cue.as_ptr() as isize);
    set_int(page, ids::THRESHOLD, ids::THRESHOLD_SPIN, d.threshold_percent.into(), 0, 100);
    set_check(page, ids::SUPPRESS, d.suppress_while_charging);
    set_text(page, ids::ALERT_MSG, d.alert.effective_message());
    fill_anchor_combo(page, ids::ALERT_ANCHOR, d.alert.anchor);
    set_int(page, ids::ALERT_MARGIN, ids::ALERT_MARGIN_SPIN, d.alert.margin, -2000, 2000);
    init_style(page, ids::ALERT_STYLE, &d.alert.style);
    set_check(page, ids::FADE, d.alert.fade.enabled);
    set_int(page, ids::FADE_CHARGE, ids::FADE_CHARGE_SPIN, d.alert.fade.end_percent.into(), 0, 100);
    set_int(page, ids::FADE_START, ids::FADE_START_SPIN, d.alert.fade.start_opacity.into(), 0, 100);
    set_int(page, ids::FADE_END, ids::FADE_END_SPIN, d.alert.fade.end_opacity.into(), 0, 100);
    unsafe {
        for (id, on) in [(ids::DEV_ENABLED, !template), (ids::DEV_NAME, !template), (ids::L_DEV_NAME, !template)] {
            if let Ok(ctrl) = GetDlgItem(Some(page), id) {
                let _ = EnableWindow(ctrl, on);
            }
        }
        if let Ok(ctrl) = GetDlgItem(Some(page), ids::DEV_REMOVE) {
            let _ = ShowWindow(ctrl, if removable { SW_SHOW } else { SW_HIDE });
        }
    }
    enable_alert_controls(page);
    for id in [ids::ALERT_STYLE + STYLE_TEXT_COLOR, ids::ALERT_STYLE + STYLE_BG_COLOR] {
        unsafe {
            if let Ok(ctrl) = GetDlgItem(Some(page), id) {
                let _ = InvalidateRect(Some(ctrl), None, true);
            }
        }
    }
}

/// Read the page into `cfg` under the current tab, validating it.
fn store_page(state: &State, cfg: &mut Config) -> Result<(), (i32, String)> {
    let page = state.page;
    let n = t();
    let tab = &state.tabs[state.current];
    let mut d = match tab {
        Tab::Device { key, .. } => cfg.device(key).into_owned(),
        Tab::Template => cfg.template(),
    };
    // Fonts and colours were edited in the working copy already.
    d.alert.style = page_config(state).alert.style;
    if *tab != Tab::Template {
        d.enabled = get_check(page, ids::DEV_ENABLED);
        let name = get_text(page, ids::DEV_NAME).trim().to_string();
        d.display_name = if name == d.name { String::new() } else { name };
    }
    d.threshold_percent = get_int(page, ids::THRESHOLD, n.field_threshold, 0, 100)? as u8;
    d.suppress_while_charging = get_check(page, ids::SUPPRESS);
    d.alert.message = get_text(page, ids::ALERT_MSG);
    if d.alert.message.trim().is_empty() {
        return Err((ids::ALERT_MSG, n.err_message_empty.into()));
    }
    d.alert.anchor = get_anchor(page, ids::ALERT_ANCHOR);
    d.alert.margin = get_int(page, ids::ALERT_MARGIN, n.field_alert_margin, -2000, 2000)?;
    read_style(page, ids::ALERT_STYLE, &mut d.alert.style)?;
    // Greyed-out fade fields are not validated; invalid ones keep the old values.
    match read_fade(page, d.threshold_percent) {
        Ok(fade) => d.alert.fade = fade,
        Err(e) if get_check(page, ids::FADE) && d.enabled => return Err(e),
        Err(_) => d.alert.fade.enabled = false,
    }
    set_page_config(cfg, tab, d);
    Ok(())
}

/// Store the page into the working copy; on invalid input tell the user.
fn store_page_or_warn(hwnd: HWND, state: &mut State) -> bool {
    let mut cfg = state.cfg.clone();
    match store_page(state, &mut cfg) {
        Ok(()) => {
            state.cfg = cfg;
            true
        }
        Err((id, msg)) => {
            warn(hwnd, &msg);
            focus(hwnd, state.page, id);
            false
        }
    }
}

/// Forget a device that is not connected (its history stays).
fn remove_current(hwnd: HWND, state: &mut State) {
    let Tab::Device { key, present: false } = state.tabs[state.current].clone() else { return };
    state.cfg.devices.remove(&key);
    state.tabs.remove(state.current);
    state.current = state.current.min(state.tabs.len() - 1);
    fill_tabs(hwnd, state);
    load_page(state);
}

/// Grey out the alert fields of a device that is not tracked.
fn enable_alert_controls(page: HWND) {
    let on = get_check(page, ids::DEV_ENABLED);
    for id in ALERT_CONTROLS {
        unsafe {
            if let Ok(ctrl) = GetDlgItem(Some(page), id) {
                let _ = EnableWindow(ctrl, on);
            }
        }
    }
    enable_fade_controls(page);
}

// ---- fonts and colours ------------------------------------------------------------------

fn weight_name(w: u16) -> &'static str {
    let s = t();
    match w {
        0..=149 => s.weight_thin,
        150..=249 => s.weight_extra_light,
        250..=349 => s.weight_light,
        350..=449 => s.weight_regular,
        450..=549 => s.weight_medium,
        550..=649 => s.weight_semibold,
        650..=749 => s.weight_bold,
        750..=849 => s.weight_extra_bold,
        _ => s.weight_black,
    }
}

fn font_label(style: &TextStyle) -> String {
    let s = t();
    let mut label = fill!(s.font_label, font = style.font_family, size = style.size_pt, weight = weight_name(style.weight));
    if style.italic {
        label.push_str(s.font_italic);
    }
    label
}

fn pick_font(hwnd: HWND, s: &mut TextStyle) -> bool {
    let dpi = unsafe { GetDpiForSystem() } as f32;
    let mut lf = LOGFONTW {
        lfHeight: -((s.size_pt * dpi / 72.0).round() as i32),
        lfWeight: i32::from(s.weight),
        lfItalic: u8::from(s.italic),
        ..Default::default()
    };
    let face: Vec<u16> = s.font_family.encode_utf16().take(31).collect();
    lf.lfFaceName[..face.len()].copy_from_slice(&face);
    let mut cf = CHOOSEFONTW {
        lStructSize: size_of::<CHOOSEFONTW>() as u32,
        hwndOwner: hwnd,
        lpLogFont: &mut lf,
        Flags: CF_SCREENFONTS | CF_INITTOLOGFONTSTRUCT | CF_NOVERTFONTS | CF_NOSCRIPTSEL,
        ..Default::default()
    };
    if !unsafe { ChooseFontW(&mut cf) }.as_bool() {
        return false;
    }
    let len = lf.lfFaceName.iter().position(|&c| c == 0).unwrap_or(lf.lfFaceName.len());
    s.font_family = String::from_utf16_lossy(&lf.lfFaceName[..len]);
    s.size_pt = (cf.iPointSize as f32 / 10.0).clamp(6.0, 200.0);
    s.weight = (lf.lfWeight.clamp(100, 900)) as u16;
    s.italic = lf.lfItalic != 0;
    true
}

fn colorref(hex: &str) -> COLORREF {
    let (r, g, b) = parse_color(hex).unwrap_or((0, 0, 0));
    COLORREF(u32::from(r) | u32::from(g) << 8 | u32::from(b) << 16)
}

thread_local! {
    /// The colour picker's 16 custom colours, kept for the session.
    static CUSTOM_COLORS: Cell<[COLORREF; 16]> = const { Cell::new([COLORREF(0x00FF_FFFF); 16]) };
}

fn pick_color(hwnd: HWND, hex: &mut String, button: i32) {
    let mut custom = CUSTOM_COLORS.with(Cell::get);
    let mut cc = CHOOSECOLORW {
        lStructSize: size_of::<CHOOSECOLORW>() as u32,
        hwndOwner: hwnd,
        rgbResult: colorref(hex),
        lpCustColors: custom.as_mut_ptr(),
        Flags: CC_RGBINIT | CC_FULLOPEN,
        ..Default::default()
    };
    if unsafe { ChooseColorW(&mut cc) }.as_bool() {
        let v = cc.rgbResult.0;
        *hex = format_color((v as u8, (v >> 8) as u8, (v >> 16) as u8));
        unsafe {
            if let Ok(ctrl) = GetDlgItem(Some(hwnd), button) {
                let _ = InvalidateRect(Some(ctrl), None, true);
            }
        }
    }
    CUSTOM_COLORS.with(|c| c.set(custom));
}

fn draw_swatch(state: &State, item: &DRAWITEMSTRUCT) {
    let id = item.CtlID as i32;
    let hex = match id {
        x if x == ids::ALERT_STYLE + STYLE_TEXT_COLOR => &page_config(state).alert.style.text_color,
        x if x == ids::ALERT_STYLE + STYLE_BG_COLOR => &page_config(state).alert.style.background,
        x if x == ids::INFO_STYLE + STYLE_TEXT_COLOR => &state.cfg.info.style.text_color,
        x if x == ids::INFO_STYLE + STYLE_BG_COLOR => &state.cfg.info.style.background,
        _ => return,
    };
    unsafe {
        let rc = item.rcItem;
        let brush = CreateSolidBrush(colorref(hex));
        FillRect(item.hDC, &rc, brush);
        let _ = DeleteObject(brush.into());
        FrameRect(item.hDC, &rc, GetSysColorBrush(COLOR_BTNSHADOW));
        if item.itemState.0 & ODS_FOCUS.0 != 0 {
            let inner = RECT { left: rc.left + 3, top: rc.top + 3, right: rc.right - 3, bottom: rc.bottom - 3 };
            let _ = DrawFocusRect(item.hDC, &inner);
        }
    }
}
