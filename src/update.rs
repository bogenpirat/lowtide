//! Self-update from the project's GitHub releases.
//!
//! A release is a viable update when it is not a draft, its tag is a version
//! `vX.Y.Z` (as made by the "Publish release" workflow) higher than the version
//! baked into this exe, and it carries `lowtide.exe` plus its `.sha256`.
//! Installing downloads and verifies the exe, swaps it with the running one
//! (Windows allows renaming a running exe) and starts it with
//! `--after-update <pid>`; the new process waits for this one to exit.
//!
//! Everything here blocks; the app runs it on worker threads.

use std::ffi::c_void;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use windows::core::{w, HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::Networking::WinHttp::{
    WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryHeaders,
    WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest, WinHttpSetTimeouts,
    INTERNET_DEFAULT_HTTPS_PORT, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_FLAG_SECURE,
    WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE,
};
use windows::Win32::Security::Cryptography::{BCryptHash, BCRYPT_SHA256_ALG_HANDLE};
use windows::Win32::System::Threading::{
    CreateProcessW, OpenProcess, WaitForSingleObject, PROCESS_CREATION_FLAGS, PROCESS_INFORMATION,
    PROCESS_SYNCHRONIZE, STARTUPINFOW,
};

use crate::config::APP_DIR;
use crate::version::Version;

/// The version baked in by build.rs: `x.y.z`, `x.y.z+<sha>` or `0.0.0-dev`.
pub const VERSION: &str = env!("LOWTIDE_VERSION");
const REPO: &str = "bogenpirat/lowtide";
const EXE_ASSET: &str = "lowtide.exe";
const HASH_ASSET: &str = "lowtide.exe.sha256";
/// Command-line flag for the restarted exe, followed by the old process id.
pub const AFTER_UPDATE_ARG: &str = "--after-update";

/// Time between automatic checks.
pub const CHECK_INTERVAL: Duration = Duration::from_secs(24 * 60 * 60);
/// Time before trying again after a failed automatic check (e.g. offline).
pub const RETRY_INTERVAL: Duration = Duration::from_secs(60 * 60);
/// Responses are small (an API page, a ~600 KB exe); anything far larger is wrong.
const MAX_DOWNLOAD: usize = 64 << 20;

/// The running exe's version.
pub fn current_version() -> Version {
    Version::parse(VERSION).expect("build.rs only accepts valid versions")
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    pub version: Version,
    /// As on GitHub, e.g. `v1.2.3`.
    pub tag: String,
    exe_url: String,
    sha256_url: String,
}

#[derive(Deserialize)]
struct ApiRelease {
    tag_name: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    assets: Vec<ApiAsset>,
}

#[derive(Deserialize)]
struct ApiAsset {
    name: String,
    browser_download_url: String,
}

/// The newest viable update in a GitHub "list releases" response, if any.
pub fn pick_update(json: &[u8], current: &Version) -> Result<Option<Release>, String> {
    let releases: Vec<ApiRelease> =
        serde_json::from_slice(json).map_err(|e| format!("unexpected answer from GitHub: {e}"))?;
    let asset = |r: &ApiRelease, name: &str| {
        r.assets.iter().find(|a| a.name == name).map(|a| a.browser_download_url.clone())
    };
    Ok(releases
        .iter()
        .filter(|r| !r.draft)
        .filter_map(|r| {
            Some(Release {
                version: Version::parse_release_tag(&r.tag_name)?,
                tag: r.tag_name.clone(),
                exe_url: asset(r, EXE_ASSET)?,
                sha256_url: asset(r, HASH_ASSET)?,
            })
        })
        .filter(|r| r.version > *current)
        .max_by(|a, b| a.version.cmp(&b.version)))
}

/// Ask GitHub for a newer release.
pub fn check() -> Result<Option<Release>, String> {
    let url = format!("https://api.github.com/repos/{REPO}/releases?per_page=30");
    let json = http_get(&url, "Accept: application/vnd.github+json\r\nX-GitHub-Api-Version: 2022-11-28\r\n")?;
    pick_update(&json, &current_version())
}

// ---- installing ------------------------------------------------------------------------

/// Download, verify and put the release in place of the running exe, then start
/// it. On success the caller must exit promptly; the new process waits for that.
/// On failure the original exe is back in place.
pub fn download_and_install(release: &Release) -> Result<(), String> {
    let bytes = download_verified(release)?;
    let exe = std::env::current_exe().map_err(|e| format!("cannot locate lowtide.exe: {e}"))?;
    replace_exe(&exe, &bytes)?;
    if let Err(e) = start_after_update(&exe) {
        restore_exe(&exe);
        return Err(format!("cannot start the new version: {e}"));
    }
    Ok(())
}

/// The release's exe, checked against its published SHA-256.
fn download_verified(release: &Release) -> Result<Vec<u8>, String> {
    let hash_file = http_get(&release.sha256_url, "")?;
    let expected = parse_sha256_file(&String::from_utf8_lossy(&hash_file))
        .ok_or_else(|| format!("{HASH_ASSET} of {} is not a SHA-256 checksum", release.tag))?;
    let bytes = http_get(&release.exe_url, "")?;
    if sha256(&bytes)? != expected {
        return Err(format!("the download of {} does not match its checksum", release.tag));
    }
    if !bytes.starts_with(b"MZ") {
        return Err(format!("the download of {} is not a Windows program", release.tag));
    }
    Ok(bytes)
}

/// Put `bytes` at `exe`, which may be running: it is renamed to `.old` (Windows
/// allows that for a running exe, not deleting or overwriting it). On failure
/// the original is back in place.
fn replace_exe(exe: &Path, bytes: &[u8]) -> Result<(), String> {
    let (new, old) = (sibling(exe, "new"), sibling(exe, "old"));
    std::fs::write(&new, bytes).map_err(|e| format!("cannot write {}: {e}", new.display()))?;
    // Virus scanners may hold a freshly written file for a moment, hence the retries.
    let _ = retry(|| remove_if_present(&old));
    if let Err(e) = retry(|| std::fs::rename(exe, &old)) {
        let _ = std::fs::remove_file(&new);
        return Err(format!("cannot replace {}: {e}", exe.display()));
    }
    if let Err(e) = retry(|| std::fs::rename(&new, exe)) {
        restore_exe(exe);
        let _ = std::fs::remove_file(&new);
        return Err(format!("cannot replace {}: {e}", exe.display()));
    }
    Ok(())
}

/// Undo [`replace_exe`]: the `.old` exe goes back over whatever is at `exe`.
fn restore_exe(exe: &Path) {
    let old = sibling(exe, "old");
    let _ = retry(|| std::fs::rename(&old, exe));
}

/// Start `exe --after-update <our pid>`. CreateProcessW directly, not
/// std::process::Command, which costs ~30 KB of exe for features unused here.
fn start_after_update(exe: &Path) -> windows::core::Result<()> {
    let command = format!("\"{}\" {AFTER_UPDATE_ARG} {}", exe.display(), std::process::id());
    let mut command: Vec<u16> = command.encode_utf16().chain(Some(0)).collect();
    let startup = STARTUPINFOW { cb: size_of::<STARTUPINFOW>() as u32, ..Default::default() };
    let mut info = PROCESS_INFORMATION::default();
    unsafe {
        CreateProcessW(
            &HSTRING::from(exe.as_os_str()),
            Some(PWSTR(command.as_mut_ptr())),
            None,
            None,
            false,
            PROCESS_CREATION_FLAGS(0),
            None,
            PCWSTR::null(),
            &startup,
            &mut info,
        )?;
        let _ = CloseHandle(info.hThread);
        let _ = CloseHandle(info.hProcess);
    }
    Ok(())
}

/// Wait (bounded) for the process that started us via `--after-update` to exit.
pub fn wait_for_exit(pid: u32, timeout: Duration) {
    unsafe {
        if let Ok(process) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) {
            let ms = u32::try_from(timeout.as_millis()).unwrap_or(u32::MAX);
            WaitForSingleObject(process, ms);
            let _ = CloseHandle(process);
        }
    }
}

