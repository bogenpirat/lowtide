<div align="center">

<img src=".github/assets/lowtide.png" alt="Lowtide logo" width="128" height="128">

# Lowtide

**Know your wireless mouse is running low before it dies on you.**

A tiny Windows tray app that shows a click-through overlay when a peripheral's
battery drops below a threshold.

[![Release](https://img.shields.io/github/v/release/bogenpirat/lowtide?style=flat-square&color=40aaff)](https://github.com/bogenpirat/lowtide/releases/latest)
[![Build](https://img.shields.io/github/actions/workflow/status/bogenpirat/lowtide/release.yml?style=flat-square&label=build)](https://github.com/bogenpirat/lowtide/actions/workflows/release.yml)
![Platform](https://img.shields.io/badge/platform-Windows%2010%20%7C%2011-1e242c?style=flat-square&logo=windows)
![Rust](https://img.shields.io/badge/rust-2024-1e242c?style=flat-square&logo=rust)

[**Download**](https://github.com/bogenpirat/lowtide/releases/latest) ·
[Supported devices](#-supported-devices) ·
[Usage](#-usage) ·
[Configuration](#%EF%B8%8F-configuration) ·
[Building](#-building)

</div>

---

When a device drops below the threshold, Lowtide shows a **click-through
overlay** in a corner of your primary monitor. The overlay never takes focus,
never shows up in Alt-Tab, and your mouse passes straight through it. Press a
hotkey (default <kbd>Ctrl</kbd>+<kbd>Alt</kbd>+<kbd>Shift</kbd>+<kbd>B</kbd>)
to see a short status popup with charge, charging state, connection and
firmware.

## ✨ Highlights

|   |   |
|---|---|
| 📦 **One small exe** | A single self-contained `lowtide.exe` (~800 KB). No installer, no runtime; it updates itself. |
| 🪶 **Near-zero idle cost** | About 12 MB working set, 2 threads, and no timers or polling loops between checks. |
| ⚡ **Event-driven** | Battery events are pushed by the device and handled immediately. A fallback check runs every 60 s (configurable). |
| 🖱️ **Never in the way** | Overlays are click-through, never steal focus and stay out of Alt-Tab. |
| 🎨 **Fully styleable** | Position, font, colours, opacity, padding, corner radius and message text. |
| 🌍 **Multilingual** | English, German and Swabian. |

## 🖱️ Supported devices

Lowtide talks Logitech **HID++ 2.0** directly over USB. It does not keep a
product-ID list: it probes every Logitech HID++ interface, so it works over a
receiver (LIGHTSPEED, Unifying, Bolt) and over a cable alike.

| Device | Battery feature | Status |
|---|---|---|
| Logitech PRO 2 LIGHTSPEED | `0x1004` Unified Battery | ✅ Verified on hardware. Percentage reported by the mouse. |
| Logitech G903 LIGHTSPEED / G903 HERO | `0x1001` Battery Voltage | 🧪 Covered by a simulator; not yet tested on a real G903. Percentage estimated from voltage with a Li-ion discharge curve. |
| Other HID++ 2.0 devices with `0x1000` / `0x1001` / `0x1004` | | 🤞 Should work as well. |

A mouse that is cabled and paired to a receiver at the same time is shown
once, as wired. The two paths are matched by the device's unit ID.

> [!TIP]
> Got a device that isn't listed? Run `lowtide.exe --probe` to see what
> Lowtide detects.

## 🚀 Usage

1. Download `lowtide.exe` from the
   [latest release](https://github.com/bogenpirat/lowtide/releases/latest),
   or grab the [latest build](https://github.com/bogenpirat/lowtide/releases/tag/latest-build)
   of `main` for the newest changes.
2. Run it. Lowtide lives in the notification area.
3. Optionally, enable **Start with Windows** under *Settings…*.

| Action | Result |
|---|---|
| **Left-click** the tray icon, or press the hotkey | Show the status popup |
| **Right-click** the tray icon | *Show battery status*, *Refresh now*, *Mute low-battery alert*, *Check for updates*, *Update*, *Statistics…*, *Settings…*, *Quit* |

The tray icon shows the lowest charge across your devices:

- 🔵 **Blue**: normal
- 🟢 **Green**: charging
- 🔴 **Red**: alert (it stays red while the alert is muted)
- ⬆️ A **green arrow** in the corner: an update is available

### Updates

Once a day, Lowtide asks GitHub whether there is a
[release](https://github.com/bogenpirat/lowtide/releases) newer than the
running version. If there is, a green arrow appears on the tray icon and the
greyed-out *Update* entry in the menu turns into *Update to v…*. Clicking it
downloads the new `lowtide.exe`, checks it against the release's SHA-256
checksum, puts it in place of the running one and restarts Lowtide.

- *Check for updates* in the tray menu only asks GitHub, right away, and tells
  you the result; it never installs anything. *Update* does that, once a check
  has found a newer version.
- Turn off *Check for updates daily* in the settings to stop the automatic
  check; the menu entry keeps working.
- The folder holding `lowtide.exe` must be writable for your user (so not
  *Program Files*), since the exe is replaced in place.
- Only versioned releases count, not the rolling *latest build*. A latest build
  carries the version of the release it follows, so it is offered the next one.

### Muting

Muting hides the alert overlay for the devices that are low right now.

- The mute ends once the device has been charged back above the threshold, so
  the next time it runs low, the alert comes back.
- A short top-up that stays below the threshold keeps it muted.
- Click the entry again to unmute early.
- Mute is never saved: after a restart, a low battery alerts again.

The low-battery alert and the status popup are independent. The popup never
hides an active alert.

### 📊 Statistics

*Statistics…* opens a window with the battery history of each device:

- **Forecast**: how many days the current charge lasts (and on which date it
  runs out), when the alert threshold will be reached, and how long a full
  charge typically lasts.
- **Usage** over the last 24 hours, 7 days, 30 days and all time: charge used,
  use per day, number of charges, and how many days of data that covers.
- **Charging**: when the device was last charged, how often you charge, how
  long charging to full takes, and the lowest charge of the last 30 days.
- A **bar chart** of the charge used per day over the last 30 days.

How the numbers are worked out:

- Use is averaged over **calendar days**, including days the PC was off, so
  "lasts 12 more days" means 12 days on the calendar. Time spent on external
  power is left out.
- The forecast uses the last 7 days once they hold at least 3 days of data,
  otherwise all data so far. It needs at least half a day of data.
- A full charge lasts as long as the median of the complete discharge cycles
  seen so far (starting at 90 % or more, using at least 20 points), scaled to
  100 points. Before the first complete cycle, it is extrapolated from the
  usage of the last 30 days.
- A charge is a time on external power that raised the charge. A jump of 5
  points or more while discharging also counts: the device was charged
  elsewhere, or its battery was swapped.
- Only new lows count as use, so a voltage-estimated charge (G903) that bounces
  up and down by a point or two is not counted twice.

The window stays open next to everything else and updates as new readings come
in. The history is recorded whenever Lowtide runs (see
[Battery history](#battery-history)).

### Command line

| Flag | Effect |
|---|---|
| `--probe` | Scan once, print all devices as JSON, and exit. Use this to check new hardware. |
| `--watch [seconds]` | Run the monitor and print every update (events and polls) live. |
| `--simulate N` | Use a fake device at N % to try out overlays and settings. |
| `--settings` | Open the settings dialog (of the running instance, if there is one). |
| `--statistics` | Open the statistics window (of the running instance, if there is one). |

Starting `lowtide.exe` while it is already running shows the status popup of
the running instance.

## ⚙️ Configuration

*Settings…* (or `lowtide.exe --settings`) opens a native dialog for:

- threshold, whether to alert while charging, and the check interval
- hotkey
- **Start with Windows**
- **Check for updates daily**
- language
- for each overlay: position (9 anchors), margin or offset, popup duration,
  font, text and background colour, opacity, padding and corner radius
- optionally, **fade in** the alert as the charge drops (see below)

**Preview** shows both overlays with the unsaved settings.

### Fade-in

With *Fade in as the charge drops* turned on, the alert starts faint and gets
more opaque as the battery runs down:

- At the alert threshold it appears with the **start opacity**.
- At the **end charge** it reaches the **end opacity**, and stays there below it.
- In between, the opacity changes linearly with the charge.

The opacity can only rise as the charge falls: the end opacity must be at least
the start opacity, and the end charge must be below the threshold. The fade
scales the whole overlay, on top of its text and background opacity. With
several low devices, the lowest charge counts.

For example, threshold 15 %, opacity from 20 % to 100 %, end charge 5 %: the
alert is at 28 % opacity at 14 % charge, 60 % at 10 % and fully visible from 5 %.

All percentages are 0–100. The settings live in
`%APPDATA%\lowtide\config.toml`, which you can also edit by hand.

<details>
<summary><b>Full <code>config.toml</code> reference</b></summary>

```toml
language = "auto"   # auto, en, de, swabian
threshold_percent = 15
suppress_while_charging = true
hotkey = "Ctrl+Alt+Shift+B"   # empty disables it; Win is allowed here
poll_interval_s = 60
check_for_updates = true   # daily look for a newer release on GitHub

[alert]
message = ""   # empty = the language's default text; placeholders {device} {percent} {status}
anchor = "bottom_right"   # top_left, top, top_right, left, center, right, bottom_left, bottom
margin = 24

[alert.style]
font_family = "Segoe UI"
size_pt = 20.0
weight = 600
italic = false
text_color = "#FFFFFF"
text_opacity = 100
background = "#B00020"
background_opacity = 80
padding = 12
corner_radius = 8

[alert.fade]
enabled = false      # opt-in
start_opacity = 20   # % at the threshold
end_opacity = 100    # % at end_percent and below; at least start_opacity
end_percent = 5      # charge at which end_opacity is reached; below the threshold

[info]
anchor = "center"
margin = 24
offset = [0, 0]
duration_ms = 2500
# [info.style] takes the same keys as [alert.style]
```

</details>

### Battery history

Every change of a device's charge or charging state is appended to
`%APPDATA%\lowtide\history.csv`, one line per change:

```text
unix_secs,device,percent,state,estimated,name
1763560000,logitech_hidpp:unit:1A2B3C4D,84,d,0,PRO 2 LIGHTSPEED
```

`state` is `d` (on battery), `c` (charging or on external power) or `f`
(full), and `estimated` is `1` for a voltage-based percentage. Commas, `%` and
line breaks in text fields are written as `%2C`, `%25` and `%0A`. The history
is kept in full and grows by a few hundred KB per device per year. Delete the
file to start over. `--simulate` never writes to it.

The time of the last update check is kept in `%APPDATA%\lowtide\update.toml`.

### 🌍 Languages

Lowtide speaks **English**, **German** (Deutsch) and **Swabian** (Schwäbisch).
By default it follows the Windows display language (German or English).
Swabian is opt-in, under *Settings… → Language*. The tray menu, tooltips,
overlays, settings dialog, messages and command-line output all switch
immediately when you click Apply.

All text lives in `src/i18n.rs`, one complete table per language. A missing
translation is a compile error, and a test checks that every language uses the
same `{placeholders}`. To add a language, add a table and a `Language` variant.

## 🔧 How it works

- **`src/sources/logitech_hidpp`**: HID++ over Win32 overlapped I/O.
  - Each HID handle keeps one read armed. The monitor thread sleeps in a
    single `WaitForMultipleObjects` on those reads plus a wake event, so
    battery events (feature event 0) and receiver link notifications (0x41)
    are handled the moment they arrive, without polling.
  - Receivers answer "no device in this slot" with HID++ 1.0 short reports.
    Windows delivers these only to the short collection, so requests listen
    on both collections.
- **`src/monitor.rs`**: the source-agnostic loop. It runs scheduled polls,
  rescans after plug and unplug (rate-limited), and publishes snapshots.
- **`src/history.rs`, `src/stats.rs`**: the battery history file, and the
  statistics computed from it (plain Rust, no Win32, unit-tested).
- **`src/ui`**: a hidden top-level window (tray, hotkey, device and display
  changes) plus two layered overlay windows.
  - The overlays are drawn with Direct2D (software target) and DirectWrite
    into a premultiplied DIB, then handed to the compositor with
    `UpdateLayeredWindow`. They are redrawn only when their content changes.
  - Alerts use 2 points of hysteresis so voltage noise can't make them flicker.

### Adding another vendor

The core only knows the vendor-neutral types in `src/model.rs`. To add a
device family:

1. Implement `sources::BatterySource` (`rescan`, `poll`, `wait_handles`,
   `process_pending`, `needs_rescan`, `devices`) in a new module under
   `src/sources/`.
2. Add it to `sources::all()`.

The UI, alert logic and config need no changes.

## ⚠️ Limitations

- Overlays can't draw over games running in *exclusive* fullscreen.
  Borderless/windowed fullscreen works.
- `0x1001` devices (G903) report voltage, not charge, so their percentage is
  an estimate. It is shown with a `~` in the status popup.

## 🛠️ Building

Requires Rust (MSVC toolchain) and the Windows SDK, for `rc.exe`.

```sh
cargo test
cargo build --release   # -> target\release\lowtide.exe
```

A local build is version `0.0.0-dev`, which any release counts as newer. Set
`LOWTIDE_VERSION` (e.g. `1.2.3`) to build a specific version; it ends up in the
exe's version resource and is what the updater compares.

The C runtime is linked statically (`.cargo/config.toml`), and the icon,
manifest and dialog are embedded, so the exe depends only on DLLs that ship
with Windows.

`tools/make_icon.py` (Pillow) regenerates `res/lowtide.ico`.

### Releasing

Versions follow [semantic versioning](https://semver.org) and are set by the
pipeline, not in `Cargo.toml`. Run the
[**Publish release**](.github/workflows/publish-release.yml) workflow on `main`
(*Actions → Publish release → Run workflow*) and enter the version as `x.y.z`.
It must be higher than every existing release. The workflow:

1. checks the version format, and that it is newer than the latest `v*` tag,
2. runs the tests and builds `lowtide.exe` with that version baked in,
3. tags the commit `vx.y.z` and publishes a GitHub release with the exe and its
   SHA-256 checksum.

From then on, running copies of older versions offer it as an update.

Every push to `main` also rebuilds the
[**Latest build**](https://github.com/bogenpirat/lowtide/releases/tag/latest-build)
prerelease, versioned as the latest release plus the commit (e.g.
`1.2.0+abc1234`). Its `latest-build` tag is moved to the new commit, and its
files are replaced. A direct link to the exe that never changes:
<https://github.com/bogenpirat/lowtide/releases/download/latest-build/lowtide.exe>
