//! Session-only premade-Raider patch for the supplied script.
//!
//! This module intentionally does not inspect, replace, or bypass EasyAntiCheat
//! configuration. The patch is applied to the RUNNING game's memory only: the
//! executable file itself cannot be written while the game runs, because
//! Windows maps a running image read-only. Companion versions up to 2.1.2 also
//! offered an on-disk patch; that was removed in 2.1.3, and an executable
//! patched back then is still detected by `status` and can be undone for the
//! current session from its verified `.dbtb-original.bak` backup.

use dbtb_core::raider_live::{
    file_offset_to_rva, patch_bytes_for_role, patch_variant_role, EXPECTED_EXE_NAME,
    EXPECTED_FILE_SIZE, ORIGINAL_REGION_SHA1, PATCH_OFFSET,
    ROLE_GAME_DEFAULT, ROLE_RAIDER, ROLE_SURVIVOR,
};
use sha1::{Digest, Sha1};
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

fn sha1_hex(bytes: &[u8]) -> String {
    format!("{:x}", Sha1::digest(bytes))
}

fn region_bytes(path: &Path) -> Result<[u8; 4], String> {
    let mut file = File::open(path).map_err(|e| format!("Cannot open game executable: {e}"))?;
    let size = file.metadata().map_err(|e| format!("Cannot read executable metadata: {e}"))?.len();
    if size != EXPECTED_FILE_SIZE {
        return Err(format!(
            "Unsupported game executable size: {size} bytes. This patch only supports the supplied build ({EXPECTED_FILE_SIZE} bytes). No changes were made."
        ));
    }
    file.seek(SeekFrom::Start(PATCH_OFFSET)).map_err(|e| format!("Cannot seek to patch location 0x{PATCH_OFFSET:X}: {e}"))?;
    let mut bytes = [0u8; 4];
    file.read_exact(&mut bytes).map_err(|e| format!("Cannot read four bytes at patch location 0x{PATCH_OFFSET:X}: {e}"))?;
    Ok(bytes)
}

fn region_hash(path: &Path) -> Result<String, String> {
    Ok(sha1_hex(&region_bytes(path)?))
}

fn unknown_signature_text(bytes: &[u8]) -> String {
    let bytes_text = bytes.iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>().join("-");
    let hash = sha1_hex(bytes);
    format!(
        "Unsupported executable signature at offset 0x{PATCH_OFFSET:X}: bytes {bytes_text}, SHA-1 {hash}. Expected the original SHA-1 {ORIGINAL_REGION_SHA1} or one of the patch variants this companion writes (declared roles {ROLE_SURVIVOR}, {ROLE_RAIDER} or {ROLE_GAME_DEFAULT}). No changes were made."
    )
}

fn appended_path(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(suffix);
    PathBuf::from(name)
}

fn backup_path(path: &Path) -> PathBuf {
    appended_path(path, ".dbtb-original.bak")
}

fn verify_original_backup(path: &Path) -> Result<(), String> {
    let metadata = fs::metadata(path).map_err(|e| format!("Cannot read original backup: {e}"))?;
    if metadata.len() != EXPECTED_FILE_SIZE {
        return Err(format!("The existing backup has an unexpected size ({} bytes); refusing to use it.", metadata.len()));
    }
    let hash = region_hash(path)?;
    if hash != ORIGINAL_REGION_SHA1 {
        return Err("The existing backup does not match the supplied original executable signature; refusing to use it.".into());
    }
    Ok(())
}

fn validate_exe_path(path: &Path) -> Result<(), String> {
    let file_name = path.file_name().and_then(|s| s.to_str()).unwrap_or_default();
    if !file_name.eq_ignore_ascii_case(EXPECTED_EXE_NAME) {
        return Err(format!("Select {EXPECTED_EXE_NAME}; the selected file name does not match."));
    }
    if !path.is_file() {
        return Err("The selected game executable does not exist.".into());
    }
    Ok(())
}

