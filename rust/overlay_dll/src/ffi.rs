//! Win32 helpers for the overlay DLL, all through hudhook's `windows` crate
//! re-export (`hudhook::windows`, version 0.62) — the DLL declares no extra
//! dependencies of its own. The Present hook is created by hudhook through
//! its single bundled MinHook instance; the two cursor-control hooks below
//! (user32 `SetCursorPos` / `ClipCursor`) are created through the same
//! bundled MinHook via `hudhook::mh`, so there is still no second MinHook
//! anywhere in the process.
//!
//! The cursor hooks are what make the mouse *truly* free while the full
//! panel is open: a mouse-look game re-centers the pointer every frame
//! (`SetCursorPos(center)`) and confines it (`ClipCursor`), which is why a
//! plain `ClipCursor(None)` only unclips for an instant and the cursor
//! appears stuck mid-screen. While the panel is open the detours swallow the
//! game's re-centering calls and turn its clip calls into unclips; the
//! moment the panel closes (hotkey tap or its X button) the detours pass
//! every call through unchanged, so the game regains its original cursor
//! control without any unhooking. When the overlay ejects, the hooks are
//! disabled first for the same byte-for-byte handover.

use std::iter::once;
use std::sync::atomic::{AtomicPtr, AtomicU32, Ordering};
use std::sync::Mutex;

use hudhook::mh::{MhHook, MH_ApplyQueued, MH_DisableHook};
use hudhook::windows::core::{PCSTR, PCWSTR};
use hudhook::windows::Win32::Foundation::{CloseHandle, HANDLE, HMODULE, RECT};
use hudhook::windows::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};
use hudhook::windows::Win32::System::Memory::{
    MapViewOfFile, OpenFileMappingW, UnmapViewOfFile, FILE_MAP_ALL_ACCESS,
    MEMORY_MAPPED_VIEW_ADDRESS,
};
use hudhook::windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
use hudhook::windows::Win32::UI::WindowsAndMessaging::ClipCursor;

use crate::overlay_shared::{
    OverlayBlock, LAYOUT_VERSION, MAGIC, MOD_ALT, MOD_CTRL, MOD_SHIFT, SECTION_NAME,
};

/// 1 while the full panel is open and the mouse belongs to the user (the
/// panel is shown by the in-game hotkey; closing it hands the mouse back):
/// the cursor detours read this on every game call, so it must be a plain
/// atomic — no shared block access from arbitrary game threads.
static MOUSE_CAPTURED: AtomicU32 = AtomicU32::new(0);
/// Trampolines (original implementations) of the two hooked user32 functions.
static ORIG_SET_CURSOR_POS: AtomicPtr<core::ffi::c_void> = AtomicPtr::new(std::ptr::null_mut());
static ORIG_CLIP_CURSOR: AtomicPtr<core::ffi::c_void> = AtomicPtr::new(std::ptr::null_mut());
/// Targets (the user32 function addresses) of the two installed mouse hooks,
/// or `(0, 0)` while they are not installed. Plain integers, so the static
/// needs no manual `Sync` impls — hudhook's `MhHook` holds raw pointers and
/// is neither `Send` nor `Sync`, so it cannot live in a static at all; the
/// `MhHook` objects are dropped right after installation (they have no
/// `Drop`, and MinHook keeps the hooks alive process-globally) and the
/// disable path calls `MH_DisableHook` on the stored targets, exactly what
/// `MhHook::queue_disable` does internally.
static MOUSE_HOOK_TARGETS: Mutex<(usize, usize)> = Mutex::new((0, 0));

/// Publishes the captured flag the cursor detours branch on.
pub fn set_mouse_captured(captured: bool) {
    MOUSE_CAPTURED.store(captured as u32, Ordering::SeqCst);
}

/// Detour for user32!SetCursorPos: while the panel is open the game's
/// re-centering calls are swallowed (the cursor stays wherever the user put
/// it); otherwise the original runs unchanged.
unsafe extern "system" fn set_cursor_pos_detour(x: i32, y: i32) -> i32 {
    if MOUSE_CAPTURED.load(Ordering::SeqCst) != 0 {
        return 1; // TRUE without moving anything.
    }
    let orig = ORIG_SET_CURSOR_POS.load(Ordering::SeqCst);
    if orig.is_null() {
        return 0;
    }
    let func: unsafe extern "system" fn(i32, i32) -> i32 = std::mem::transmute(orig);
    func(x, y)
}

