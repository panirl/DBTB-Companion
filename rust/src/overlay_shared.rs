//! Shared overlay state block, compiled into BOTH the companion application
//! and the injected overlay DLL. The app includes it as a normal module; the
//! DLL includes it through `#[path]`, so both binaries always agree on the
//! exact layout below. Protocol layout version 3.
//!
//! Writer discipline (each field has exactly one writer; aligned `u32`/`u64`
//! stores are single atomic writes on x86-64, so no locking is required):
//!
//! - App writes: `app_heartbeat` (a dedicated heartbeat thread — it must keep
//!   beating while UI dialogs block the main loop), `corner`, `hotkey_*`,
//!   `attached`, `lock_enabled`, `raider_applied`, `ultrawide_enabled`,
//!   `fps_enabled`, `fps_mode`, `quick_mask`, `compat_installed`,
//!   `region_index`, `region_text`, `live_text`, `custom_ip`,
//!   `overlay_enabled`, `cmd_tail` (consumes the command queue).
//! - DLL writes: `dll_heartbeat`, `dll_fps`, `full_open`, `mouse_unlocked`,
//!   `cmd_head` (produces commands), `cmds`, `dll_error`, `dll_version`.
//!
//! The command queue is a ring of `CMD_QUEUE_LEN` entries: the DLL advances
//! `cmd_head` after writing an entry, the app processes entries up to `head`
//! and advances `cmd_tail`. Both sides tolerate the other being absent.
//!
//! Eject protocol (`overlay_enabled`): the app keeps it at 1 while the
//! Enable-overlay tick is on. The DLL frees the game's mouse for the whole
//! time it reads 1; when it reads 0 after having seen 1 (untick or app
//! closing), or when the app heartbeat goes stale (crash / process gone), the
//! DLL disables its cursor hooks and unloads itself from the game.

/// Named shared section both processes map. The app creates it at startup;
/// the DLL opens it after injection.
pub const SECTION_NAME: &str = "Local\\DBTBCompanionOverlayHud";

/// Layout magic, checked by both sides before trusting the block.
pub const MAGIC: u32 = 0x4442_5448; // "DBTH"
/// Current protocol layout version. Bump whenever the struct changes.
pub const LAYOUT_VERSION: u32 = 3;

/// Quick status shows the live region line (`quick_mask` bit).
pub const QUICK_LIVE_REGION: u32 = 1 << 0;
/// Quick status shows the Raider patch state (`quick_mask` bit).
pub const QUICK_RAIDER: u32 = 1 << 1;
/// Quick status shows the FPS unlock setting (`quick_mask` bit).
pub const QUICK_FPS_MODE: u32 = 1 << 2;
/// Quick status shows the DLL-measured FPS counter (`quick_mask` bit).
pub const QUICK_FPS_COUNTER: u32 = 1 << 3;
/// All quick status items together.
pub const QUICK_ALL: u32 =
    QUICK_LIVE_REGION | QUICK_RAIDER | QUICK_FPS_MODE | QUICK_FPS_COUNTER;

/// Overlay anchored at the top-left screen corner.
pub const CORNER_TOP_LEFT: u32 = 0;
/// Overlay anchored at the top-right screen corner.
pub const CORNER_TOP_RIGHT: u32 = 1;
/// Overlay anchored at the bottom-left screen corner.
pub const CORNER_BOTTOM_LEFT: u32 = 2;
/// Overlay anchored at the bottom-right screen corner.
pub const CORNER_BOTTOM_RIGHT: u32 = 3;

/// No pending command.
pub const CMD_NONE: u32 = 0;
/// Select the previous region (wraps around).
pub const CMD_REGION_PREV: u32 = 1;
/// Select the next region (wraps around).
pub const CMD_REGION_NEXT: u32 = 2;
/// Apply the currently selected region/custom IP.
pub const CMD_APPLY_IP: u32 = 3;
/// Undo the applied IP and restore the game's original region.
pub const CMD_UNDO_IP: u32 = 4;
/// Store `arg_ip` as the custom IPv4 string.
pub const CMD_SET_CUSTOM_IP: u32 = 5;
/// Toggle the ultrawide patch.
pub const CMD_TOGGLE_ULTRAWIDE: u32 = 6;
/// Toggle the FPS patch.
pub const CMD_TOGGLE_FPS: u32 = 7;
/// Set the FPS patch multiplier to `arg_u32` (120 or 240).
pub const CMD_SET_FPS_MODE: u32 = 8;
/// Apply the premade role patch: declare Raider in premade queues.
pub const CMD_RAIDER_APPLY: u32 = 9;
/// Undo the premade role patch: back to the unpatched Survivor default.
pub const CMD_RAIDER_RESTORE: u32 = 10;
/// Apply the FPS lock with `arg_u32` as the mode (120 or 240): re-patches
/// with the new multiplier when the patch is already enabled, enables it
/// otherwise. Additive command — old apps without it simply ignore it, so
/// the layout version stays at 3 (the struct itself is unchanged).
pub const CMD_APPLY_FPS: u32 = 11;

