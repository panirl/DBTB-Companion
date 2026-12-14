//! App side of the in-game overlay: the named shared state section and the
//! injection of `dbtb_overlay.dll` into the game process. All Win32 calls are
//! hand-declared FFI so the application keeps its small dependency set.
//!
//! On non-Windows builds every entry point compiles as a stub that returns an
//! error, so the crate still builds and runs its tests on other platforms.

use super::overlay_shared::{OverlayBlock, LAYOUT_VERSION, MAGIC, SECTION_NAME};

#[cfg(windows)]
type HANDLE = isize;

#[cfg(windows)]
const INVALID_HANDLE_VALUE: isize = -1;
#[cfg(windows)]
const PAGE_READWRITE: u32 = 0x04;
#[cfg(windows)]
const FILE_MAP_ALL_ACCESS: u32 = 0x000F_001F;
/// Named mutex that admits exactly one companion instance per Windows session.
#[cfg(windows)]
const SINGLE_INSTANCE_MUTEX_NAME: &str = "Local\\DBTBCompanionSingleInstance";
/// `MB_ICONWARNING` for the single-instance warning dialog.
#[cfg(windows)]
const MB_ICONWARNING: u32 = 0x0000_0030;
/// `MB_SETFOREGROUND` for the single-instance warning dialog.
#[cfg(windows)]
const MB_SETFOREGROUND: u32 = 0x0001_0000;
/// `MB_TOPMOST` for the single-instance warning dialog.
#[cfg(windows)]
const MB_TOPMOST: u32 = 0x0004_0000;

#[cfg(windows)]
const ERROR_ALREADY_EXISTS: u32 = 183;
#[cfg(windows)]
const MEM_COMMIT: u32 = 0x1000;
#[cfg(windows)]
const MEM_RESERVE: u32 = 0x2000;
#[cfg(windows)]
const MEM_RELEASE: u32 = 0x8000;
#[cfg(windows)]
const INFINITE: u32 = 0xFFFF_FFFF;
#[cfg(windows)]
const TH32CS_SNAPMODULE: u32 = 0x0000_0018;
/// CREATE_THREAD | QUERY_INFORMATION | VM_OPERATION | VM_READ | VM_WRITE.
#[cfg(windows)]
const PROCESS_ACCESS: u32 = 0x0002 | 0x0400 | 0x0008 | 0x0010 | 0x0020;

/// Handle to the mapped shared block plus the mapped view pointer.
pub struct OverlayIpc {
    #[cfg(windows)]
    map: HANDLE,
    view: *mut OverlayBlock,
    /// Background heartbeat control: `app_heartbeat` must beat independently
    /// of the UI loop, so blocking modal dialogs (file pickers, update
    /// downloads) never look like the companion died and make the DLL eject.
    #[cfg(windows)]
    heartbeat_stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    #[cfg(windows)]
    heartbeat_thread: Option<std::thread::JoinHandle<()>>,
}

// The mapped view is process-global shared memory; both sides use a
// single-writer-per-field discipline (see overlay_shared.rs).
unsafe impl Send for OverlayIpc {}
unsafe impl Sync for OverlayIpc {}

impl OverlayIpc {
    /// Creates (or opens an already-created) named section and maps the
    /// shared block. A section created by a different app version is
    /// rejected so the two sides can never disagree on the layout.
    pub fn create() -> Result<Self, String> {
        #[cfg(not(windows))]
        {
            let _ = (SECTION_NAME, MAGIC, LAYOUT_VERSION);
            Err("The overlay is only available on Windows.".into())
        }
        #[cfg(windows)]
        unsafe {
            let name = wide(SECTION_NAME);
            let map = CreateFileMappingW(
                INVALID_HANDLE_VALUE,
                std::ptr::null(),
                PAGE_READWRITE,
                0,
                OverlayBlock::SIZE as u32,
                name.as_ptr(),
            );
            if map == 0 || map == INVALID_HANDLE_VALUE {
                return Err("Could not create the overlay shared state section.".into());
            }
            let view = MapViewOfFile(map, FILE_MAP_ALL_ACCESS, 0, 0, OverlayBlock::SIZE);
            if view.is_null() {
                CloseHandle(map);
                return Err("Could not map the overlay shared state view.".into());
            }
            let already_existed = GetLastError() == ERROR_ALREADY_EXISTS;
            let block = &mut *(view as *mut OverlayBlock);
            if already_existed {
                if block.magic != MAGIC || block.layout_version != LAYOUT_VERSION {
                    UnmapViewOfFile(view);
                    CloseHandle(map);
                    return Err("An overlay section from a different app version is already \
                                running; close the game and restart the app."
                        .into());
                }
            } else {
                *block = OverlayBlock::default();
            }
            let mut ipc = Self {
                map,
                view: block,
                heartbeat_stop: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
                heartbeat_thread: None,
            };
            ipc.spawn_heartbeat();
            Ok(ipc)
        }
    }