/// Returns a human-readable status and whether the executable on disk carries
/// a patch variant, without changing anything. A patched disk executable
/// (written by a companion version up to 2.1.2 with the Raider role, or by a
/// newer version with any declared role) means every game launched from it
/// has that patch active from the start.
pub fn status(game_exe: &str) -> Result<(String, bool), String> {
    let path = Path::new(game_exe.trim());
    validate_exe_path(path)?;
    let bytes = region_bytes(path)?;
    let hash = sha1_hex(&bytes);
    let backup = backup_path(path);
    let backup_note = if backup.exists() {
        match verify_original_backup(&backup) {
            Ok(()) => format!("Verified original backup: {}", backup.display()),
            Err(e) => format!("Backup present but invalid: {e}"),
        }
    } else {
        "No original backup found.".into()
    };

    if hash == ORIGINAL_REGION_SHA1 {
        Ok((format!("Original supported executable detected. {backup_note}"), false))
    } else if let Some(role) = patch_variant_role(&bytes) {
        Ok((format!(
            "Premade role patch is present in the executable on disk (declared role: {}). A game launched from it has the patch active. {backup_note}",
            role_label(role)
        ), true))
    } else {
        Err(unknown_signature_text(&bytes))
    }
}

fn role_label(role: u8) -> &'static str {
    match role {
        ROLE_RAIDER => "Raider",
        ROLE_SURVIVOR => "Survivor",
        ROLE_GAME_DEFAULT => "Game default",
        _ => "unknown",
    }
}

// ---- live session patch (the game is RUNNING) ------------------------------
//
// Windows maps a running executable's image read-only: the file cannot be
// opened for writing (sharing violation), and even changed bytes would not
// reach the code already loaded into the process. What CAN be changed is the
// process's memory: the same four bytes, at the RVA matching the file offset,
// exactly like the FPS patch writes its hooks. The patch lives only for the
// current game session and the executable on disk stays untouched.

/// Applies the premade role patch (with the chosen declared role) to the
/// RUNNING game (session-only). Requires the on-disk executable to be a
/// supported original or a known patch variant. If the running game already
/// carries a different variant (or the original bytes), it is switched to the
/// chosen role in place.
pub fn apply_live(game_exe: &str, engine: &mut dbtb_core::Engine, role: u8) -> Result<String, String> {
    let path = Path::new(game_exe.trim());
    validate_exe_path(path)?;
    let target = patch_bytes_for_role(role);
    if patch_variant_role(&target).is_none() {
        return Err(format!(
            "Unsupported declared role {role}. Supported values: {ROLE_RAIDER} (Raider), {ROLE_SURVIVOR} (Survivor), {ROLE_GAME_DEFAULT} (game default). No changes were made."
        ));
    }
    let disk_bytes = region_bytes(path)?;
    let disk_role = patch_variant_role(&disk_bytes);
    if sha1_hex(&disk_bytes) != ORIGINAL_REGION_SHA1 && disk_role.is_none() {
        return Err(unknown_signature_text(&disk_bytes));
    }
    if disk_role == Some(role) {
        return Ok(format!(
            "The executable on disk is already patched with declared role {}; the running game has it active.",
            role_label(role)
        ));
    }
    let rva = file_offset_to_rva(path, PATCH_OFFSET)?;
    let current = engine.read_code_bytes(rva, target.len())?;
    if current == target {
        return Ok(format!(
            "The premade role patch (declared role: {}) is already active in the running game.",
            role_label(role)
        ));
    }
    if sha1_hex(&current) != ORIGINAL_REGION_SHA1 && patch_variant_role(&current).is_none() {
        return Err(format!(
            "The game's memory at the patch location does not match the original bytes or a known patch variant (SHA-1 {}); refusing to patch.",
            sha1_hex(&current)
        ));
    }
    match engine.patch_code_bytes(rva, &current, &target)? {
        dbtb_core::MemoryWriteOutcome::AlreadyMatches => unreachable!("checked above"),
        dbtb_core::MemoryWriteOutcome::Applied => Ok(format!(
            "Premade role patch applied to the running game with declared role: {}. Session-only: the executable on disk was not modified, and the patch reverts when the game closes.",
            role_label(role)
        )),
    }
}

