//! Shell-level install tasks: desktop shortcut and per-user autostart. The
//! command builders are pure and unit-tested; the executors are Windows-only
//! and return the user-presentable status shown in the UI.
//!
//! Notes on the two tasks:
//!
//! - **Desktop shortcut** — a classic `WScript.Shell` `.lnk` on the current
//!   user's desktop (PowerShell resolves the right desktop even under
//!   OneDrive folder redirection).
//! - **Start with Windows** — a per-user `HKCU\...\Run` value that launches
//!   the companion minimized (`/DBTB_AUTOSTART=1`); together with the
//!   existing *Auto-attach when the game runs* behaviour this is the sane,
//!   sanctioned way to "run when Breakers runs" — Windows has no supported
//!   process-start launch trigger short of WMI event subscriptions, which
//!   antivirus tools routinely flag.

use std::path::Path;

/// Shortcut / autostart value name shown to the user.
pub const SHORTCUT_NAME: &str = "DBTB Companion";
/// Command-line flag the companion uses to detect an autostart launch.
pub const AUTOSTART_FLAG: &str = "/DBTB_AUTOSTART=1";
const RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";

/// PowerShell single-quoted literal (doubles embedded single quotes).
pub fn ps_quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', "''"))
}

/// The autostart command line: launch the companion minimized.
pub fn run_key_value(exe: &Path) -> String {
    format!("\"{}\" {AUTOSTART_FLAG}", exe.display())
}

/// `reg.exe` arguments that add (or remove) the autostart value.
pub fn run_key_args(exe: &Path, enable: bool) -> Vec<String> {
    if enable {
        vec![
            "add".into(), RUN_KEY.into(), "/v".into(), SHORTCUT_NAME.into(),
            "/t".into(), "REG_SZ".into(), "/d".into(), run_key_value(exe), "/f".into(),
        ]
    } else {
        vec!["delete".into(), RUN_KEY.into(), "/v".into(), SHORTCUT_NAME.into(), "/f".into()]
    }
}

/// PowerShell that creates or removes the desktop `.lnk`.
pub fn desktop_shortcut_powershell(exe: &Path, create: bool) -> String {
    let exe_q = ps_quote(&exe.display().to_string());
    let dir_q = ps_quote(&exe.parent().map(|p| p.display().to_string()).unwrap_or_default());
    if create {
        format!(
            "$d=[Environment]::GetFolderPath('Desktop'); \
             $s=(New-Object -ComObject WScript.Shell).CreateShortcut((Join-Path $d '{SHORTCUT_NAME}.lnk')); \
             $s.TargetPath={exe_q}; $s.WorkingDirectory={dir_q}; $s.IconLocation=({exe_q}+',0'); \
             $s.Save(); Write-Output created"
        )
    } else {
        format!(
            "$p=Join-Path ([Environment]::GetFolderPath('Desktop')) '{SHORTCUT_NAME}.lnk'; \
             if (Test-Path $p) {{ Remove-Item $p -Force; Write-Output removed }} \
             else {{ Write-Output absent }}"
        )
    }
}

/// Runs a PowerShell one-liner hidden, returning trimmed stdout.
#[cfg(windows)]
pub fn run_powershell(script: &str) -> Result<String, String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let out = std::process::Command::new("powershell")
        .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", script])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("powershell: {e}"))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(if stderr.is_empty() {
            format!("powershell exited with {}", out.status.code().unwrap_or(-1))
        } else {
            stderr
        });
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// Creates or removes the desktop shortcut, returning status text.
#[cfg(windows)]
pub fn set_desktop_shortcut(exe: &Path, create: bool) -> Result<String, String> {
    let out = run_powershell(&desktop_shortcut_powershell(exe, create))?;
    Ok(match out.as_str() {
        "created" => "Desktop shortcut created.".into(),
        "removed" => "Desktop shortcut removed.".into(),
        "absent" => "There was no desktop shortcut.".into(),
        other => format!("Desktop shortcut: {other}"),
    })
}

#[cfg(not(windows))]
pub fn set_desktop_shortcut(_exe: &Path, _create: bool) -> Result<String, String> {
    Err("Available on Windows".into())
}

/// Adds or removes the per-user autostart value, returning status text.
#[cfg(windows)]
pub fn set_run_key(exe: &Path, enable: bool) -> Result<String, String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let out = std::process::Command::new("reg")
        .args(run_key_args(exe, enable))
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("reg.exe: {e}"))?;
    if enable && !out.status.success() {
        return Err(format!(
            "Autostart registration failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    // `reg delete` also fails when the value was already gone — fine.
    Ok(if enable {
        "Starts with Windows (minimized); attaches as soon as the game runs.".into()
    } else {
        "Windows autostart removed.".into()
    })
}

#[cfg(not(windows))]
pub fn set_run_key(_exe: &Path, _enable: bool) -> Result<String, String> {
    Err("Available on Windows".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn windows_path(s: &str) -> PathBuf {
        #[cfg(windows)]
        { PathBuf::from(s) }
        #[cfg(not(windows))]
        { PathBuf::from(s.replace('\\', "/")) }
    }
    use std::path::PathBuf;

    #[test]
    fn ps_quote_doubles_embedded_quotes() {
        assert_eq!(ps_quote("C:\\Apps\\DBTB Companion"), "'C:\\Apps\\DBTB Companion'");
        assert_eq!(ps_quote("O'Brien's dir"), "'O''Brien''s dir'");
    }

    #[test]
    fn run_key_value_points_at_exe_with_flag() {
        let v = run_key_value(&windows_path("C:\\Apps\\DBTB Companion\\DBTB Companion.exe"));
        assert!(v.contains("DBTB Companion.exe\""));
        assert!(v.ends_with(AUTOSTART_FLAG));
    }

    #[test]
    fn run_key_args_add_and_delete() {
        let exe = windows_path("C:\\Apps\\DBTB Companion\\DBTB Companion.exe");
        let add = run_key_args(&exe, true);
        assert_eq!(add[0], "add");
        assert!(add.iter().any(|a| a == "HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Run"));
        assert!(add.windows(2).any(|w| w[0] == "/d" && w[1].contains("DBTB Companion.exe")));
        assert!(add.contains(&"/f".to_string()));
        let del = run_key_args(&exe, false);
        assert_eq!(del[0], "delete");
        assert!(del.iter().any(|a| a == SHORTCUT_NAME));
    }

    #[test]
    fn shortcut_script_targets_the_exe() {
        let exe = windows_path("C:\\Apps\\DBTB Companion\\DBTB Companion.exe");
        let create = desktop_shortcut_powershell(&exe, true);
        assert!(create.contains("GetFolderPath('Desktop')"));
        assert!(create.contains("CreateShortcut"));
        assert!(create.contains("DBTB Companion.exe"));
        assert!(create.contains("DBTB Companion.lnk"));
        assert!(create.contains(".Save()"));
        let remove = desktop_shortcut_powershell(&exe, false);
        assert!(remove.contains("Remove-Item"));
        assert!(!remove.contains("CreateShortcut"));
    }
}
