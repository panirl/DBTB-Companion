//! Shared constants for the premade Raider patch and the file-offset → RVA
//! mapping needed to apply the same four bytes to the RUNNING game.
//!
//! The disk patch (see the app's `raider_patch` module) writes at a file
//! offset of the executable on disk. A live session patch has to target the
//! same instruction inside the running process, where the image is mapped at
//! its virtual address: RVA = section.VirtualAddress + (file_offset −
//! section.PointerToRawData). Parsing the PE section table from the on-disk
//! executable gives that mapping without touching the game process, which is
//! why this module is cross-platform and unit-testable on Linux.
//!
//! Like the disk patch, this module does not inspect, replace, or bypass
//! EasyAntiCheat configuration; it only knows the byte signature of the
//! supplied build.

use std::path::Path;

/// Exact size of the supported executable; anything else is a different build.
pub const EXPECTED_FILE_SIZE: u64 = 25_826_816;
/// File offset of the four patched bytes inside the supported executable.
pub const PATCH_OFFSET: u64 = 0x597291;
/// Patched bytes: `mov r9b, 2` followed by a single-byte `nop`.
pub const PATCH_BYTES: [u8; 4] = [0x41, 0xB1, 0x02, 0x90];
/// SHA-1 of the original four bytes at `PATCH_OFFSET`.
pub const ORIGINAL_REGION_SHA1: &str = "82b04693c11c84bf6406e598aec995eb320cdf81";
/// SHA-1 of the patched four bytes at `PATCH_OFFSET`.
pub const PATCHED_REGION_SHA1: &str = "78604d97fcaba5835bb1a2636625e9e35ce6bcb7";
/// Exact image name of the supported game executable.
pub const EXPECTED_EXE_NAME: &str = "DRAGON BALL THE BREAKERS.exe";

/// Declared-role values the premade patch writes into the role argument of
/// the premade members' queue request. `0` is what a player the game will
/// never flex sends (Survivor), `2` is the Raider declaration, and `3` is the
/// game's own flex value (the server may pick the player as Raider). The
/// host cannot declare a role at all — the game's host command carries none —
/// so the choice only affects premade members running this patch.
pub const ROLE_SURVIVOR: u8 = 0;
pub const ROLE_RAIDER: u8 = 2;
pub const ROLE_GAME_DEFAULT: u8 = 3;

/// Builds the patched bytes for a declared role: `mov r9b, <role>` followed
/// by a single-byte `nop` (the same shape the original Raider patch wrote,
/// with the immediate made selectable).
pub fn patch_bytes_for_role(role: u8) -> [u8; 4] {
    [0x41, 0xB1, role, 0x90]
}

/// If `bytes` are one of the patch variants this companion writes (any
/// supported declared role), returns the declared role; otherwise `None`.
/// The original instruction (`cmovbe r9d, ecx`) and arbitrary other values
/// are rejected so a stale or foreign byte pattern is never mistaken for a
/// patch.
pub fn patch_variant_role(bytes: &[u8]) -> Option<u8> {
    if bytes.len() == 4
        && bytes[0] == 0x41
        && bytes[1] == 0xB1
        && bytes[3] == 0x90
        && matches!(bytes[2], ROLE_SURVIVOR | ROLE_RAIDER | ROLE_GAME_DEFAULT)
    {
        Some(bytes[2])
    } else {
        None
    }
}

