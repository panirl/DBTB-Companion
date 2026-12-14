//! GitHub-release auto-updater for DBTB Companion.
//!
//! Release feed contract (produced by `scripts/make_latest.ps1`, committed to
//! the repository's `releases/` folder by `COMMIT_RELEASE.bat`):
//!
//! - `https://raw.githubusercontent.com/{repo}/{branch}/releases/latest.json`
//!   — `{"version":"2.4.0","notes":"…","files":[{"name":"…_Portable.zip",
//!   "sha256":"…"}, …]}`
//! - the portable zip sits in the same `releases/` folder, so the updater
//!   downloads it straight from the repository without any GitHub API call
//!   (raw URLs are CDN-cached and have no unauthenticated rate limit).
//!
//! The repository and branch are baked in at build time through the
//! `DBTB_GITHUB_REPO` / `DBTB_GITHUB_BRANCH` environment variables
//! (`BUILD_RELEASE.bat` sets them; defaults below). Checking runs on a
//! background thread when "Check for updates on startup" is ticked or the
//! **Check now** button is pressed. When an update is found it is downloaded,
//! SHA-256-verified, unpacked and an apply script is staged; the UI then
//! saves the portable zip into the app folder's `releases/` subfolder,
//! launches the apply script and closes the app — the script waits, copies
//! the new files over, restarts the companion and deletes itself.

use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use std::time::Duration;

/// Hidden PowerShell run for the unpack step (real implementation in
/// `shell_tasks`); the update flow itself only runs on Windows.
#[cfg(windows)]
fn run_powershell(script: &str) -> Result<String, String> {
    crate::shell_tasks::run_powershell(script)
}

#[cfg(not(windows))]
fn run_powershell(_script: &str) -> Result<String, String> {
    Err("Updates apply on Windows".into())
}

/// GitHub repository (`owner/name`) the release feed is read from.
pub const GITHUB_REPO: &str =
    match option_env!("DBTB_GITHUB_REPO") { Some(r) => r, None => "PanIRL/DBTB-Companion" };
/// Branch the release feed is read from.
pub const GITHUB_BRANCH: &str =
    match option_env!("DBTB_GITHUB_BRANCH") { Some(b) => b, None => "main" };
/// The companion executable's name inside the portable package.
pub const EXE_NAME: &str = "DBTB Companion.exe";
/// The overlay DLL's name inside the portable package.
pub const DLL_NAME: &str = "dbtb_overlay.dll";

/// Messages streamed from the background update thread to the UI.
pub enum UpdateMsg {
    /// Progress text for the status line.
    Status(String),
    /// Everything is staged: run `bat`, keep `zip` (portable copy), report.
    Ready { bat: PathBuf, zip: PathBuf, name: String, version: String },
    /// Checking/downloading failed; the text is user-presentable.
    Failed(String),
}

/// Semantic version triple with derived ordering.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version(pub u32, pub u32, pub u32);

impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}.{}", self.0, self.1, self.2)
    }
}

/// Parses `2.3.4` / `v2.3.4` (missing parts become 0).
pub fn parse_version(text: &str) -> Option<Version> {
    let trimmed = text.trim();
    let digits = trimmed.strip_prefix(['v', 'V']).unwrap_or(trimmed);
    let mut parts = digits.split('.');
    let major = parts.next()?.trim().parse().ok()?;
    let minor = parts.next().and_then(|p| p.trim().parse().ok()).unwrap_or(0);
    let patch = parts.next().and_then(|p| p.trim().parse().ok()).unwrap_or(0);
    if parts.next().is_some() {
        return None;
    }
    Some(Version(major, minor, patch))
}

/// One release entry of `latest.json`.
pub struct ReleaseInfo {
    pub version: Version,
    /// File name of the portable zip in the repo's `releases/` folder.
    pub zip_name: String,
    /// SHA-256 (lowercase hex) when the feed provides a plausible one.
    pub sha256: Option<String>,
}