/// Detour for user32!ClipCursor: while the panel is open the game's clip
/// attempts turn into unclips (so a clip taken before opening also clears);
/// otherwise the original runs unchanged.
unsafe extern "system" fn clip_cursor_detour(rect: *const RECT) -> i32 {
    let orig = ORIG_CLIP_CURSOR.load(Ordering::SeqCst);
    if orig.is_null() {
        return 0;
    }
    let func: unsafe extern "system" fn(*const RECT) -> i32 = std::mem::transmute(orig);
    if MOUSE_CAPTURED.load(Ordering::SeqCst) != 0 {
        func(std::ptr::null())
    } else {
        func(rect)
    }
}

/// Installs the two cursor hooks through hudhook's bundled MinHook. Called
/// once from the render loop's `initialize`; after this, every game thread's
/// `SetCursorPos` / `ClipCursor` goes through the detours above.
pub fn install_mouse_hooks() -> Result<(), String> {
    let mut targets = MOUSE_HOOK_TARGETS.lock().map_err(|e| format!("hook lock: {e}"))?;
    if *targets != (0, 0) {
        return Ok(());
    }
    unsafe {
        let user32: HMODULE = GetModuleHandleA(PCSTR(b"user32.dll\0".as_ptr()))
            .map_err(|e| format!("GetModuleHandleA(user32.dll): {e}"))?;
        let set_cursor_pos = resolve(user32, b"SetCursorPos\0")?;
        let clip_cursor = resolve(user32, b"ClipCursor\0")?;
        let set_cursor_pos_hook = MhHook::new(
            set_cursor_pos,
            set_cursor_pos_detour as unsafe extern "system" fn(i32, i32) -> i32 as usize
                as *mut core::ffi::c_void,
        )
        .map_err(|e| format!("MH_CreateHook(SetCursorPos): {e:?}"))?;
        let clip_cursor_hook = MhHook::new(
            clip_cursor,
            clip_cursor_detour as unsafe extern "system" fn(*const RECT) -> i32 as usize
                as *mut core::ffi::c_void,
        )
        .map_err(|e| format!("MH_CreateHook(ClipCursor): {e:?}"))?;
        // Trampolines exist as soon as MH_CreateHook filled them, so store
        // them BEFORE the hooks go live: once the hooks are enabled a detour
        // on any thread may run immediately, and it must never see a null
        // original.
        ORIG_SET_CURSOR_POS.store(set_cursor_pos_hook.trampoline(), Ordering::SeqCst);
        ORIG_CLIP_CURSOR.store(clip_cursor_hook.trampoline(), Ordering::SeqCst);
        set_cursor_pos_hook
            .queue_enable()
            .map_err(|e| format!("MH_QueueEnableHook(SetCursorPos): {e:?}"))?;
        clip_cursor_hook
            .queue_enable()
            .map_err(|e| format!("MH_QueueEnableHook(ClipCursor): {e:?}"))?;
        MH_ApplyQueued().ok_context("MH_ApplyQueued(mouse hooks)").map_err(|e| format!("{e:?}"))?;
        // The `MhHook` values end here; MinHook owns the installed hooks.
        *targets = (set_cursor_pos as usize, clip_cursor as usize);
    }
    Ok(())
}

/// Disables the two cursor hooks (synchronously, before the DLL ejects) so
/// the game's original cursor control is restored byte-for-byte.
pub fn disable_mouse_hooks() {
    let Ok(mut targets) = MOUSE_HOOK_TARGETS.lock() else { return };
    let (set_cursor_pos, clip_cursor) = *targets;
    if set_cursor_pos != 0 || clip_cursor != 0 {
        unsafe {
            // MH_DisableHook takes the hooked function's address — the same
            // target `MhHook::queue_disable` passes internally.
            let _ =
                MH_DisableHook(set_cursor_pos as *mut core::ffi::c_void).ok_context("MH_DisableHook(SetCursorPos)");
            let _ =
                MH_DisableHook(clip_cursor as *mut core::ffi::c_void).ok_context("MH_DisableHook(ClipCursor)");
            let _ = MH_ApplyQueued().ok_context("MH_ApplyQueued(disable)");
        }
    }
    *targets = (0, 0);
    MOUSE_CAPTURED.store(0, Ordering::SeqCst);
    ORIG_SET_CURSOR_POS.store(std::ptr::null_mut(), Ordering::SeqCst);
    ORIG_CLIP_CURSOR.store(std::ptr::null_mut(), Ordering::SeqCst);
}