/// Remove what an update leaves next to the exe (`.old`, or a `.new` from an
/// interrupted one). `patient` retries for a while, for right after an update.
pub fn cleanup(patient: bool) {
    if let Ok(exe) = std::env::current_exe() {
        cleanup_at(&exe, patient);
    }
}

fn cleanup_at(exe: &Path, patient: bool) {
    for leftover in [sibling(exe, "old"), sibling(exe, "new")] {
        if patient {
            let _ = retry(|| remove_if_present(&leftover));
        } else {
            let _ = remove_if_present(&leftover);
        }
    }
}

/// `lowtide.exe` -> `lowtide.exe.<suffix>`
fn sibling(exe: &Path, suffix: &str) -> PathBuf {
    let mut name = exe.as_os_str().to_owned();
    name.push(".");
    name.push(suffix);
    PathBuf::from(name)
}

fn remove_if_present(path: &Path) -> io::Result<()> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

/// Up to ~3 s of attempts, for files that are briefly locked.
fn retry(mut f: impl FnMut() -> io::Result<()>) -> io::Result<()> {
    let mut attempt = 0;
    loop {
        match f() {
            Ok(()) => return Ok(()),
            Err(e) if attempt >= 15 => return Err(e),
            Err(_) => {
                attempt += 1;
                std::thread::sleep(Duration::from_millis(200));
            }
        }
    }
}