/// Extracts the value of the first `"key": "value"` string field. The feed is
/// machine-generated without escaped quotes, so a plain quote-to-quote scan
/// is enough.
pub fn json_string_field(json: &str, key: &str) -> Option<String> {
    let needle = format!("\"{key}\"");
    for (at, _) in json.match_indices(needle.as_str()) {
        let Some(value) = next_string_after_colon(json, at + needle.len()) else { continue };
        return Some(value);
    }
    None
}

/// The `(name, sha256)` pairs of the feed's files array, in feed order. Each
/// `{...}` object inside the array is parsed on its own, so the key order
/// within an object does not matter.
pub fn json_file_entries(json: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let Some(files_at) = json.find("\"files\"") else { return out };
    let after = &json[files_at..];
    let Some(open) = after.find('[') else { return out };
    let array = &after[open..];
    let Some(close) = array.find(']') else { return out };
    for object in array[..close].split('{').skip(1) {
        let Some(end) = object.find('}') else { continue };
        let object = &object[..end];
        let name = string_field_in(object, "name");
        let sha = string_field_in(object, "sha256");
        if let Some(name) = name {
            out.push((name, sha.unwrap_or_default()));
        }
    }
    out
}

fn string_field_in(scope: &str, key: &str) -> Option<String> {
    let needle = format!("\"{key}\"");
    let at = scope.find(needle.as_str())?;
    next_string_after_colon(scope, at + needle.len())
}

fn next_string_after_colon(json: &str, from: usize) -> Option<String> {
    let rest = json.get(from..)?;
    let colon = rest.find(':')?;
    let value = rest.get(colon + 1..)?;
    let quote = value.find('"')?;
    let after = value.get(quote + 1..)?;
    let end = after.find('"')?;
    Some(after[..end].to_string())
}

/// Parses the feed: version plus the portable zip entry (the first `*.zip`).
pub fn parse_latest(json: &str) -> Result<ReleaseInfo, String> {
    let version_text = json_string_field(json, "version")
        .ok_or_else(|| "latest.json has no version field".to_string())?;
    let version = parse_version(&version_text)
        .ok_or_else(|| format!("latest.json version '{}' is not numeric", version_text))?;
    let (zip_name, sha256) = json_file_entries(json).into_iter()
        .find(|(name, _)| name.to_ascii_lowercase().ends_with(".zip"))
        .ok_or_else(|| "latest.json lists no portable zip".to_string())?;
    let sha256 = sha256.to_ascii_lowercase();
    let sha256 = if sha256.len() == 64 && sha256.chars().all(|c| c.is_ascii_hexdigit()) {
        Some(sha256)
    } else {
        None
    };
    Ok(ReleaseInfo { version, zip_name, sha256 })
}

/// Raw content URL inside the repository's `releases/` folder.
pub fn raw_url(file_name: &str) -> String {
    format!("https://raw.githubusercontent.com/{GITHUB_REPO}/{GITHUB_BRANCH}/releases/{file_name}")
}

fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new().timeout_connect(Duration::from_secs(15)).build()
}

/// SHA-256 of a file as lowercase hex.
pub fn sha256_file(path: &Path) -> Result<String, String> {
    use sha2::Digest;
    let mut file = std::fs::File::open(path)
        .map_err(|e| format!("Cannot open {} ({e})", path.display()))?;
    let mut hash = sha2::Sha256::new();
    let mut buf = [0u8; 65536];
    loop {
        let read = file.read(&mut buf).map_err(|e| format!("Read {} ({e})", path.display()))?;
        if read == 0 {
            break;
        }
        hash.update(&buf[..read]);
    }
    Ok(format!("{:x}", hash.finalize()))
}

/// The folder the running executable lives in (the app folder).
pub fn exe_dir() -> Option<PathBuf> {
    std::env::current_exe().ok()?.parent().map(|p| p.to_path_buf())
}