/// Hotkey modifier bits published by the app, read by the DLL.
pub const MOD_CTRL: u32 = 1;
pub const MOD_SHIFT: u32 = 2;
pub const MOD_ALT: u32 = 4;

/// Number of queued command slots.
pub const CMD_QUEUE_LEN: usize = 16;

/// One queued command from the DLL to the app.
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct CmdEntry {
    /// One of the `CMD_*` constants.
    pub cmd: u32,
    /// Scalar argument (`CMD_SET_FPS_MODE`).
    pub arg_u32: u32,
    /// NUL-terminated IPv4 string argument (`CMD_SET_CUSTOM_IP`).
    pub arg_ip: [u8; 16],
}

impl CmdEntry {
    /// Zeroed entry, used for the constant queue init.
    pub const ZERO: CmdEntry = CmdEntry { cmd: CMD_NONE, arg_u32: 0, arg_ip: [0; 16] };
}

/// The complete shared block. Field order is fixed; do not reorder.
#[repr(C)]
pub struct OverlayBlock {
    /// `MAGIC`; set by the app when the section is created.
    pub magic: u32,
    /// `LAYOUT_VERSION`; set by the app when the section is created.
    pub layout_version: u32,
    /// Incremented ~10x/second by the app; the DLL hides itself when stale.
    pub app_heartbeat: u64,
    /// Incremented every rendered frame by the DLL; the app uses it for the
    /// live status line.
    pub dll_heartbeat: u64,
    /// Present frames per second measured by the DLL (updated twice a second).
    pub dll_fps: u32,
    /// 1 while the full panel is open (DLL-owned mirror for the app status).
    pub full_open: u32,
    /// 1 while the DLL has unlocked the mouse (full panel interactive).
    pub mouse_unlocked: u32,
    /// Which screen corner the panel slides out of (`CORNER_*`).
    pub corner: u32,
    /// Hotkey virtual-key code the DLL polls in-game.
    pub hotkey_vk: i32,
    /// `MOD_*` bits required alongside the hotkey key.
    pub hotkey_mods: u32,
    /// 1 while the app is attached to the game process.
    pub attached: u32,
    /// 1 while the region lock is on.
    pub lock_enabled: u32,
    /// 1 while the premade Raider patch is applied on disk.
    pub raider_applied: u32,
    /// 1 while the ultrawide patch is enabled.
    pub ultrawide_enabled: u32,
    /// 1 while the FPS patch is enabled.
    pub fps_enabled: u32,
    /// Current FPS patch multiplier (120 or 240).
    pub fps_mode: u32,
    /// Which items the quick status banner shows (`QUICK_*` bits).
    pub quick_mask: u32,
    /// 1 while the compatibility files are installed on disk.
    pub compat_installed: u32,
    /// Selected region index (0-2 presets, 3 = custom IPv4).
    pub region_index: u32,
    /// Selected region label, NUL-terminated ASCII.
    pub region_text: [u8; 64],
    /// Live region label ("what the game is on right now"), NUL-terminated.
    pub live_text: [u8; 64],
    /// Custom IPv4 string, NUL-terminated ASCII.
    pub custom_ip: [u8; 16],
    /// Ring head written by the DLL (number of enqueued commands ever).
    pub cmd_head: u32,
    /// Ring tail advanced by the app after processing.
    pub cmd_tail: u32,
    /// The ring buffer itself.
    pub cmds: [CmdEntry; CMD_QUEUE_LEN],
    /// Last DLL-side error string, NUL-terminated ASCII.
    pub dll_error: [u8; 128],
    /// DLL version string, NUL-terminated ASCII.
    pub dll_version: [u8; 16],
    /// 1 while the app's Enable-overlay tick is on. App-written. The DLL
    /// frees the game's mouse for the whole time it reads 1 and ejects itself
    /// when it drops back to 0 (see the eject protocol in the module docs).
    pub overlay_enabled: u32,
}

