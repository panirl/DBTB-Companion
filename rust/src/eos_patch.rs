//! Reversible, offline replacement of the two supplied compatibility files:
//! the game-root `start_game.exe` launcher and the `bin` folder's
//! `EOSSDK-Win64-Shipping.dll`.
//!
//! Both replacement files are embedded in this application at build time
//! from `patch_files/`. The originals are backed up (with a recorded SHA-1
//! sidecar) before anything is changed, every copy is hash-verified, and a
//! one-click restore puts the originals back. The rest of the app treats
//! these two files as mandatory: attaching, the premade-Raider patch, the
//! region/IP features, and the display patches stay disabled
//! until both supplied files are installed.
//!
//! Like the premade-Raider patch, this module never inspects, replaces, or
//! bypasses EasyAntiCheat configuration; it only swaps two game files while
//! the game and its launcher are fully closed.

use sha1::{Digest, Sha1};
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
#[cfg(windows)]
use std::process::Command;

const GAME_EXE_NAME: &str = "DRAGON BALL THE BREAKERS.exe";
const START_GAME_NAME: &str = "start_game.exe";
const EOSSDK_NAME: &str = "EOSSDK-Win64-Shipping.dll";
const BIN_FOLDER_NAME: &str = "bin";

const START_GAME_BYTES: &[u8] = include_bytes!("../patch_files/start_game.exe");
const EOSSDK_BYTES: &[u8] = include_bytes!("../patch_files/EOSSDK-Win64-Shipping.dll");

const BACKUP_SUFFIX: &str = ".dbtb-original.bak";
const BACKUP_TMP_SUFFIX: &str = ".dbtb-original.bak.tmp";
const BACKUP_HASH_SUFFIX: &str = ".dbtb-original.sha1";
const BEFORE_RESTORE_SUFFIX: &str = ".dbtb-before-restore.bak";
const REPLACEMENT_TMP_SUFFIX: &str = ".dbtb-replacement.tmp";

#[derive(Clone, Copy, PartialEq, Eq)]
enum FileState { Missing, Replaced, NotReplaced }

#[derive(Debug)]
struct FileTarget {
    name: &'static str,
    path: PathBuf,
    bytes: &'static [u8],
    hash: String,
}

fn sha1_hex(bytes: &[u8]) -> String {
    format!("{:x}", Sha1::digest(bytes))
}