/// Generates the apply script: wait for the companion to close, copy the new
/// files over, restart it, clean up, self-delete.
pub fn build_update_script(extract_dir: &Path, app_dir: &Path) -> String {
    let from = extract_dir.display();
    let to = app_dir.display();
    format!(
        "@echo off\r\n\
        rem DBTB Companion auto-update apply script (generated).\r\n\
        set \"FROM={from}\"\r\n\
        set \"TO={to}\"\r\n\
        timeout /t 2 /nobreak >nul\r\n\
        copy /y \"%FROM%\\{EXE_NAME}\" \"%TO%\\\" >nul\r\n\
        copy /y \"%FROM%\\{DLL_NAME}\" \"%TO%\\\" >nul\r\n\
        if exist \"%FROM%\\README.md\" copy /y \"%FROM%\\README.md\" \"%TO%\\\" >nul\r\n\
        if exist \"%FROM%\\CHANGELOG.md\" copy /y \"%FROM%\\CHANGELOG.md\" \"%TO%\\\" >nul\r\n\
        start \"\" \"%TO%\\{EXE_NAME}\"\r\n\
        rmdir /s /q \"%FROM%\" >nul 2>nul\r\n\
        del \"%~f0\" >nul 2>nul\r\n"
    )
}

/// Spawns the apply script detached (it must outlive the closing app).
#[cfg(windows)]
fn spawn_detached_cmd(script: &Path) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    std::process::Command::new("cmd")
        .args(["/C", &script.display().to_string()])
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("Cannot run the update script ({e})"))
}

#[cfg(not(windows))]
fn spawn_detached_cmd(_script: &Path) -> Result<(), String> {
    Err("Updates apply on Windows".into())
}

/// UI-side finish: stores the portable zip in the app folder's `releases/`
/// subfolder, launches the apply script. The caller closes the app afterwards.
pub fn stage_and_spawn(script: &Path, zip: &Path, name: &str) -> Result<String, String> {
    let app_dir = exe_dir().ok_or_else(|| "Cannot locate the application folder".to_string())?;
    let releases = app_dir.join("releases");
    std::fs::create_dir_all(&releases)
        .map_err(|e| format!("Cannot create the releases folder ({e})"))?;
    let kept = releases.join(name);
    std::fs::copy(zip, &kept)
        .map_err(|e| format!("Cannot save the portable copy ({e})"))?;
    spawn_detached_cmd(script)?;
    Ok(kept.display().to_string())
}

/// Downloads the portable zip into the temp folder with progress reports.
fn download_zip(agent: &ureq::Agent, release: &ReleaseInfo, tx: &Sender<UpdateMsg>)
    -> Result<PathBuf, String> {
    let url = raw_url(&release.zip_name);
    let resp = agent.get(&url).timeout(Duration::from_secs(600)).call()
        .map_err(|e| format!("Download failed ({e})"))?;
    let target = std::env::temp_dir().join(&release.zip_name);
    let mut file = std::fs::File::create(&target)
        .map_err(|e| format!("Cannot write {} ({e})", target.display()))?;
    let mut reader = resp.into_reader();
    let mut buf = [0u8; 65536];
    let mut total = 0u64;
    let mut next_report = 2_000_000u64;
    loop {
        let read = reader.read(&mut buf).map_err(|e| format!("Download interrupted ({e})"))?;
        if read == 0 {
            break;
        }
        file.write_all(&buf[..read]).map_err(|e| format!("Write failed ({e})"))?;
        total += read as u64;
        if total >= next_report {
            let _ = tx.send(UpdateMsg::Status(format!(
                "Downloading {} ({:.1} MB)…", release.zip_name, total as f64 / 1e6)));
            next_report += 2_000_000;
        }
    }
    file.flush().map_err(|e| format!("Write failed ({e})"))?;
    if total == 0 {
        return Err("Downloaded an empty file".into());
    }
    Ok(target)
}