impl Default for OverlayBlock {
    fn default() -> Self {
        Self {
            magic: MAGIC,
            layout_version: LAYOUT_VERSION,
            app_heartbeat: 0,
            dll_heartbeat: 0,
            dll_fps: 0,
            full_open: 0,
            mouse_unlocked: 0,
            corner: CORNER_TOP_LEFT,
            hotkey_vk: 0x78,
            hotkey_mods: MOD_CTRL | MOD_SHIFT,
            attached: 0,
            lock_enabled: 0,
            raider_applied: 0,
            ultrawide_enabled: 0,
            fps_enabled: 0,
            fps_mode: 120,
            quick_mask: QUICK_ALL,
            compat_installed: 0,
            region_index: 1,
            region_text: [0; 64],
            live_text: [0; 64],
            custom_ip: [0; 16],
            cmd_head: 0,
            cmd_tail: 0,
            cmds: [CmdEntry::ZERO; CMD_QUEUE_LEN],
            dll_error: [0; 128],
            dll_version: [0; 16],
            overlay_enabled: 0,
        }
    }
}

impl OverlayBlock {
    /// Bytes of the shared section.
    pub const SIZE: usize = core::mem::size_of::<OverlayBlock>();

    /// Writes `value` into a fixed string field as ASCII, NUL-terminated and
    /// always leaving at least one NUL at the end. Interior NULs are written
    /// as-is (the reader stops at the first).
    pub fn write_fixed(buf: &mut [u8], value: &str) {
        let capacity = buf.len().saturating_sub(1);
        for (dst, byte) in buf.iter_mut().zip(value.bytes()) {
            *dst = if byte == 0 { b'?' } else { byte };
        }
        for extra in buf.iter_mut().skip(value.len().min(capacity)) {
            *extra = 0;
        }
        buf[buf.len() - 1] = 0;
    }

    /// Reads a fixed string field up to its first NUL as UTF-8 (lossy).
    pub fn read_fixed(buf: &[u8]) -> String {
        let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
        String::from_utf8_lossy(&buf[..end]).into_owned()
    }

    /// Reads the ring slot for a given absolute index. Used by the app's
    /// command drain; dead in the DLL build, hence the allow.
    #[allow(dead_code)]
    pub fn cmd_slot(&self, index: u32) -> CmdEntry {
        self.cmds[(index as usize) % CMD_QUEUE_LEN]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn write_read_roundtrip() {
        let mut buf = [0u8; 64];
        OverlayBlock::write_fixed(&mut buf, "Osaka [JP] - 1.112.102.0");
        assert_eq!(OverlayBlock::read_fixed(&buf), "Osaka [JP] - 1.112.102.0");
        assert_eq!(buf[24], 0);
    }

    #[test]
    fn write_truncates_and_terminates() {
        let mut buf = [0u8; 16];
        OverlayBlock::write_fixed(&mut buf, "0123456789ABCDEF0123456789");
        assert_eq!(OverlayBlock::read_fixed(&buf), "0123456789ABCDE");
        assert_eq!(buf[15], 0);
    }

    #[test]
    fn write_replaces_interior_nuls() {
        let mut buf = [0u8; 8];
        OverlayBlock::write_fixed(&mut buf, "a\0b");
        assert_eq!(OverlayBlock::read_fixed(&buf), "a?b");
    }

    #[test]
    fn default_block_is_valid_for_both_sides() {
        let block = OverlayBlock::default();
        assert_eq!(block.magic, MAGIC);
        assert_eq!(block.layout_version, LAYOUT_VERSION);
        assert_eq!(block.cmd_head, 0);
        assert_eq!(block.cmd_tail, 0);
        assert_eq!(block.quick_mask, QUICK_ALL);
        assert_eq!(block.compat_installed, 0);
        assert_eq!(block.overlay_enabled, 0);
        assert!(block.cmds.iter().all(|c| c.cmd == CMD_NONE));
    }

    #[test]
    fn quick_mask_bits_are_distinct() {
        let bits = [QUICK_LIVE_REGION, QUICK_RAIDER, QUICK_FPS_MODE, QUICK_FPS_COUNTER];
        assert_eq!(bits.iter().sum::<u32>(), QUICK_ALL);
        assert!(bits.iter().all(|b| b.is_power_of_two()));
    }

    #[test]
    fn cmd_ring_wraps_consistently() {
        let mut block = OverlayBlock::default();
        for index in 0..(CMD_QUEUE_LEN as u32 * 2 + 5) {
            block.cmds[(index as usize) % CMD_QUEUE_LEN].cmd = index % 8 + 1;
            block.cmd_head = index + 1;
            // The app sees any head > tail as pending work.
            assert!(block.cmd_head > block.cmd_tail);
            let entry = block.cmd_slot(index);
            assert_eq!(entry.cmd, index % 8 + 1);
            block.cmd_tail += 1;
        }
        assert_eq!(block.cmd_head, block.cmd_tail);
    }
}