/// Removes any patch variant from the RUNNING game's memory (session-only).
/// The original bytes come from the disk executable, or — when the disk
/// executable is itself patched — from the verified original backup beside it.
pub fn undo_live(game_exe: &str, engine: &mut dbtb_core::Engine) -> Result<String, String> {
    let path = Path::new(game_exe.trim());
    validate_exe_path(path)?;
    let disk_bytes = region_bytes(path)?;
    let disk_is_patched = patch_variant_role(&disk_bytes).is_some();
    let original_bytes = if !disk_is_patched && sha1_hex(&disk_bytes) != ORIGINAL_REGION_SHA1 {
        return Err(unknown_signature_text(&disk_bytes));
    } else if disk_is_patched {
        let backup = backup_path(path);
        verify_original_backup(&backup)?;
        region_bytes(&backup)?
    } else {
        disk_bytes
    };
    let rva = file_offset_to_rva(path, PATCH_OFFSET)?;
    let current = engine.read_code_bytes(rva, 4)?;
    if sha1_hex(&current) == ORIGINAL_REGION_SHA1 {
        return Ok("The running game already runs the original code at the patch location.".into());
    }
    if patch_variant_role(&current).is_none() {
        return Err(format!(
            "The game's memory at the patch location does not match a patch variant this companion writes (SHA-1 {}); refusing to restore.",
            sha1_hex(&current)
        ));
    }
    match engine.patch_code_bytes(rva, &current, &original_bytes)? {
        dbtb_core::MemoryWriteOutcome::AlreadyMatches => unreachable!("checked above"),
        dbtb_core::MemoryWriteOutcome::Applied => Ok(if disk_is_patched {
            format!(
                "Session role patch removed from the running game; it runs the original code until it is re-applied or restarted. The executable on disk is still patched, so the next launch has the patch active again; replace the executable with its backup ({}) to clear that.",
                backup_path(path).display()
            )
        } else {
            "Session role patch removed from the running game; it runs the original code until it is re-applied or restarted. The executable on disk was not modified.".into()
        }),
    }
}

/// Which declared role the RUNNING game's memory currently carries, if any.
pub fn live_active_role(game_exe: &str, engine: &mut dbtb_core::Engine) -> Result<Option<u8>, String> {
    let path = Path::new(game_exe.trim());
    validate_exe_path(path)?;
    let rva = file_offset_to_rva(path, PATCH_OFFSET)?;
    let bytes = engine.read_code_bytes(rva, 4)?;
    Ok(patch_variant_role(&bytes))
}

#[cfg(test)]
mod tests {
    use super::*;
    use dbtb_core::raider_live::{PATCH_BYTES, PATCHED_REGION_SHA1};

    #[test]
    fn supported_executable_size_matches_updated_script() {
        assert_eq!(EXPECTED_FILE_SIZE, 25_826_816);
    }

    #[test]
    fn patch_offset_matches_updated_script() {
        assert_eq!(PATCH_OFFSET, 0x597291);
    }

    #[test]
    fn supplied_patch_bytes_match_script_signature() {
        assert_eq!(sha1_hex(&PATCH_BYTES), PATCHED_REGION_SHA1);
    }

    #[test]
    fn backup_suffix_is_appended_to_full_exe_name() {
        let p = Path::new(r"C:\Games\DRAGON BALL THE BREAKERS.exe");
        assert!(backup_path(p).to_string_lossy().ends_with("DRAGON BALL THE BREAKERS.exe.dbtb-original.bak"));
    }

    #[test]
    fn every_declared_role_maps_to_a_known_variant() {
        for role in [ROLE_SURVIVOR, ROLE_RAIDER, ROLE_GAME_DEFAULT] {
            let bytes = patch_bytes_for_role(role);
            assert_eq!(patch_variant_role(&bytes), Some(role));
            // The variant detection is self-consistent with the SHA-1 style
            // checks: the original bytes are never mistaken for a variant.
            assert_ne!(sha1_hex(&bytes), ORIGINAL_REGION_SHA1);
        }
        // The legacy Raider-only signature stays valid for disk-patched exes
        // written by companion versions up to 2.1.2.
        assert_eq!(sha1_hex(&PATCH_BYTES), PATCHED_REGION_SHA1);
        assert_eq!(patch_variant_role(&PATCH_BYTES), Some(ROLE_RAIDER));
    }

    #[test]
    fn role_labels_cover_every_declared_role() {
        assert_eq!(role_label(ROLE_RAIDER), "Raider");
        assert_eq!(role_label(ROLE_SURVIVOR), "Survivor");
        assert_eq!(role_label(ROLE_GAME_DEFAULT), "Game default");
        assert_eq!(role_label(1), "unknown");
    }
}