/// `GetProcAddress` wrapper returning a raw pointer for MinHook.
unsafe fn resolve(module: HMODULE, name: &[u8]) -> Result<*mut core::ffi::c_void, String> {
    let proc = GetProcAddress(module, PCSTR(name.as_ptr()));
    let proc = proc
        .ok_or_else(|| format!("user32.dll: {} not found", String::from_utf8_lossy(name)))?;
    Ok(proc as usize as *mut core::ffi::c_void)
}

/// True while `vk` (+ the modifier set in `mods`) is physically held down.
/// `GetAsyncKeyState` reads the asynchronous key state, so this works whether
/// or not the game consumes the key as a window message.
pub fn key_down(vk: i32, mods: u32) -> bool {
    unsafe {
        if GetAsyncKeyState(vk) as u16 & 0x8000 == 0 {
            return false;
        }
        if mods & MOD_CTRL != 0 && GetAsyncKeyState(0x11) as u16 & 0x8000 == 0 {
            return false;
        }
        if mods & MOD_SHIFT != 0 && GetAsyncKeyState(0x10) as u16 & 0x8000 == 0 {
            return false;
        }
        if mods & MOD_ALT != 0 && GetAsyncKeyState(0x12) as u16 & 0x8000 == 0 {
            return false;
        }
        true
    }
}

/// Frees the mouse when the overlay first enables: releases any cursor clip
/// taken before the hooks were active. With the cursor hooks in place this
/// is belt-and-braces (the detours already unclip the game's attempts); the
/// drawn software arrow remains the reliable visible cursor because the
/// game's `ShowCursor` counts are per-thread and cannot be revealed here.
pub fn unlock_mouse() {
    unsafe {
        let _ = ClipCursor(None);
    }
}

/// Opens the companion's named shared section and returns the mapped block.
/// The section only exists while the companion app runs; callers retry when
/// this fails. The mapping stays alive for the DLL's lifetime.
pub fn open_block() -> Result<*mut OverlayBlock, String> {
    unsafe {
        let name: Vec<u16> =
            SECTION_NAME.encode_utf16().chain(once(0)).collect();
        let map: HANDLE = OpenFileMappingW(FILE_MAP_ALL_ACCESS.0, false, PCWSTR(name.as_ptr()))
            .map_err(|e| format!("OpenFileMappingW: {e}"))?;
        let view: MEMORY_MAPPED_VIEW_ADDRESS =
            MapViewOfFile(map, FILE_MAP_ALL_ACCESS, 0, 0, OverlayBlock::SIZE);
        // The view keeps its own reference; closing the mapping handle now is
        // legal and keeps cleanup to one UnmapViewOfFile.
        let _ = CloseHandle(map);
        if view.Value.is_null() {
            return Err("MapViewOfFile failed".into());
        }
        let block = view.Value as *mut OverlayBlock;
        if (*block).magic != MAGIC || (*block).layout_version != LAYOUT_VERSION {
            let _ = UnmapViewOfFile(view);
            return Err("Overlay protocol mismatch; rebuild the app and the DLL together".into());
        }
        Ok(block)
    }
}

/// Unmaps the shared block. Never called in the current design (the DLL lives
/// until the game exits) but kept as the documented cleanup counterpart of
/// [`open_block`].
#[allow(dead_code)]
pub fn close_block(block: *mut OverlayBlock) {
    if block.is_null() {
        return;
    }
    unsafe {
        let _ = UnmapViewOfFile(MEMORY_MAPPED_VIEW_ADDRESS {
            Value: block as *mut core::ffi::c_void,
        });
    }
}