fn file_sha1(path: &Path) -> Result<String, String> {
    let mut file = File::open(path).map_err(|e| format!("Cannot open {}: {e}", path.display()))?;
    let mut hasher = Sha1::new();
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let read = file.read(&mut buffer).map_err(|e| format!("Cannot read {}: {e}", path.display()))?;
        if read == 0 { break; }
        hasher.update(&buffer[..read]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}

fn appended_path(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(suffix);
    PathBuf::from(name)
}

fn backup_path(target: &FileTarget) -> PathBuf { appended_path(&target.path, BACKUP_SUFFIX) }
fn backup_tmp_path(target: &FileTarget) -> PathBuf { appended_path(&target.path, BACKUP_TMP_SUFFIX) }
fn backup_hash_path(target: &FileTarget) -> PathBuf { appended_path(&target.path, BACKUP_HASH_SUFFIX) }
fn before_restore_path(target: &FileTarget) -> PathBuf { appended_path(&target.path, BEFORE_RESTORE_SUFFIX) }
fn replacement_tmp_path(target: &FileTarget) -> PathBuf { appended_path(&target.path, REPLACEMENT_TMP_SUFFIX) }

fn validate_exe_path(path: &Path) -> Result<(), String> {
    let file_name = path.file_name().and_then(|s| s.to_str()).unwrap_or_default();
    if !file_name.eq_ignore_ascii_case(GAME_EXE_NAME) {
        return Err(format!("Select {GAME_EXE_NAME}; the selected file name does not match."));
    }
    if !path.is_file() {
        return Err("The selected game executable does not exist.".into());
    }
    Ok(())
}

/// The launcher lives in the game root, one level above the `bin` folder that
/// contains the game executable; the EOS SDK DLL lives in the `bin` folder.
fn targets(game_exe: &Path) -> Result<[FileTarget; 2], String> {
    let bin = game_exe.parent().ok_or_else(|| "The game executable path has no parent folder.".to_string())?;
    let bin_name = bin.file_name().and_then(|n| n.to_str()).unwrap_or_default();
    if !bin_name.eq_ignore_ascii_case(BIN_FOLDER_NAME) {
        return Err(format!(
            "The game executable must be inside the game's {BIN_FOLDER_NAME} folder; {START_GAME_NAME} is located one folder above it."
        ));
    }
    let root = bin.parent().ok_or_else(|| "The bin folder has no parent folder.".to_string())?;
    Ok([
        FileTarget { name: START_GAME_NAME, path: root.join(START_GAME_NAME), bytes: START_GAME_BYTES, hash: sha1_hex(START_GAME_BYTES) },
        FileTarget { name: EOSSDK_NAME, path: bin.join(EOSSDK_NAME), bytes: EOSSDK_BYTES, hash: sha1_hex(EOSSDK_BYTES) },
    ])
}

fn state_of(target: &FileTarget) -> Result<FileState, String> {
    if !target.path.is_file() { return Ok(FileState::Missing); }
    let hash = file_sha1(&target.path)?;
    Ok(if hash == target.hash { FileState::Replaced } else { FileState::NotReplaced })
}

fn recorded_original_hash(target: &FileTarget) -> Result<String, String> {
    let path = backup_hash_path(target);
    let text = fs::read_to_string(&path)
        .map_err(|e| format!("Cannot read the recorded original hash {}: {e}", path.display()))?;
    Ok(text.trim().to_string())
}

fn verify_backup(target: &FileTarget) -> Result<(), String> {
    let backup = backup_path(target);
    let recorded = recorded_original_hash(target)?;
    let actual = file_sha1(&backup).map_err(|e| format!("Cannot open the backup {}: {e}", backup.display()))?;
    if actual != recorded {
        return Err(format!(
            "The backup {} does not match its recorded original hash; refusing to use it.",
            backup.display()
        ));
    }
    Ok(())
}

/// Returns the backup path and whether the backup already existed. A missing
/// backup is created from the current (presumed original) file and verified
/// before it is finalized.
fn ensure_backup(target: &FileTarget, current_hash: &str) -> Result<(PathBuf, bool), String> {
    let backup = backup_path(target);
    if backup.exists() && !backup.is_file() {
        return Err(format!("The backup path {} exists but is not a file; remove it and try again.", backup.display()));
    }
    if backup.is_file() {
        verify_backup(target)?;
        return Ok((backup, true));
    }

    let tmp = backup_tmp_path(target);
    if tmp.exists() {
        fs::remove_file(&tmp).map_err(|e| format!("Cannot remove the stale temporary backup {}: {e}", tmp.display()))?;
    }
    fs::copy(&target.path, &tmp)
        .map_err(|e| format!("Could not create the original backup of {}: {e}", target.path.display()))?;
    let copied = match file_sha1(&tmp) {
        Ok(hash) => hash,
        Err(e) => { let _ = fs::remove_file(&tmp); return Err(e); }
    };
    if copied != current_hash {
        let _ = fs::remove_file(&tmp);
        return Err(format!(
            "The backup copy of {} failed hash verification; nothing was changed.",
            target.name
        ));
    }
    fs::rename(&tmp, &backup).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("Could not finalize the original backup of {}: {e}", target.name)
    })?;
    fs::write(backup_hash_path(target), format!("{current_hash}\n"))
        .map_err(|e| format!("Could not record the original hash for {}: {e}", target.name))?;
    Ok((backup, false))
}

/// Stages the replacement next to the target and swaps it in atomically, so
/// a failed write cannot leave a half-written game file behind.
fn install_replacement(target: &FileTarget) -> Result<(), String> {
    let tmp = replacement_tmp_path(target);
    if tmp.exists() {
        fs::remove_file(&tmp).map_err(|e| format!("Cannot remove the staged temporary {}: {e}", tmp.display()))?;
    }
    fs::write(&tmp, target.bytes).map_err(|e| format!("Could not stage the replacement for {}: {e}", target.name))?;
    fs::rename(&tmp, &target.path).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("Could not install the replacement over {}: {e}", target.path.display())
    })
}