/// Unwraps the portable zip into `%TEMP%\DBTB_update` (both root-level and
/// single-top-folder zips are accepted) via PowerShell's Expand-Archive.
fn extract_zip(zip: &Path) -> Result<PathBuf, String> {
    let out = std::env::temp_dir().join("DBTB_update");
    let _ = std::fs::remove_dir_all(&out);
    std::fs::create_dir_all(&out).map_err(|e| format!("Temp folder ({e})"))?;
    let script = format!(
        "Expand-Archive -LiteralPath '{}' -DestinationPath '{}' -Force",
        zip.display(), out.display()
    );
    run_powershell(&script)?;
    if out.join(EXE_NAME).exists() {
        return Ok(out);
    }
    // The zip might wrap everything in one top-level folder.
    if let Ok(entries) = std::fs::read_dir(&out) {
        let dirs: Vec<_> = entries.filter_map(|e| e.ok()).filter(|e| e.path().is_dir()).collect();
        if dirs.len() == 1 && dirs[0].path().join(EXE_NAME).exists() {
            return Ok(dirs[0].path());
        }
    }
    Err(format!("Update package layout unexpected (missing {EXE_NAME})"))
}

/// The whole check: feed → compare → download → verify → unpack → stage.
fn check_for_update(current: &str, tx: &Sender<UpdateMsg>) -> Result<(), String> {
    let _ = tx.send(UpdateMsg::Status(format!(
        "Checking for updates (github.com/{GITHUB_REPO})…")));
    let agent = agent();
    let resp = agent.get(&raw_url("latest.json")).timeout(Duration::from_secs(20)).call()
        .map_err(|e| format!("Release feed unreachable ({e})"))?;
    let mut json = String::new();
    resp.into_reader().take(1 << 20).read_to_string(&mut json)
        .map_err(|e| format!("Release feed read failed ({e})"))?;
    let release = parse_latest(&json)?;
    let current_v = parse_version(current).unwrap_or(Version(0, 0, 0));
    if release.version <= current_v {
        let _ = tx.send(UpdateMsg::Status(format!("Up to date (v{current}).")));
        return Ok(());
    }
    let _ = tx.send(UpdateMsg::Status(format!(
        "Update {} found — downloading…", release.version)));
    let zip_path = download_zip(&agent, &release, tx)?;
    let _ = tx.send(UpdateMsg::Status("Verifying download…".into()));
    if let Some(want) = &release.sha256 {
        let got = sha256_file(&zip_path)?;
        if got != *want {
            let _ = std::fs::remove_file(&zip_path);
            return Err("Download integrity check failed (SHA-256 mismatch)".into());
        }
    }
    let _ = tx.send(UpdateMsg::Status("Unpacking update…".into()));
    let extract_dir = extract_zip(&zip_path)?;
    let app_dir = exe_dir().ok_or_else(|| "Cannot locate the application folder".to_string())?;
    let script_path = std::env::temp_dir().join("dbtb_apply_update.bat");
    std::fs::write(&script_path, build_update_script(&extract_dir, &app_dir))
        .map_err(|e| format!("Cannot write the update script ({e})"))?;
    let _ = tx.send(UpdateMsg::Ready {
        bat: script_path,
        zip: zip_path,
        name: release.zip_name.clone(),
        version: release.version.to_string(),
    });
    Ok(())
}