/// The hash from a `sha256sum` line: `<64 hex digits>  lowtide.exe`.
fn parse_sha256_file(text: &str) -> Option<[u8; 32]> {
    let hex = text.split_whitespace().next()?;
    if hex.len() != 64 {
        return None;
    }
    let mut out = [0u8; 32];
    for (i, byte) in out.iter_mut().enumerate() {
        *byte = u8::from_str_radix(hex.get(i * 2..i * 2 + 2)?, 16).ok()?;
    }
    Some(out)
}

fn sha256(data: &[u8]) -> Result<[u8; 32], String> {
    let mut out = [0u8; 32];
    let status = unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, data, &mut out) };
    if status.is_err() {
        return Err(format!("SHA-256 failed (NTSTATUS {:#010x})", status.0));
    }
    Ok(out)
}

// ---- schedule --------------------------------------------------------------------------

/// When the last successful check ran, kept apart from the user's settings.
#[derive(Serialize, Deserialize, Default)]
struct ScheduleFile {
    /// Unix seconds.
    last_check: u64,
}

fn schedule_path() -> Option<PathBuf> {
    std::env::var_os("APPDATA").map(|d| PathBuf::from(d).join(APP_DIR).join("update.toml"))
}

pub fn last_check() -> Option<SystemTime> {
    let text = std::fs::read_to_string(schedule_path()?).ok()?;
    let file: ScheduleFile = toml::from_str(&text).ok()?;
    Some(UNIX_EPOCH + Duration::from_secs(file.last_check))
}

pub fn record_check(at: SystemTime) -> io::Result<()> {
    let path = schedule_path().ok_or(io::ErrorKind::NotFound)?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let secs = at.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let text = toml::to_string(&ScheduleFile { last_check: secs }).unwrap_or_default();
    std::fs::write(path, text)
}

/// Time until the next automatic check is due: none if it never ran, ran a day
/// or more ago, or the clock went backwards past it.
pub fn next_check_delay(last: Option<SystemTime>, now: SystemTime) -> Duration {
    match last.and_then(|last| now.duration_since(last).ok()) {
        Some(elapsed) => CHECK_INTERVAL.saturating_sub(elapsed),
        None => Duration::ZERO,
    }
}

// ---- HTTPS -----------------------------------------------------------------------------