fn restore_original(target: &FileTarget) -> Result<String, String> {
    let backup = backup_path(target);
    if !backup.is_file() {
        return Err(format!(
            "{}: no original backup was found at {}; nothing was restored.",
            target.name, backup.display()
        ));
    }
    if target.path.is_file() {
        let current = file_sha1(&target.path).map_err(|e| format!("{}: {e}", target.name))?;
        if current != target.hash {
            return Ok(format!(
                "{}: already differs from the supplied replacement; no restoration was needed.",
                target.name
            ));
        }
    }
    verify_backup(target).map_err(|e| format!("{}: {e}", target.name))?;
    let before = before_restore_path(target);
    if target.path.is_file() && !before.exists() {
        fs::copy(&target.path, &before)
            .map_err(|e| format!("{}: could not create the safety copy of the replaced file: {e}", target.name))?;
    }
    fs::copy(&backup, &target.path).map_err(|e| format!("{}: could not restore the original: {e}", target.name))?;
    let restored = file_sha1(&target.path).map_err(|e| format!("{}: {e}", target.name))?;
    let expected = recorded_original_hash(target).map_err(|e| format!("{}: {e}", target.name))?;
    if restored != expected {
        if before.is_file() { let _ = fs::copy(&before, &target.path); }
        return Err(format!(
            "{}: restoration verification failed; the safety copy of the replaced file was retained for recovery.",
            target.name
        ));
    }
    Ok(format!(
        "{}: original restored successfully. Backup retained at {}.",
        target.name, backup.display()
    ))
}

struct AppliedFile { message: String, wrote_new: bool }

fn apply_one(target: &FileTarget) -> Result<AppliedFile, String> {
    let current = file_sha1(&target.path).map_err(|e| format!("{}: {e}", target.name))?;
    if current == target.hash {
        let backup = backup_path(target);
        let backup_note = if backup.is_file() {
            match verify_backup(target) {
                Ok(()) => format!("verified original backup at {}", backup.display()),
                Err(e) => format!("backup present but not usable: {e}"),
            }
        } else {
            "no original backup is present, so it cannot be restored later".to_string()
        };
        return Ok(AppliedFile {
            message: format!("{}: the supplied replacement file is already installed ({}).", target.name, backup_note),
            wrote_new: false,
        });
    }

    let (backup, backup_existed) = ensure_backup(target, &current)?;
    let stale_note = if backup_existed && recorded_original_hash(target).ok().as_deref() != Some(current.as_str()) {
        " (note: the existing backup is from an earlier file version; a game update may have changed the current file)".to_string()
    } else {
        String::new()
    };
    install_replacement(target)?;
    let written = file_sha1(&target.path).map_err(|e| format!("{}: {e}", target.name))?;
    if written != target.hash {
        let rollback = fs::copy(&backup, &target.path);
        return Err(match rollback {
            Ok(_) => format!(
                "{}: the written file did not match the supplied replacement; the original was restored from the backup.",
                target.name
            ),
            Err(restore_error) => format!(
                "{}: the written file did not match the supplied replacement and automatic restoration failed: {restore_error}. Keep the backup at {}.",
                target.name, backup.display()
            ),
        });
    }
    Ok(AppliedFile {
        message: format!("{}: supplied replacement installed and verified. Original backup: {}{}.", target.name, backup.display(), stale_note),
        wrote_new: true,
    })
}

fn rollback_replaced(replaced: &[&FileTarget]) -> String {
    let mut notes = Vec::new();
    for target in replaced.iter().rev() {
        match restore_original(target) {
            Ok(message) => notes.push(message),
            Err(error) => notes.push(format!("Rollback of {} failed: {error}", target.name)),
        }
    }
    notes.join("\n")
}

/// Requires the game and its launcher to be fully closed before any file is
/// touched, mirroring the premade-Raider patch rules.
#[cfg(windows)]
fn ensure_game_closed() -> Result<(), String> {
    for image in [GAME_EXE_NAME, START_GAME_NAME] {
        let output = Command::new("tasklist")
            .args(["/FI", &format!("IMAGENAME eq {image}"), "/NH"])
            .output()
            .map_err(|e| format!("Could not check whether {image} is running (tasklist): {e}"))?;
        if !output.status.success() {
            return Err(format!(
                "Windows tasklist could not determine whether {image} is running. Close it and try again."
            ));
        }
        let listing = String::from_utf8_lossy(&output.stdout).to_ascii_lowercase();
        if listing.contains(&image.to_ascii_lowercase()) {
            return Err(format!(
                "{image} is still running. Exit the game and its launcher completely before applying or restoring the compatibility files."
            ));
        }
    }
    Ok(())
}

#[cfg(not(windows))]
fn ensure_game_closed() -> Result<(), String> { Ok(()) }