    /// Spawns the background heartbeat thread (~10 Hz, one writer for
    /// `app_heartbeat`). It runs until the drop path stops it.
    #[cfg(windows)]
    fn spawn_heartbeat(&mut self) {
        // SAFETY: the view stays valid for as long as the `OverlayIpc` lives
        // and `Drop` joins this thread *before* unmapping the view, so the
        // thread can never write through a dangling pointer. The pointer is
        // carried as a `usize`: raw pointers are not `Send`, and edition-2021
        // capture analysis even pierces Send-wrappers when only a field is
        // used, so the plain integer is the reliable way to move it across.
        let stop = self.heartbeat_stop.clone();
        let view = self.view as usize;
        self.heartbeat_thread = std::thread::Builder::new()
            .name("dbtb-heartbeat".into())
            .spawn(move || {
                let view = view as *mut OverlayBlock;
                while !stop.load(std::sync::atomic::Ordering::SeqCst) {
                    unsafe {
                        (*view).app_heartbeat = (*view).app_heartbeat.wrapping_add(1);
                    }
                    std::thread::sleep(std::time::Duration::from_millis(100));
                }
            })
            .ok();
    }

    /// Mutates the shared block (publish path).
    pub fn with(&self, f: impl FnOnce(&mut OverlayBlock)) {
        if !self.view.is_null() {
            unsafe { f(&mut *self.view) };
        }
    }

    /// Asks the injected DLL to unload (eject protocol: the enable flag
    /// drops 1 → 0, which the DLL treats as its cue to unhitch and leave).
    pub fn request_eject(&self) {
        self.with(|s| { s.overlay_enabled = 0; });
    }

    /// Reads the shared block (poll path).
    pub fn read<R>(&self, f: impl FnOnce(&OverlayBlock) -> R) -> Option<R> {
        if self.view.is_null() {
            None
        } else {
            Some(f(unsafe { &*self.view }))
        }
    }
}

impl Drop for OverlayIpc {
    fn drop(&mut self) {
        #[cfg(windows)]
        unsafe {
            // Stop and join the heartbeat thread BEFORE unmapping: it writes
            // through the view pointer and must not outlive the mapping. The
            // frozen heartbeat is the DLL's eject backstop.
            self.heartbeat_stop.store(true, std::sync::atomic::Ordering::SeqCst);
            if let Some(thread) = self.heartbeat_thread.take() {
                let _ = thread.join();
            }
            if !self.view.is_null() {
                UnmapViewOfFile(self.view as *const core::ffi::c_void);
                CloseHandle(self.map);
            }
        }
    }
}

/// Injects `dbtb_overlay.dll` (from the application's own folder) into the
/// process `pid` via `CreateRemoteThread` + `LoadLibraryW`.
pub fn inject(pid: u32) -> Result<(), String> {
    #[cfg(not(windows))]
    {
        let _ = pid;
        Err("The overlay is only available on Windows.".into())
    }
    #[cfg(windows)]
    unsafe {
        let dll = dll_path()?;
        if !dll.is_file() {
            return Err(
                "dbtb_overlay.dll was not found next to this application; reinstall the package."
                    .into(),
            );
        }
        let path_wide = wide(&dll.to_string_lossy());
        let path_bytes = (path_wide.len() + 1) * 2;

        let process = OpenProcess(PROCESS_ACCESS, 0, pid);
        if process == 0 {
            return Err("Could not open the game process for injection.".into());
        }
        let result = (|| {
            let remote = VirtualAllocEx(
                process,
                std::ptr::null(),
                path_bytes,
                MEM_COMMIT | MEM_RESERVE,
                PAGE_READWRITE,
            );
            if remote.is_null() {
                return Err("Could not allocate memory in the game process.".into());
            }
            let write_ok = WriteProcessMemory(
                process,
                remote,
                path_wide.as_ptr() as *const core::ffi::c_void,
                path_bytes,
                std::ptr::null_mut(),
            );
            if write_ok == 0 {
                VirtualFreeEx(process, remote, 0, MEM_RELEASE);
                return Err("Could not write the DLL path into the game process.".into());
            }

            let kernel32 = GetModuleHandleW(wide("kernel32.dll").as_ptr());
            if kernel32 == 0 {
                VirtualFreeEx(process, remote, 0, MEM_RELEASE);
                return Err("Could not locate kernel32.dll.".into());
            }
            let load_library = GetProcAddress(kernel32, c"LoadLibraryW".as_ptr() as *const u8);
            if load_library == 0 {
                VirtualFreeEx(process, remote, 0, MEM_RELEASE);
                return Err("Could not locate LoadLibraryW.".into());
            }

            let thread = CreateRemoteThread(
                process,
                std::ptr::null(),
                0,
                load_library,
                remote,
                0,
                std::ptr::null_mut(),
            );
            if thread == 0 || thread == INVALID_HANDLE_VALUE {
                VirtualFreeEx(process, remote, 0, MEM_RELEASE);
                return Err(
                    "CreateRemoteThread failed; the game or its protection may block injection."
                        .into(),
                );
            }
            WaitForSingleObject(thread, INFINITE);
            let mut exit_code: u32 = 0;
            GetExitCodeThread(thread, &mut exit_code);
            CloseHandle(thread);
            VirtualFreeEx(process, remote, 0, MEM_RELEASE);
            if exit_code == 0 {
                Err("The game refused to load the overlay DLL (LoadLibraryW returned 0).".into())
            } else {
                Ok(())
            }
        })();
        CloseHandle(process);
        result
    }
}