/// A WinHTTP handle, closed on drop.
struct Internet(*mut c_void);

impl Internet {
    fn new(handle: *mut c_void, what: &str) -> Result<Internet, String> {
        if handle.is_null() {
            Err(win_error(what, windows::core::Error::from_thread()))
        } else {
            Ok(Internet(handle))
        }
    }
}

impl Drop for Internet {
    fn drop(&mut self) {
        unsafe {
            let _ = WinHttpCloseHandle(self.0);
        }
    }
}

fn win_error(what: &str, e: windows::core::Error) -> String {
    let message = e.message();
    // WinHTTP's own errors (12xxx) have no system message text.
    let code = e.code().0 as u32 & 0xFFFF;
    if message.trim().is_empty() { format!("{what} failed (error {code})") } else { format!("{what} failed: {message}") }
}

/// `https://host/path?query` -> (host, path?query)
fn split_https_url(url: &str) -> Option<(&str, &str)> {
    let rest = url.strip_prefix("https://")?;
    let slash = rest.find('/').unwrap_or(rest.len());
    let (host, path) = rest.split_at(slash);
    if host.is_empty() || host.contains([':', '@']) {
        return None;
    }
    Some((host, if path.is_empty() { "/" } else { path }))
}

/// GET over HTTPS, following redirects (also to other hosts, as asset downloads do).
/// `headers` are extra request headers, each ending in `\r\n`.
fn http_get(url: &str, headers: &str) -> Result<Vec<u8>, String> {
    let (host, path) = split_https_url(url).ok_or_else(|| format!("unsupported download address {url}"))?;
    let agent = HSTRING::from(format!("lowtide/{VERSION}"));
    unsafe {
        let session = Internet::new(
            WinHttpOpen(&agent, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, PCWSTR::null(), PCWSTR::null(), 0),
            "starting WinHTTP",
        )?;
        let _ = WinHttpSetTimeouts(session.0, 15_000, 15_000, 30_000, 60_000);
        let connection =
            Internet::new(WinHttpConnect(session.0, &HSTRING::from(host), INTERNET_DEFAULT_HTTPS_PORT, 0), host)?;
        let request = Internet::new(
            WinHttpOpenRequest(
                connection.0,
                w!("GET"),
                &HSTRING::from(path),
                PCWSTR::null(),
                PCWSTR::null(),
                std::ptr::null(),
                WINHTTP_FLAG_SECURE,
            ),
            host,
        )?;
        let header_text: Vec<u16> = headers.encode_utf16().collect();
        let header_arg = (!header_text.is_empty()).then_some(header_text.as_slice());
        let connecting = format!("connecting to {host}");
        WinHttpSendRequest(request.0, header_arg, None, 0, 0, 0).map_err(|e| win_error(&connecting, e))?;
        WinHttpReceiveResponse(request.0, std::ptr::null_mut()).map_err(|e| win_error(&connecting, e))?;

        let mut status = 0u32;
        let mut size = size_of::<u32>() as u32;
        WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some((&mut status as *mut u32).cast()),
            &mut size,
            std::ptr::null_mut(),
        )
        .map_err(|e| win_error(&connecting, e))?;
        if status != 200 {
            return Err(format!("{host} answered HTTP {status}"));
        }

        let mut body = Vec::new();
        let mut chunk = vec![0u8; 64 * 1024];
        loop {
            let mut read = 0u32;
            WinHttpReadData(request.0, chunk.as_mut_ptr().cast(), chunk.len() as u32, &mut read)
                .map_err(|e| win_error(&format!("downloading from {host}"), e))?;
            if read == 0 {
                break;
            }
            body.extend_from_slice(&chunk[..read as usize]);
            if body.len() > MAX_DOWNLOAD {
                return Err(format!("the download from {host} is unexpectedly large"));
            }
        }
        Ok(body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(text: &str) -> Version {
        Version::parse(text).unwrap()
    }

    fn release(tag: &str, draft: bool, assets: &[&str]) -> String {
        let assets: Vec<String> = assets
            .iter()
            .map(|a| format!(r#"{{"name":"{a}","browser_download_url":"https://github.com/x/{tag}/{a}"}}"#))
            .collect();
        format!(r#"{{"tag_name":"{tag}","draft":{draft},"prerelease":false,"assets":[{}]}}"#, assets.join(","))
    }

    fn both() -> &'static [&'static str] {
        &[EXE_ASSET, HASH_ASSET]
    }

    fn pick(releases: &[String], current: &str) -> Option<String> {
        let json = format!("[{}]", releases.join(","));
        pick_update(json.as_bytes(), &v(current)).unwrap().map(|r| r.tag)
    }

    #[test]
    fn picks_the_highest_newer_release() {
        let releases = [release("v0.2.0", false, both()), release("v0.10.0", false, both()), release("v0.3.1", false, both())];
        assert_eq!(pick(&releases, "0.1.0").as_deref(), Some("v0.10.0"));
        let r = pick_update(format!("[{}]", releases[1]).as_bytes(), &v("0.1.0")).unwrap().unwrap();
        assert_eq!(r.exe_url, "https://github.com/x/v0.10.0/lowtide.exe");
        assert_eq!(r.sha256_url, "https://github.com/x/v0.10.0/lowtide.exe.sha256");
    }

    #[test]
    fn skips_drafts_odd_tags_and_incomplete_releases() {
        let releases = [
            release("v9.0.0", true, both()),
            release("latest-build", false, both()),
            release("v8.0.0-rc.1", false, both()),
            release("8.0.0", false, both()),
            release("v7.0.0", false, &[EXE_ASSET]),
            release("v6.0.0", false, &[HASH_ASSET]),
            release("v1.1.0", false, both()),
        ];
        assert_eq!(pick(&releases, "1.0.0").as_deref(), Some("v1.1.0"));
    }

    #[test]
    fn offers_nothing_equal_or_older() {
        let releases = [release("v1.2.0", false, both()), release("v1.1.0", false, both())];
        assert_eq!(pick(&releases, "1.2.0"), None);
        assert_eq!(pick(&releases, "1.3.0"), None);
        // A latest-build carries the last release's version plus its commit.
        assert_eq!(pick(&releases, "1.2.0+abc1234"), None);
        assert_eq!(pick(&[release("v1.2.1", false, both())], "1.2.0+abc1234").as_deref(), Some("v1.2.1"));
    }

    #[test]
    fn dev_builds_see_every_release_as_newer() {
        assert_eq!(pick(&[release("v0.1.0", false, both())], "0.0.0-dev").as_deref(), Some("v0.1.0"));
        assert_eq!(pick(&[], "0.0.0-dev"), None);
    }

    #[test]
    fn garbage_from_github_is_an_error() {
        assert!(pick_update(b"{\"message\":\"rate limited\"}", &v("1.0.0")).is_err());
    }

    #[test]
    fn reads_sha256sum_output() {
        let hex = "9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08";
        let parsed = parse_sha256_file(&format!("{hex}  lowtide.exe\n")).unwrap();
        assert_eq!(parsed[0], 0x9f);
        assert_eq!(parsed[31], 0x08);
        assert_eq!(parse_sha256_file(&format!("{}  lowtide.exe", &hex[1..])), None);
        assert_eq!(parse_sha256_file(""), None);
        assert_eq!(parse_sha256_file(&"zz".repeat(32)), None);
    }

    #[test]
    fn hashes_with_sha256() {
        // SHA-256("test")
        let expected = parse_sha256_file("9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08").unwrap();
        assert_eq!(sha256(b"test").unwrap(), expected);
    }

    #[test]
    fn checks_are_due_daily() {
        let now = UNIX_EPOCH + Duration::from_secs(1_800_000_000);
        let hours = |h: u64| Duration::from_secs(h * 3600);
        assert_eq!(next_check_delay(None, now), Duration::ZERO);
        assert_eq!(next_check_delay(Some(now - hours(25)), now), Duration::ZERO);
        assert_eq!(next_check_delay(Some(now - hours(24)), now), Duration::ZERO);
        assert_eq!(next_check_delay(Some(now - hours(20)), now), hours(4));
        // A last check "in the future" (clock moved back) does not block checks.
        assert_eq!(next_check_delay(Some(now + hours(5)), now), Duration::ZERO);
    }

    #[test]
    fn only_plain_https_urls_are_fetched() {
        assert_eq!(
            split_https_url("https://api.github.com/repos/a/b/releases?per_page=30"),
            Some(("api.github.com", "/repos/a/b/releases?per_page=30"))
        );
        assert_eq!(split_https_url("https://github.com"), Some(("github.com", "/")));
        assert_eq!(split_https_url("http://github.com/x"), None);
        assert_eq!(split_https_url("https://user@github.com/x"), None);
        assert_eq!(split_https_url("https://github.com:8443/x"), None);
    }

    /// A fresh, empty folder under %TEMP% for one test.
    fn scratch_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("lowtide-test-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn replaces_restores_and_cleans_up() {
        let dir = scratch_dir("swap");
        let exe = dir.join("lowtide.exe");
        std::fs::write(&exe, b"old").unwrap();
        replace_exe(&exe, b"new").unwrap();
        assert_eq!(std::fs::read(&exe).unwrap(), b"new");
        assert_eq!(std::fs::read(sibling(&exe, "old")).unwrap(), b"old");
        assert!(!sibling(&exe, "new").exists());

        restore_exe(&exe);
        assert_eq!(std::fs::read(&exe).unwrap(), b"old");

        std::fs::write(sibling(&exe, "old"), b"x").unwrap();
        std::fs::write(sibling(&exe, "new"), b"y").unwrap();
        cleanup_at(&exe, false);
        assert!(!sibling(&exe, "old").exists() && !sibling(&exe, "new").exists());
        assert!(exe.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn replaces_an_exe_while_it_runs() {
        let dir = scratch_dir("running");
        let exe = dir.join("lowtide.exe");
        // Any long-running system program stands in for Lowtide.
        let system = std::env::var_os("SystemRoot").map(PathBuf::from).unwrap().join("System32");
        std::fs::copy(system.join("PING.EXE"), &exe).unwrap();
        let mut child = std::process::Command::new(&exe)
            .args(["-n", "30", "127.0.0.1"])
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let result = replace_exe(&exe, b"MZ new version");
        let _ = child.kill();
        let _ = child.wait();
        result.unwrap();
        assert_eq!(std::fs::read(&exe).unwrap(), b"MZ new version");
        cleanup_at(&exe, true);
        assert!(!sibling(&exe, "old").exists(), "the stopped old exe is removed");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Talks to GitHub: `cargo test -- --ignored`.
    #[test]
    #[ignore = "network"]
    fn live_release_list_parses() {
        let found = check().unwrap();
        println!("current {VERSION}, update: {:?}", found.map(|r| r.tag));
    }

    /// Talks to GitHub: `cargo test -- --ignored`. Uses the latest build, which always exists.
    #[test]
    #[ignore = "network"]
    fn live_download_matches_its_checksum() {
        let base = format!("https://github.com/{REPO}/releases/download/latest-build");
        let release = Release {
            version: v("0.0.0"),
            tag: "latest-build".into(),
            exe_url: format!("{base}/{EXE_ASSET}"),
            sha256_url: format!("{base}/{HASH_ASSET}"),
        };
        let bytes = download_verified(&release).unwrap();
        println!("{} bytes, checksum ok", bytes.len());
    }

    #[test]
    fn leftovers_sit_next_to_the_exe() {
        assert_eq!(sibling(Path::new(r"C:\tools\lowtide.exe"), "old"), PathBuf::from(r"C:\tools\lowtide.exe.old"));
    }
}