/// Read-only status report plus whether both replacement files are installed.
/// The rest of the app uses the returned boolean as the mandatory gate.
pub fn status(game_exe: &str) -> Result<(String, bool), String> {
    let path = Path::new(game_exe.trim());
    validate_exe_path(path)?;
    let targets = targets(path)?;
    let mut lines: Vec<String> = Vec::new();
    let mut replaced_count = 0usize;
    for target in &targets {
        match state_of(target)? {
            FileState::Missing => lines.push(format!("{}: not found at {}.", target.name, target.path.display())),
            FileState::Replaced => {
                replaced_count += 1;
                lines.push(format!("{}: supplied replacement file installed.", target.name));
            }
            FileState::NotReplaced => lines.push(format!("{}: original file in place (not replaced).", target.name)),
        }
        let backup = backup_path(target);
        if backup.is_file() {
            lines.push(match verify_backup(target) {
                Ok(()) => format!("   Verified original backup: {}", backup.display()),
                Err(e) => format!("   Backup present but not usable: {e}"),
            });
        } else {
            lines.push("   No original backup found yet.".to_string());
        }
    }
    let applied = replaced_count == 2;
    lines.push(if applied {
        "Compatibility files fully applied: both supplied files are installed. The other features of the app are unlocked.".to_string()
    } else {
        format!(
            "Compatibility files not fully applied ({replaced_count} of 2 supplied files installed). The other features of the app remain locked until both are applied."
        )
    });
    Ok((lines.join("\n"), applied))
}

/// Applies both replacement files after backing up the originals. All-or-
/// nothing: if the second file fails, the first is rolled back.
pub fn apply(game_exe: &str) -> Result<String, String> {
    ensure_game_closed()?;
    let path = Path::new(game_exe.trim());
    validate_exe_path(path)?;
    let targets = targets(path)?;
    let mut messages: Vec<String> = Vec::new();
    let mut replaced_now: Vec<&FileTarget> = Vec::new();
    for target in &targets {
        if !target.path.is_file() {
            let rollback_note = rollback_replaced(&replaced_now);
            let base = format!(
                "{} was not found at {}; the compatibility files were not fully applied.",
                target.name, target.path.display()
            );
            return Err(if rollback_note.is_empty() {
                base
            } else {
                format!("{base}\nRolled back to the pre-patch state:\n{rollback_note}")
            });
        }
        match apply_one(target) {
            Ok(applied) => {
                messages.push(applied.message);
                if applied.wrote_new { replaced_now.push(target); }
            }
            Err(error) => {
                let rollback_note = rollback_replaced(&replaced_now);
                let base = format!("Compatibility files could not be applied: {error}");
                return Err(if rollback_note.is_empty() {
                    base
                } else {
                    format!("{base}\nRolled back to the pre-patch state:\n{rollback_note}")
                });
            }
        }
    }
    messages.push(
        "Compatibility files fully applied. The other features of the app are unlocked. No Settings.json or EasyAntiCheat files were changed.".to_string(),
    );
    Ok(messages.join("\n"))
}