/// Checks whether `dbtb_overlay.dll` is already loaded in process `pid`.
pub fn is_injected(pid: u32) -> bool {
    #[cfg(not(windows))]
    {
        let _ = pid;
        false
    }
    #[cfg(windows)]
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPMODULE, pid);
        if snapshot == 0 || snapshot == INVALID_HANDLE_VALUE {
            return false;
        }
        let mut entry = MODULEENTRY32W::default();
        entry.dwSize = std::mem::size_of::<MODULEENTRY32W>() as u32;
        let mut found = false;
        if Module32FirstW(snapshot, &mut entry) != 0 {
            loop {
                if wide_from_utf16(&entry.szModule).eq_ignore_ascii_case("dbtb_overlay.dll") {
                    found = true;
                    break;
                }
                if Module32NextW(snapshot, &mut entry) == 0 {
                    break;
                }
            }
        }
        CloseHandle(snapshot);
        found
    }
}

/// Path of the DLL next to the companion executable.
pub fn dll_path() -> Result<std::path::PathBuf, String> {
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.join("dbtb_overlay.dll")))
        .ok_or_else(|| "Could not resolve the application directory.".to_string())
}

/// UTF-16, NUL-terminated.
#[cfg(windows)]
fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(windows)]
fn wide_from_utf16(chars: &[u16]) -> String {
    let end = chars.iter().position(|&c| c == 0).unwrap_or(chars.len());
    String::from_utf16_lossy(&chars[..end])
}

#[cfg(windows)]
#[repr(C)]
struct MODULEENTRY32W {
    dwSize: u32,
    th32ModuleID: u32,
    th32ProcessID: u32,
    GlblcntUsage: u32,
    ProccntUsage: u32,
    modBaseAddr: *mut u8,
    modBaseSize: u32,
    hModule: isize,
    szModule: [u16; 256],
    szExePath: [u16; 260],
}

#[cfg(windows)]
impl Default for MODULEENTRY32W {
    fn default() -> Self {
        Self {
            dwSize: 0,
            th32ModuleID: 0,
            th32ProcessID: 0,
            GlblcntUsage: 0,
            ProccntUsage: 0,
            modBaseAddr: std::ptr::null_mut(),
            modBaseSize: 0,
            hModule: 0,
            szModule: [0; 256],
            szExePath: [0; 260],
        }
    }
}

#[cfg(windows)]
#[allow(non_snake_case)]
mod ffi {
    use super::HANDLE;