/// Starts the background check; progress arrives through `tx`.
pub fn spawn_check(current_version: &'static str, tx: Sender<UpdateMsg>) {
    let _ = std::thread::Builder::new().name("dbtb-update-check".into()).spawn(move || {
        if let Err(e) = check_for_update(current_version, &tx) {
            let _ = tx.send(UpdateMsg::Failed(e));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_parse_and_order() {
        assert_eq!(parse_version("2.3.4"), Some(Version(2, 3, 4)));
        assert_eq!(parse_version("v2.3.4"), Some(Version(2, 3, 4)));
        assert_eq!(parse_version("2.10"), Some(Version(2, 10, 0)));
        assert_eq!(parse_version(" 2.3.4 "), Some(Version(2, 3, 4)));
        assert_eq!(parse_version("x.3"), None);
        assert_eq!(parse_version("2.3.4.1"), None);
        assert!(Version(2, 4, 0) > Version(2, 3, 99));
        assert!(Version(2, 3, 4) <= Version(2, 3, 4));
    }

    #[test]
    fn json_fields_found_in_any_format() {
        let pretty = "{\n  \"version\": \"2.4.0\",\n  \"notes\": \"n\",\n  \"files\": [\n    \
            { \"name\": \"DBTB_Companion_v2.4.0_Portable.zip\",\n      \"sha256\": \"AB\" },\n    \
            { \"name\": \"DBTB_Companion_v2.4.0_Setup.exe\",\n      \"sha256\": \"CD\" }\n  ]\n}";
        assert_eq!(json_string_field(pretty, "version").as_deref(), Some("2.4.0"));
        assert_eq!(json_string_field(pretty, "notes").as_deref(), Some("n"));
        let entries = json_file_entries(pretty);
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].0, "DBTB_Companion_v2.4.0_Portable.zip");
        assert_eq!(entries[0].1, "AB");
        assert_eq!(entries[1].1, "CD");
        let compact = "{\"files\":[{\"sha256\":\"XY\",\"name\":\"a.zip\"}],\"version\":\"3.0.1\"}";
        assert_eq!(json_string_field(compact, "version").as_deref(), Some("3.0.1"));
        assert_eq!(json_file_entries(compact)[0].0, "a.zip");
        assert_eq!(json_file_entries(compact)[0].1, "XY");
        assert_eq!(json_string_field("{}", "version"), None);
    }

    #[test]
    fn latest_parses_and_picks_the_zip() {
        const AB: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        const CD: &str = "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824";
        let json = format!(
            "{{ \"version\": \"2.4.0\", \"notes\": \"r\", \"files\": [\
            {{\"name\": \"DBTB_Companion_v2.4.0_Setup.exe\", \"sha256\": \"{CD}\"}}, \
            {{\"name\": \"DBTB_Companion_v2.4.0_Portable.zip\", \"sha256\": \"{AB}\"}}] }}"
        );
        let info = parse_latest(&json).expect("parses");
        assert_eq!(info.version, Version(2, 4, 0));
        assert_eq!(info.zip_name, "DBTB_Companion_v2.4.0_Portable.zip");
        assert_eq!(info.sha256.as_deref(), Some(AB));
        // A feed without usable hashes still parses (no verification).
        let plain = "{ \"version\": \"1.0\", \"files\": [{\"name\": \"p.zip\"}] }";
        let info = parse_latest(plain).expect("parses without hashes");
        assert_eq!(info.sha256, None);
        let broken = "{ \"version\": \"not-a-version\" }";
        assert!(parse_latest(broken).is_err());
        assert!(parse_latest("{ \"version\": \"1.0\" }").is_err(), "no zip listed");
    }

    #[test]
    fn raw_urls_use_the_baked_repo() {
        assert_eq!(raw_url("latest.json"),
            format!("https://raw.githubusercontent.com/{GITHUB_REPO}/{GITHUB_BRANCH}/releases/latest.json"));
    }

    #[test]
    fn sha256_known_vector() {
        let dir = std::env::temp_dir().join("dbtb_sha_test");
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("abc.txt");
        std::fs::write(&p, b"abc").unwrap();
        assert_eq!(sha256_file(&p).unwrap(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }

    #[test]
    fn update_script_copies_restarts_and_self_deletes() {
        let s = build_update_script(Path::new("C:\\Temp\\DBTB_update"), Path::new("C:\\Apps\\DBTB Companion"));
        assert!(s.contains("set \"FROM=C:\\Temp\\DBTB_update\""));
        assert!(s.contains("set \"TO=C:\\Apps\\DBTB Companion\""));
        assert!(s.contains("copy /y \"%FROM%\\DBTB Companion.exe\" \"%TO%\\\" >nul"));
        assert!(s.contains("copy /y \"%FROM%\\dbtb_overlay.dll\" \"%TO%\\\" >nul"));
        assert!(s.contains("start \"\" \"%TO%\\DBTB Companion.exe\""));
        assert!(s.contains("del \"%~f0\""));
        assert!(s.ends_with('\n') && s.contains("\r\n"), "CRLF line endings for cmd");
    }

    #[test]
    fn exe_dir_points_at_the_binaries_folder() {
        let dir = exe_dir().expect("current_exe exists in tests");
        assert!(dir.is_dir());
    }
}