/// Maps a file offset of the on-disk executable to its RVA (relative virtual
/// address) by parsing the PE section table. The offset must fall inside one
/// section's raw data; headers and padding between sections have no image
/// mapping and are rejected.
pub fn file_offset_to_rva(exe_path: &Path, offset: u64) -> Result<u64, String> {
    let file = std::fs::File::open(exe_path)
        .map_err(|e| format!("Cannot open game executable for PE parsing: {e}"))?;
    // The DOS header, PE signature, COFF header, optional header and the
    // section table all live in the first pages of the image; 16 KB covers
    // every realistic header layout (up to 96 sections × 40 bytes).
    let mut header = vec![0u8; 0x4000];
    use std::io::{Read, Seek, SeekFrom};
    let mut file = file;
    let read = file
        .read(&mut header)
        .and_then(|_| {
            file.seek(SeekFrom::Start(0))?;
            file.read_exact(&mut header)
        })
        .map_err(|e| format!("Cannot read the executable's PE headers: {e}"));
    let _ = read;

    let u16_at = |off: usize| -> Result<u16, String> {
        header.get(off..off + 2)
            .map(|b| u16::from_le_bytes([b[0], b[1]]))
            .ok_or_else(|| "Truncated PE headers".to_string())
    };
    let u32_at = |off: usize| -> Result<u32, String> {
        header.get(off..off + 4)
            .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
            .ok_or_else(|| "Truncated PE headers".to_string())
    };

    let e_lfanew = u32_at(0x3C)? as usize;
    let signature = u32_at(e_lfanew).map_err(|_| "Truncated PE headers".to_string())?;
    if signature != 0x0000_4550 {
        return Err("The selected file is not a PE executable (missing PE signature).".into());
    }
    let number_of_sections = u16_at(e_lfanew + 6)? as usize;
    let size_of_optional_header = u16_at(e_lfanew + 20)? as usize;
    let section_table = e_lfanew + 24 + size_of_optional_header;

    for index in 0..number_of_sections {
        let entry = section_table + index * 40;
        let virtual_address = u32_at(entry + 12)? as u64;
        let size_of_raw_data = u32_at(entry + 16)? as u64;
        let pointer_to_raw_data = u32_at(entry + 20)? as u64;
        if pointer_to_raw_data == 0 || size_of_raw_data == 0 {
            continue; // BSS-like or unloaded section: no raw data mapping.
        }
        if offset >= pointer_to_raw_data && offset < pointer_to_raw_data + size_of_raw_data {
            return Ok(virtual_address + (offset - pointer_to_raw_data));
        }
    }
    Err(format!(
        "Patch offset 0x{offset:X} is not covered by any PE section of this executable."
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    /// Builds a minimal but structurally valid PE image: DOS header with
    /// e_lfanew, PE signature, COFF header with two sections, a 0xF0-byte
    /// optional header, and a two-entry section table. The `.text` raw window
    /// is sized large enough to cover the real patch offset.
    fn write_fake_pe(path: &Path) {
        let mut image = vec![0u8; 0x605000];
        // DOS header: 'MZ' and e_lfanew = 0x80.
        image[0] = b'M';
        image[1] = b'Z';
        image[0x3C..0x40].copy_from_slice(&0x80u32.to_le_bytes());
        // PE signature.
        image[0x80..0x84].copy_from_slice(&0x0000_4550u32.to_le_bytes());
        // COFF header: machine, 2 sections, timestamps..., size of optional header 0xF0.
        image[0x84..0x86].copy_from_slice(&0x8664u16.to_le_bytes());
        image[0x86..0x88].copy_from_slice(&2u16.to_le_bytes());
        image[0x94..0x96].copy_from_slice(&0xF0u16.to_le_bytes());
        // Section 0 ".text": VirtualSize 0x5F8000, VA 0x1000, raw 0x600000 @ 0x400.
        let text = 0x80 + 24 + 0xF0;
        image[text + 12..text + 16].copy_from_slice(&0x1000u32.to_le_bytes());
        image[text + 16..text + 20].copy_from_slice(&0x600000u32.to_le_bytes());
        image[text + 20..text + 24].copy_from_slice(&0x400u32.to_le_bytes());
        // Section 1 ".rdata": VA 0x610000, raw 0x1000 @ 0x604000.
        let rdata = text + 40;
        image[rdata + 12..rdata + 16].copy_from_slice(&0x610000u32.to_le_bytes());
        image[rdata + 16..rdata + 20].copy_from_slice(&0x1000u32.to_le_bytes());
        image[rdata + 20..rdata + 24].copy_from_slice(&0x604000u32.to_le_bytes());
        let mut file = std::fs::File::create(path).unwrap();
        file.write_all(&image).unwrap();
    }

    #[test]
    fn file_offset_maps_into_section_virtual_address() {
        let dir = std::env::temp_dir().join("dbtb-raider-live-test");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("fake.exe");
        write_fake_pe(&path);
        // Start of .text raw data maps to the section's virtual address.
        assert_eq!(file_offset_to_rva(&path, 0x400).unwrap(), 0x1000);
        // The real patch offset (inside .text) keeps its distance into the section.
        assert_eq!(
            file_offset_to_rva(&path, PATCH_OFFSET).unwrap(),
            0x1000 + (PATCH_OFFSET - 0x400)
        );
        // The .rdata window maps into its own virtual address.
        assert_eq!(file_offset_to_rva(&path, 0x604000).unwrap(), 0x610000);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn unmapped_offsets_are_rejected() {
        let dir = std::env::temp_dir().join("dbtb-raider-live-test-2");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("fake.exe");
        write_fake_pe(&path);
        // Header padding before the first section's raw data has no mapping.
        assert!(file_offset_to_rva(&path, 0x200).is_err());
        // The padding between the two raw-data windows is unmapped.
        assert!(file_offset_to_rva(&path, 0x601000).is_err());
        // Beyond the last section as well.
        assert!(file_offset_to_rva(&path, 0x605000).is_err());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn patch_variants_cover_every_declared_role() {
        for role in [ROLE_SURVIVOR, ROLE_RAIDER, ROLE_GAME_DEFAULT] {
            let bytes = patch_bytes_for_role(role);
            assert_eq!(patch_variant_role(&bytes), Some(role));
        }
    }

    #[test]
    fn patch_variant_shape_is_mov_r9b_plus_nop() {
        for role in [ROLE_SURVIVOR, ROLE_RAIDER, ROLE_GAME_DEFAULT] {
            let bytes = patch_bytes_for_role(role);
            assert_eq!(&bytes[0..2], &[0x41, 0xB1]);
            assert_eq!(bytes[2], role);
            assert_eq!(bytes[3], 0x90);
        }
    }

    #[test]
    fn unknown_role_values_and_other_bytes_are_rejected() {
        // A role the companion never declares must not be mistaken for a patch.
        assert_eq!(patch_variant_role(&[0x41, 0xB1, 0x01, 0x90]), None);
        assert_eq!(patch_variant_role(&[0x41, 0xB1, 0xFF, 0x90]), None);
        // The original instruction (cmovbe r9d, ecx) is not a patch variant.
        assert_eq!(patch_variant_role(&[0x44, 0x0F, 0x46, 0xC9]), None);
        // Wrong opcode, wrong register byte, wrong trailing byte.
        assert_eq!(patch_variant_role(&[0x42, 0xB1, 0x02, 0x90]), None);
        assert_eq!(patch_variant_role(&[0x41, 0xB2, 0x02, 0x90]), None);
        assert_eq!(patch_variant_role(&[0x41, 0xB1, 0x02, 0x91]), None);
        assert_eq!(patch_variant_role(&[0x41, 0xB1, 0x02]), None);
    }

    #[test]
    fn legacy_raider_bytes_are_the_role2_variant() {
        assert_eq!(PATCH_BYTES, patch_bytes_for_role(ROLE_RAIDER));
    }
}