    extern "system" {
        pub(super) fn CreateFileMappingW(
            hFile: HANDLE,
            lpAttributes: *const core::ffi::c_void,
            flProtect: u32,
            dwMaximumSizeHigh: u32,
            dwMaximumSizeLow: u32,
            lpName: *const u16,
        ) -> HANDLE;
        pub(super) fn MapViewOfFile(
            hFileMappingObject: HANDLE,
            dwDesiredAccess: u32,
            dwFileOffsetHigh: u32,
            dwFileOffsetLow: u32,
            dwNumberOfBytesToMap: usize,
        ) -> *mut core::ffi::c_void;
        pub(super) fn UnmapViewOfFile(lpBaseAddress: *const core::ffi::c_void) -> i32;
        pub(super) fn CloseHandle(hObject: HANDLE) -> i32;
        pub(super) fn CreateMutexW(
            lpMutexAttributes: *const core::ffi::c_void,
            bInitialOwner: i32,
            lpName: *const u16,
        ) -> HANDLE;
        pub(super) fn MessageBoxW(
            hWnd: HANDLE,
            lpText: *const u16,
            lpCaption: *const u16,
            uType: u32,
        ) -> i32;
        pub(super) fn GetLastError() -> u32;
        pub(super) fn OpenProcess(
            dwDesiredAccess: u32,
            bInheritHandle: i32,
            dwProcessId: u32,
        ) -> HANDLE;
        pub(super) fn VirtualAllocEx(
            hProcess: HANDLE,
            lpAddress: *const core::ffi::c_void,
            dwSize: usize,
            flAllocationType: u32,
            flProtect: u32,
        ) -> *mut core::ffi::c_void;
        pub(super) fn WriteProcessMemory(
            hProcess: HANDLE,
            lpBaseAddress: *const core::ffi::c_void,
            lpBuffer: *const core::ffi::c_void,
            nSize: usize,
            lpNumberOfBytesWritten: *mut usize,
        ) -> i32;
        pub(super) fn VirtualFreeEx(
            hProcess: HANDLE,
            lpAddress: *mut core::ffi::c_void,
            dwSize: usize,
            dwFreeType: u32,
        ) -> i32;
        pub(super) fn CreateRemoteThread(
            hProcess: HANDLE,
            lpThreadAttributes: *const core::ffi::c_void,
            dwStackSize: usize,
            lpStartAddress: usize,
            lpParameter: *const core::ffi::c_void,
            dwCreationFlags: u32,
            lpThreadId: *mut u32,
        ) -> HANDLE;
        pub(super) fn WaitForSingleObject(hHandle: HANDLE, dwMilliseconds: u32) -> u32;
        pub(super) fn GetExitCodeThread(hHandle: HANDLE, lpExitCode: *mut u32) -> i32;
        pub(super) fn GetModuleHandleW(lpModuleName: *const u16) -> HANDLE;
        pub(super) fn GetProcAddress(hModule: HANDLE, lpProcName: *const u8) -> usize;
        pub(super) fn CreateToolhelp32Snapshot(dwFlags: u32, th32ProcessID: u32) -> HANDLE;
        pub(super) fn Module32FirstW(hSnapshot: HANDLE, lpme: *mut super::MODULEENTRY32W) -> i32;
        pub(super) fn Module32NextW(hSnapshot: HANDLE, lpme: *mut super::MODULEENTRY32W) -> i32;
    }
}

#[cfg(windows)]
use ffi::{
    CloseHandle, CreateFileMappingW, CreateMutexW, CreateRemoteThread, CreateToolhelp32Snapshot,
    GetLastError, GetExitCodeThread, GetModuleHandleW, GetProcAddress, MapViewOfFile,
    MessageBoxW, Module32FirstW, Module32NextW, OpenProcess, UnmapViewOfFile, VirtualAllocEx,
    VirtualFreeEx, WaitForSingleObject, WriteProcessMemory,
};

/// Admits exactly one companion instance per Windows session: creates a named
/// mutex and refuses (after a warning dialog) when another instance already
/// owns it. Two instances would otherwise both map and republish the overlay
/// section — the app-wide flicker this guard prevents — and both drain its
/// command queue, which made single panel clicks toggle patches twice.
///
/// The mutex handle is intentionally never closed: holding it open *is* the
/// guard, and the kernel releases it when the process exits. If the mutex API
/// itself fails the guard does not block startup. Non-Windows builds have no
/// shared section to fight over and always pass.
pub fn ensure_single_instance() -> Result<(), String> {
    #[cfg(not(windows))]
    {
        Ok(())
    }
    #[cfg(windows)]
    unsafe {
        let name = wide(SINGLE_INSTANCE_MUTEX_NAME);
        let handle = CreateMutexW(std::ptr::null(), 1, name.as_ptr());
        if handle == 0 || handle == INVALID_HANDLE_VALUE {
            return Ok(());
        }
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let text = wide(
                "DBTB Companion is already running.\r\n\r\nOnly one instance may run at a time: \
                 a second instance republishes its own values into the same overlay section, \
                 which makes the in-game overlay flicker (Raider patch / FPS turning on and \
                 off) and makes panel clicks toggle twice.\r\n\r\nClose the other companion \
                 window first.",
            );
            let title = wide("DBTB Companion");
            MessageBoxW(
                0,
                text.as_ptr(),
                title.as_ptr(),
                MB_ICONWARNING | MB_SETFOREGROUND | MB_TOPMOST,
            );
            return Err("DBTB Companion is already running; this instance will not start.".into());
        }
        Ok(())
    }
}