/// Restores both originals from their verified backups, keeping a safety copy
/// of the replaced files. Each file is handled independently and every
/// failure is reported.
pub fn restore(game_exe: &str) -> Result<String, String> {
    ensure_game_closed()?;
    let path = Path::new(game_exe.trim());
    validate_exe_path(path)?;
    let targets = targets(path)?;
    let mut messages: Vec<String> = Vec::new();
    let mut errors: Vec<String> = Vec::new();
    for target in &targets {
        match restore_original(target) {
            Ok(message) => messages.push(message),
            Err(error) => errors.push(error),
        }
    }
    if errors.is_empty() {
        Ok(messages.join("\n"))
    } else {
        messages.push("Errors:".to_string());
        messages.extend(errors);
        Err(messages.join("\n"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn fixture_root(tag: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("dbtb_compat_test_{tag}_{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join(BIN_FOLDER_NAME)).unwrap();
        root
    }

    fn install_originals(root: &Path, launcher: &[u8], eos: &[u8]) -> String {
        fs::write(root.join(BIN_FOLDER_NAME).join(GAME_EXE_NAME), b"game executable fixture").unwrap();
        fs::write(root.join(START_GAME_NAME), launcher).unwrap();
        fs::write(root.join(BIN_FOLDER_NAME).join(EOSSDK_NAME), eos).unwrap();
        root.join(BIN_FOLDER_NAME).join(GAME_EXE_NAME).to_string_lossy().into_owned()
    }

    #[test]
    fn embedded_replacement_files_are_present() {
        assert!(START_GAME_BYTES.len() > 1000);
        assert!(EOSSDK_BYTES.len() > 1000);
        assert_eq!(START_GAME_BYTES[0], 0x4D); // 'M' of the PE 'MZ' header
        assert_eq!(EOSSDK_BYTES[0], 0x4D);
    }

    #[test]
    fn apply_installs_both_files_and_creates_verified_backups() {
        let root = fixture_root("apply");
        let exe = install_originals(&root, b"original launcher v1", b"original eos v1");

        let (text, applied) = status(&exe).unwrap();
        assert!(!applied);
        assert!(text.contains("not fully applied"));

        apply(&exe).unwrap();
        let (text, applied) = status(&exe).unwrap();
        assert!(applied);
        assert!(text.contains("fully applied"));

        assert_eq!(fs::read(root.join(START_GAME_NAME)).unwrap(), START_GAME_BYTES);
        assert_eq!(fs::read(root.join(BIN_FOLDER_NAME).join(EOSSDK_NAME)).unwrap(), EOSSDK_BYTES);

        assert_eq!(
            fs::read(appended_path(&root.join(START_GAME_NAME), BACKUP_SUFFIX)).unwrap(),
            b"original launcher v1"
        );
        assert_eq!(
            fs::read(appended_path(&root.join(BIN_FOLDER_NAME).join(EOSSDK_NAME), BACKUP_SUFFIX)).unwrap(),
            b"original eos v1"
        );
        assert!(appended_path(&root.join(START_GAME_NAME), BACKUP_HASH_SUFFIX).is_file());
        assert!(appended_path(&root.join(BIN_FOLDER_NAME).join(EOSSDK_NAME), BACKUP_HASH_SUFFIX).is_file());
    }

    #[test]
    fn apply_is_idempotent() {
        let root = fixture_root("idempotent");
        let exe = install_originals(&root, b"launcher orig", b"eos orig");
        apply(&exe).unwrap();
        let second = apply(&exe).unwrap();
        assert!(second.contains("already installed"));
        let (_, applied) = status(&exe).unwrap();
        assert!(applied);
    }

    #[test]
    fn restore_round_trips_originals() {
        let root = fixture_root("restore");
        let exe = install_originals(&root, b"launcher orig", b"eos orig");
        apply(&exe).unwrap();
        restore(&exe).unwrap();
        assert_eq!(fs::read(root.join(START_GAME_NAME)).unwrap(), b"launcher orig");
        assert_eq!(fs::read(root.join(BIN_FOLDER_NAME).join(EOSSDK_NAME)).unwrap(), b"eos orig");
        assert!(appended_path(&root.join(START_GAME_NAME), BACKUP_SUFFIX).is_file());
        let (_, applied) = status(&exe).unwrap();
        assert!(!applied);
    }

    #[test]
    fn tampered_hash_sidecar_is_refused() {
        let root = fixture_root("tamper");
        let exe = install_originals(&root, b"launcher orig", b"eos orig");
        apply(&exe).unwrap();
        let sidecar = appended_path(&root.join(START_GAME_NAME), BACKUP_HASH_SUFFIX);
        fs::write(&sidecar, "0000000000000000000000000000000000000000\n").unwrap();

        let (text, _) = status(&exe).unwrap();
        assert!(text.contains("not usable"));

        let err = restore(&exe).unwrap_err();
        assert!(err.contains("does not match its recorded original hash"));
        assert_eq!(fs::read(root.join(START_GAME_NAME)).unwrap(), START_GAME_BYTES);
    }

    #[test]
    fn missing_launcher_target_is_reported() {
        let root = fixture_root("missing");
        let exe = install_originals(&root, b"launcher", b"eos");
        fs::remove_file(root.join(START_GAME_NAME)).unwrap();
        let (_, applied) = status(&exe).unwrap();
        assert!(!applied);
        let err = apply(&exe).unwrap_err();
        assert!(err.contains("was not found"));
    }

    #[test]
    fn exe_outside_bin_folder_is_rejected() {
        let root = fixture_root("nobin");
        let exe = root.join(GAME_EXE_NAME);
        fs::write(&exe, b"game").unwrap();
        let err = targets(&exe).unwrap_err();
        assert!(err.contains("bin"));
    }

    #[test]
    fn manually_preinstalled_file_is_reported_without_backup() {
        let root = fixture_root("manual");
        let exe = install_originals(&root, b"launcher", b"eos");
        fs::write(root.join(START_GAME_NAME), START_GAME_BYTES).unwrap();
        let message = apply(&exe).unwrap();
        assert!(message.contains("already installed"));
        assert!(message.contains("no original backup is present"));
        let (_, applied) = status(&exe).unwrap();
        assert!(applied);
    }
}
