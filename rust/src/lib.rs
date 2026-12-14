//! DBTB Companion core. Windows x64 only.
//! No anti-cheat files are inspected or modified and no bypass is included.

use keystone_engine::{Arch, Keystone, Mode, OptionType, OptionValue};
use std::collections::{BTreeMap, HashSet};
use std::ffi::{c_char, c_void, CStr};
use std::net::Ipv4Addr;
use std::path::Path;
use std::ptr;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

const GAME_EXE: &str = "DRAGON BALL THE BREAKERS.exe";
const IP_FIELD_LENGTH: usize = 14;

pub mod raider_live;

/// Result of a live code write into the running game (used by the session
/// Raider patch; see the app's `raider_patch::apply_live`).
pub enum MemoryWriteOutcome {
    /// The memory already contained the requested bytes; nothing was written.
    AlreadyMatches,
    /// The bytes were written and verified by a read-back.
    Applied,
}
const MAX_USER_ADDRESS: u64 = 0x0000_7FFF_FFFF_FFFF;

const REGIONS: [(&str, &str); 3] = [
    ("Osaka [JP]", "1.112.102.0"),
    ("Atlanta [NA]", "68.1.5.211"),
    ("France [EU]", "1.179.112.136"),
];

#[derive(Clone)]
struct InstalledPatch {
    name: String,
    address: u64,
    original: Vec<u8>,
    cave: u64,
}

const IP_POINTERS: [(&str, u64, &[u64], &str); 5] = [
    (GAME_EXE, 0x0174_0D50, &[0x1B0, 0x178], "ID 2"),
    (GAME_EXE, 0x0173_BA48, &[0xC0, 0x38, 0x30], "ID 13"),
    ("xgcore.dll", 0x005F_2F78, &[0x20, 0xA0, 0x38, 0x10, 0x0, 0x8, 0x8], "ID 16"),
    ("xgcore.dll", 0x005F_2F78, &[0x20, 0x30, 0x40, 0x10, 0x8], "ID 21"),
    ("xgcore.dll", 0x005F_2F78, &[0x20, 0x30, 0x40, 0x10, 0x0, 0x8, 0x8], "ID 22"),
];
const THREAD_IP_POINTERS: [(i64, &[u64], &str); 4] = [
    (-0x4F8, &[0x70, 0x40], "ID 3"),
    (-0x4F8, &[0x20, 0x80, 0x38, 0x40], "ID 7"),
    (-0x4B8, &[0x20, 0x80, 0xA8, 0x38], "ID 9"),
    (-0x4B8, &[0x2F0, 0x28], "ID 17"),
];

const ULTRAWIDE_HOOKS: [(&str, &str, &str, usize, &str); 4] = [
    ("AspectRatio", "xgcore.dll", "45 8B 4A DC 45 8B 5A E0", 8,
        "mov r9d, 0xD70\nmov r11d, [r10-0x20]\njmp 0x{ret:X}"),
    ("AspectRatio2", "xgcore.dll", "41 C7 02 39 8E E3 3F", 7,
        "mov dword ptr [r10], 0x4018E38E\njmp 0x{ret:X}"),
    ("Camera SetAspect", "xgcore.dll", "F3 0F 11 89 E4 00 00 00", 8,
        "mov dword ptr [rcx+0xE4], 0x4018E38E\njmp 0x{ret:X}"),
    ("Camera SetPerspectiveFOVLH", "xgcore.dll", "F3 0F 11 79 20 F3", 5,
        "mov dword ptr [rcx+0x20], 0x4018E38E\njmp 0x{ret:X}"),
];
const FPS_SCHEDULE_SIG: &str = "0F 10 42 20 89 45 E7";
const FPS_INPUT_SIG: &str = "44 8B 1D 26 D1 10 03";
const FPS_SCHEDULE_LEN: usize = 7;
const FPS_INPUT_LEN: usize = 7;
const FPS_GLOBAL_OFFSET: u64 = 0x005E_EFD0;

#[cfg(windows)]
mod win {
    use super::*;
    use std::mem::{size_of, zeroed};

    type Handle = *mut c_void;
    const INVALID_HANDLE_VALUE: Handle = -1isize as Handle;
    const TH32CS_SNAPPROCESS: u32 = 0x0000_0002;
    const TH32CS_SNAPTHREAD: u32 = 0x0000_0004;
    const TH32CS_SNAPMODULE: u32 = 0x0000_0008;
    const TH32CS_SNAPMODULE32: u32 = 0x0000_0010;
    const PROCESS_VM_OPERATION: u32 = 0x0008;
    const PROCESS_VM_READ: u32 = 0x0010;
    const PROCESS_VM_WRITE: u32 = 0x0020;
    const PROCESS_QUERY_INFORMATION: u32 = 0x0400;
    const THREAD_QUERY_INFORMATION: u32 = 0x0040;
    const THREAD_QUERY_LIMITED_INFORMATION: u32 = 0x0800;
    const MEM_COMMIT: u32 = 0x1000;
    const MEM_RESERVE: u32 = 0x2000;
    const MEM_RELEASE: u32 = 0x8000;
    const MEM_FREE: u32 = 0x10000;
    const PAGE_EXECUTE_READWRITE: u32 = 0x40;

    #[repr(C)]
    struct ProcessEntry32W {
        dw_size: u32, cnt_usage: u32, process_id: u32, default_heap_id: usize,
        module_id: u32, threads: u32, parent_process_id: u32, base_priority: i32,
        flags: u32, exe_file: [u16; 260],
    }
    #[repr(C)]
    struct ThreadEntry32 {
        dw_size: u32, usage: u32, thread_id: u32, owner_process_id: u32,
        base_priority: i32, delta_priority: i32, flags: u32,
    }
    #[repr(C)]
    struct ThreadBasicInformation {
        exit_status: i32, teb_base: *mut c_void, unique_process: *mut c_void,
        unique_thread: *mut c_void, affinity_mask: usize, priority: i32,
        base_priority: i32,
    }
    #[repr(C)]
    struct MemoryBasicInformation {
        base_address: *mut c_void, allocation_base: *mut c_void,
        allocation_protect: u32, partition_id: u16, region_size: usize,
        state: u32, protect: u32, kind: u32,
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn OpenProcess(access: u32, inherit: i32, pid: u32) -> Handle;
        fn CloseHandle(handle: Handle) -> i32;
        fn CreateToolhelp32Snapshot(flags: u32, pid: u32) -> Handle;
        fn Process32FirstW(snapshot: Handle, entry: *mut ProcessEntry32W) -> i32;
        fn Process32NextW(snapshot: Handle, entry: *mut ProcessEntry32W) -> i32;
        fn Module32FirstW(snapshot: Handle, entry: *mut ModuleEntry32W) -> i32;
        fn Module32NextW(snapshot: Handle, entry: *mut ModuleEntry32W) -> i32;
        fn Thread32First(snapshot: Handle, entry: *mut ThreadEntry32) -> i32;
        fn Thread32Next(snapshot: Handle, entry: *mut ThreadEntry32) -> i32;
        fn OpenThread(access: u32, inherit: i32, thread_id: u32) -> Handle;
        fn ReadProcessMemory(process: Handle, address: *const c_void, buffer: *mut c_void,
                             size: usize, read: *mut usize) -> i32;
        fn WriteProcessMemory(process: Handle, address: *const c_void, buffer: *const c_void,
                              size: usize, written: *mut usize) -> i32;
        fn VirtualAllocEx(process: Handle, address: *mut c_void, size: usize,
                          allocation_type: u32, protect: u32) -> *mut c_void;
        fn VirtualFreeEx(process: Handle, address: *mut c_void, size: usize, free_type: u32) -> i32;
        fn VirtualProtectEx(process: Handle, address: *mut c_void, size: usize,
                            new_protect: u32, old_protect: *mut u32) -> i32;
        fn VirtualQueryEx(process: Handle, address: *const c_void,
                          mbi: *mut MemoryBasicInformation, length: usize) -> usize;
        fn FlushInstructionCache(process: Handle, address: *const c_void, size: usize) -> i32;
    }
    #[link(name = "ntdll")]
    extern "system" {
        fn NtQueryInformationThread(thread: Handle, class: i32, info: *mut c_void,
                                     info_len: u32, return_len: *mut u32) -> i32;
    }

    #[repr(C)]
    struct ModuleEntry32W {
        dw_size: u32, module_id: u32, process_id: u32, global_usage: u32,
        process_usage: u32, base_addr: *mut u8, base_size: u32, module: Handle,
        module_name: [u16; 256], exe_path: [u16; 260],
    }

    fn utf16z(v: &[u16]) -> String {
        let end = v.iter().position(|x| *x == 0).unwrap_or(v.len());
        String::from_utf16_lossy(&v[..end])
    }

    fn last_error(context: &str) -> String {
        let e = std::io::Error::last_os_error();
        format!("{context}: {e}")
    }

    #[derive(Clone, Debug)]
    pub struct Module { pub base: u64, pub size: u32 }

    pub struct WinProcess { pub pid: u32, handle: Handle, modules: BTreeMap<String, Module> }
    unsafe impl Send for WinProcess {}

    impl WinProcess {
        pub fn find_pid(exe_name: &str) -> Result<u32, String> {
            unsafe {
                let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
                if snap.is_null() || snap == INVALID_HANDLE_VALUE { return Err(last_error("Could not enumerate processes")); }
                let mut entry: ProcessEntry32W = zeroed(); entry.dw_size = size_of::<ProcessEntry32W>() as u32;
                let mut ok = Process32FirstW(snap, &mut entry);
                let mut found = None;
                while ok != 0 {
                    if utf16z(&entry.exe_file).eq_ignore_ascii_case(exe_name) { found = Some(entry.process_id); break; }
                    ok = Process32NextW(snap, &mut entry);
                }
                CloseHandle(snap);
                found.ok_or_else(|| format!("{exe_name} is not running. Start the game and retry."))
            }
        }

        pub fn open(pid: u32) -> Result<Self, String> {
            unsafe {
                let rights = PROCESS_QUERY_INFORMATION | PROCESS_VM_READ | PROCESS_VM_WRITE | PROCESS_VM_OPERATION;
                let handle = OpenProcess(rights, 0, pid);
                if handle.is_null() { return Err(last_error("OpenProcess failed; match the game's privilege level")); }
                let mut proc = Self { pid, handle, modules: BTreeMap::new() };
                if let Err(e) = proc.refresh_modules() { proc.close(); return Err(e); }
                Ok(proc)
            }
        }

        pub fn refresh_modules(&mut self) -> Result<(), String> {
            unsafe {
                let snap = CreateToolhelp32Snapshot(TH32CS_SNAPMODULE | TH32CS_SNAPMODULE32, self.pid);
                if snap.is_null() || snap == INVALID_HANDLE_VALUE { return Err(last_error("Could not enumerate game modules")); }
                let mut entry: ModuleEntry32W = zeroed(); entry.dw_size = size_of::<ModuleEntry32W>() as u32;
                let mut ok = Module32FirstW(snap, &mut entry);
                let mut modules = BTreeMap::new();
                while ok != 0 {
                    modules.insert(utf16z(&entry.module_name).to_ascii_lowercase(), Module {
                        base: entry.base_addr as u64, size: entry.base_size,
                    });
                    ok = Module32NextW(snap, &mut entry);
                }
                CloseHandle(snap);
                self.modules = modules;
                Ok(())
            }
        }

        pub fn module(&self, name: &str) -> Result<&Module, String> {
            self.modules.get(&name.to_ascii_lowercase()).ok_or_else(||
                format!("Module not loaded: {name}. Wait for the game main menu and reattach."))
        }

        pub fn read(&self, address: u64, size: usize) -> Result<Vec<u8>, String> {
            unsafe {
                let mut out = vec![0u8; size]; let mut read = 0usize;
                let ok = ReadProcessMemory(self.handle, address as *const c_void,
                    out.as_mut_ptr() as *mut c_void, size, &mut read);
                if ok == 0 || read != size { return Err(last_error(&format!("ReadProcessMemory failed at 0x{address:X}"))); }
                Ok(out)
            }
        }

        pub fn read_u64(&self, address: u64) -> Result<u64, String> {
            let b = self.read(address, 8)?; Ok(u64::from_le_bytes(b.try_into().unwrap()))
        }

        pub fn write(&self, address: u64, data: &[u8], executable: bool) -> Result<(), String> {
            unsafe {
                let mut old = 0u32; let changed = if executable {
                    if VirtualProtectEx(self.handle, address as *mut c_void, data.len(), PAGE_EXECUTE_READWRITE, &mut old) == 0 {
                        return Err(last_error(&format!("VirtualProtectEx failed at 0x{address:X}")));
                    } true
                } else { false };
                let mut written = 0usize;
                let ok = WriteProcessMemory(self.handle, address as *const c_void,
                    data.as_ptr() as *const c_void, data.len(), &mut written);
                let result = if ok == 0 || written != data.len() {
                    Err(last_error(&format!("WriteProcessMemory failed at 0x{address:X}")))
                } else {
                    if executable { FlushInstructionCache(self.handle, address as *const c_void, data.len()); }
                    Ok(())
                };
                if changed { let mut ignored = 0u32; VirtualProtectEx(self.handle, address as *mut c_void, data.len(), old, &mut ignored); }
                result
            }
        }

        pub fn find_aob(&self, module_name: &str, sig: &str) -> Result<u64, String> {
            let module = self.module(module_name)?;
            let pattern: Vec<u8> = sig.split_whitespace().map(|s| u8::from_str_radix(s, 16).unwrap()).collect();
            let mut hits: Vec<u64> = Vec::new();
            let chunk = 0x10000usize;
            let overlap = pattern.len().saturating_sub(1);
            let mut offset = 0usize; let mut carry: Vec<u8> = Vec::new();
            while offset < module.size as usize {
                let amount = chunk.min(module.size as usize - offset);
                let block = match self.read(module.base + offset as u64, amount) {
                    Ok(b) => b, Err(_) => { offset += amount; carry.clear(); continue; }
                };
                let mut data = carry.clone(); data.extend_from_slice(&block);
                let base = offset.saturating_sub(carry.len());
                let mut cur = 0usize;
                while cur + pattern.len() <= data.len() {
                    if data[cur..cur + pattern.len()] == pattern[..] {
                        let addr = module.base + (base + cur) as u64;
                        if hits.last().copied() != Some(addr) { hits.push(addr); }
                        if hits.len() > 1 { return Err(format!("AOB signature in {module_name} is not unique; refusing to patch.")); }
                    }
                    cur += 1;
                }
                carry = if overlap > 0 { data[data.len().saturating_sub(overlap)..].to_vec() } else { Vec::new() };
                offset += amount;
            }
            hits.first().copied().ok_or_else(|| format!("AOB signature not found in {module_name}; game build may have changed: {sig}"))
        }

        pub fn allocate_near(&self, target: u64, size: usize) -> Result<u64, String> {
            unsafe {
                let gran = 0x10000u64; let center = target & !(gran - 1);
                let max_delta = 0x70000000u64; let mut seen = HashSet::new();
                let mut mbi: MemoryBasicInformation = zeroed();
                let mut delta = 0u64;
                while delta < max_delta {
                    let candidates = if delta == 0 { vec![center] } else { vec![center + delta, center.saturating_sub(delta)] };
                    for c in candidates {
                        if c < 0x10000 || c > 0x0000_7FFF_0000_0000 { continue; }
                        if VirtualQueryEx(self.handle, c as *const c_void, &mut mbi, size_of::<MemoryBasicInformation>()) == 0 { continue; }
                        let region = mbi.base_address as u64;
                        if !seen.insert(region) || mbi.state != MEM_FREE { continue; }
                        let alloc = VirtualAllocEx(self.handle, c as *mut c_void, size, MEM_RESERVE | MEM_COMMIT, PAGE_EXECUTE_READWRITE);
                        if !alloc.is_null() {
                            let a = alloc as u64;
                            if a.abs_diff(target) < 0x7FFF_FFFF { return Ok(a); }
                            VirtualFreeEx(self.handle, alloc, 0, MEM_RELEASE);
                        }
                    }
                    delta += gran;
                }
                Err("Could not allocate a code cave within 2 GB of the hook.".to_string())
            }
        }

        pub fn free(&self, address: u64) {
            if address != 0 { unsafe { VirtualFreeEx(self.handle, address as *mut c_void, 0, MEM_RELEASE); } }
        }

        fn stack_bases(&self) -> Vec<u64> {
            unsafe {
                let snap = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0);
                if snap.is_null() || snap == INVALID_HANDLE_VALUE { return Vec::new(); }
                let mut entry: ThreadEntry32 = zeroed(); entry.dw_size = size_of::<ThreadEntry32>() as u32;
                let mut ok = Thread32First(snap, &mut entry); let mut bases = HashSet::new();
                while ok != 0 {
                    if entry.owner_process_id == self.pid {
                        let th = OpenThread(THREAD_QUERY_INFORMATION | THREAD_QUERY_LIMITED_INFORMATION, 0, entry.thread_id);
                        if !th.is_null() {
                            let mut info: ThreadBasicInformation = zeroed();
                            let status = NtQueryInformationThread(th, 0, &mut info as *mut _ as *mut c_void,
                                size_of::<ThreadBasicInformation>() as u32, ptr::null_mut());
                            let teb = info.teb_base as u64;
                            if status >= 0 && teb > 0x10000 {
                                if let Ok(stack_base) = self.read_u64(teb + 8) {
                                    if stack_base > 0x10000 && stack_base < MAX_USER_ADDRESS { bases.insert(stack_base); }
                                }
                            }
                            CloseHandle(th);
                        }
                    }
                    ok = Thread32Next(snap, &mut entry);
                }
                CloseHandle(snap);
                let mut result: Vec<u64> = bases.into_iter().collect(); result.sort_unstable(); result
            }
        }

        pub fn resolve_module_ptr(&self, module: &str, base_offset: u64, offsets: &[u64]) -> Result<u64, String> {
            let base = self.module(module)?.base;
            let mut ptr = self.read_u64(base + base_offset)?;
            if !(0x10000..=MAX_USER_ADDRESS).contains(&ptr) { return Err("Invalid pointer root".into()); }
            for offset in offsets[1..].iter().rev() {
                ptr = self.read_u64(ptr + offset)?;
                if !(0x10000..=MAX_USER_ADDRESS).contains(&ptr) { return Err("Pointer chain outside user address space".into()); }
            }
            Ok(ptr + offsets[0])
        }

        pub fn resolve_thread_ptr(&self, stack_base: u64, displacement: i64, offsets: &[u64]) -> Result<u64, String> {
            let root = (stack_base as i64).checked_add(displacement).ok_or("Invalid stack address")? as u64;
            let mut ptr = self.read_u64(root)?;
            if !(0x10000..=MAX_USER_ADDRESS).contains(&ptr) { return Err("Invalid thread-stack pointer root".into()); }
            for offset in offsets[1..].iter().rev() {
                ptr = self.read_u64(ptr + offset)?;
                if !(0x10000..=MAX_USER_ADDRESS).contains(&ptr) { return Err("Thread-stack chain outside user address space".into()); }
            }
            Ok(ptr + offsets[0])
        }

        pub fn close(&mut self) {
            if !self.handle.is_null() { unsafe { CloseHandle(self.handle); } self.handle = ptr::null_mut(); }
        }
    }
    impl Drop for WinProcess { fn drop(&mut self) { self.close(); } }

    pub struct PatchManager {
        ultrawide: Vec<InstalledPatch>, fps: Vec<InstalledPatch>,
        fps_data_addr: u64, fps_allocs: Vec<u64>,
    }
    impl PatchManager {
        pub fn new() -> Self { Self { ultrawide: Vec::new(), fps: Vec::new(), fps_data_addr: 0, fps_allocs: Vec::new() } }

        fn assemble(src: &str, address: u64) -> Result<Vec<u8>, String> {
            let engine = Keystone::new(Arch::X86, Mode::MODE_64).map_err(|e| format!("Keystone init failed: {e:?}"))?;
            engine.option(OptionType::SYNTAX, OptionValue::SYNTAX_NASM).map_err(|e| format!("Keystone option failed: {e:?}"))?;
            let out = engine.asm(src.to_string(), address).map_err(|e| format!("Assembly failed: {e:?}"))?;
            Ok(out.bytes)
        }

        fn jump(target: u64, cave: u64, len: usize) -> Result<Vec<u8>, String> {
            let rel = cave as i128 - (target as i128 + 5);
            if rel < i32::MIN as i128 || rel > i32::MAX as i128 { return Err("Code cave outside rel32 range".into()); }
            let mut out = vec![0xE9]; out.extend_from_slice(&(rel as i32).to_le_bytes());
            out.resize(len, 0x90); Ok(out)
        }

        fn install_hook(proc: &WinProcess, name: &str, module: &str, sig: &str, len: usize,
                        asm: &str, cave: u64) -> Result<InstalledPatch, String> {
            let address = proc.find_aob(module, sig)?;
            let original = proc.read(address, len)?;
            let expected: Vec<u8> = sig.split_whitespace().take(len).map(|x| u8::from_str_radix(x, 16).unwrap()).collect();
            if original != expected { return Err(format!("{name} changed during scan; refusing to patch")); }
            let body = asm.replace("{ret}", &format!("{:X}", address + len as u64));
            let code = Self::assemble(&body, cave)?;
            if code.len() > 0x1000 { return Err(format!("{name} cave too large")); }
            proc.write(cave, &code, true)?;
            proc.write(address, &Self::jump(address, cave, len)?, true)?;
            Ok(InstalledPatch { name: name.to_string(), address, original, cave })
        }

        pub fn enable_ultrawide(&mut self, proc: &WinProcess) -> Result<(), String> {
            if !self.ultrawide.is_empty() { return Ok(()); }
            let mut installed = Vec::new(); let mut caves = Vec::new();
            for (name, module, sig, len, asm) in ULTRAWIDE_HOOKS {
                let result = (|| {
                    let target = proc.find_aob(module, sig)?;
                    let cave = proc.allocate_near(target, 0x1000)?; caves.push(cave);
                    Self::install_hook(proc, name, module, sig, len, asm, cave)
                })();
                match result {
                    Ok(p) => installed.push(p),
                    Err(e) => {
                        for p in installed.iter().rev() { let _ = proc.write(p.address, &p.original, true); }
                        for c in caves { proc.free(c); }
                        return Err(e);
                    }
                }
            }
            self.ultrawide = installed; Ok(())
        }

        pub fn disable_ultrawide(&mut self, proc: &WinProcess) -> Result<(), String> {
            let mut errors = Vec::new();
            let mut still_installed = Vec::new();
            for p in self.ultrawide.drain(..).rev() {
                match proc.write(p.address, &p.original, true) {
                    Ok(()) => proc.free(p.cave),
                    Err(e) => { errors.push(format!("{}: {e}", p.name)); still_installed.push(p); }
                }
            }
            still_installed.reverse();
            self.ultrawide = still_installed;
            if errors.is_empty() { Ok(()) } else { Err(format!("Some ultrawide hooks could not be restored; their code caves remain allocated for safety:\n{}", errors.join("\n"))) }
        }

        pub fn enable_fps(&mut self, proc: &WinProcess, mode: u32) -> Result<(), String> {
            if !self.fps.is_empty() { return self.set_fps_mode(proc, mode); }
            let mut allocations = Vec::new(); let mut installed = Vec::new();
            let result = (|| {
                let xg = proc.module("xgcore.dll")?.clone();
                let schedule = proc.find_aob("xgcore.dll", FPS_SCHEDULE_SIG)?;
                let input_hook = proc.find_aob(GAME_EXE, FPS_INPUT_SIG)?;
                let cave_schedule = proc.allocate_near(schedule, 0x1000)?; allocations.push(cave_schedule);
                let cave_input = proc.allocate_near(input_hook, 0x1000)?; allocations.push(cave_input);
                let data_addr = cave_schedule + 0x200;
                let schedule_asm = format!(
                    "push rax\nmov rax, 0x{data_addr:X}\nmovups xmm14, [rax]\npop rax\nmovups xmm0, [rdx+0x20]\nmulps xmm2, xmm14\nmov [rbp-0x19], eax\nxorps xmm14, xmm14\njmp 0x{:X}",
                    schedule + FPS_SCHEDULE_LEN as u64);
                let input_asm = format!(r#"
sub rsp, 0x10
movups [rsp], xmm0
push rax
push rbx
mov rbx, 0x00007FFFFFFFFFFF
mov rax, 0x{:X}
mov rax, [rax]
test rax, rax
je failed_pointer
mov rax, [rax+0xE28]
test rax, rax
je failed_pointer
mov rax, [rax]
test rax, rax
je failed_pointer
mov rax, [rax+0x108]
test rax, rax
je failed_pointer
add rax, 0x12DC
test rax, rax
je failed_pointer
cmp rax, 0x10000
jb failed_pointer
cmp rax, rbx
ja failed_pointer
movss xmm14, [rax]
push rax
mov eax, 0x3F800000
movd xmm0, eax
pop rax
comiss xmm14, xmm0
jb failed_pointer
push rax
mov eax, 0x43960000
movd xmm0, eax
pop rax
comiss xmm14, xmm0
ja failed_pointer
pop rbx
pop rax
jmp finalize_value
failed_pointer:
pop rbx
pop rax
push rax
mov eax, 0x42F00000
movd xmm14, eax
pop rax
finalize_value:
push rax
mov eax, 0x40A00000
movd xmm0, eax
pop rax
divss xmm14, xmm0
cvtss2si r11d, xmm14
xorps xmm14, xmm14
movups xmm0, [rsp]
add rsp, 0x10
jmp 0x{:X}
"#, xg.base + FPS_GLOBAL_OFFSET, input_hook + FPS_INPUT_LEN as u64);
                let schedule_code = Self::assemble(&schedule_asm, cave_schedule)?;
                let input_code = Self::assemble(&input_asm, cave_input)?;
                if schedule_code.len() > 0x180 || input_code.len() > 0x1000 { return Err("FPS patch code exceeds code cave".into()); }
                proc.write(cave_schedule, &schedule_code, true)?;
                let multiplier = if mode == 240 { 4.0f32 } else { 2.0f32 };
                let mut vec_data = Vec::new(); for _ in 0..4 { vec_data.extend_from_slice(&multiplier.to_le_bytes()); }
                proc.write(data_addr, &vec_data, true)?;
                proc.write(cave_input, &input_code, true)?;
                let orig_schedule = proc.read(schedule, FPS_SCHEDULE_LEN)?;
                let orig_input = proc.read(input_hook, FPS_INPUT_LEN)?;
                if orig_schedule != [0x0F,0x10,0x42,0x20,0x89,0x45,0xE7] || orig_input != [0x44,0x8B,0x1D,0x26,0xD1,0x10,0x03] {
                    return Err("FPS signature changed between scan and patch; refusing to patch".into());
                }
                proc.write(schedule, &Self::jump(schedule, cave_schedule, FPS_SCHEDULE_LEN)?, true)?;
                installed.push(InstalledPatch { name: "FPS Schedule".into(), address: schedule, original: orig_schedule, cave: cave_schedule });
                proc.write(input_hook, &Self::jump(input_hook, cave_input, FPS_INPUT_LEN)?, true)?;
                installed.push(InstalledPatch { name: "FPS Input Buffer".into(), address: input_hook, original: orig_input, cave: cave_input });
                self.fps_data_addr = data_addr;
                Ok(())
            })();
            match result {
                Ok(()) => { self.fps = installed; self.fps_allocs = allocations; Ok(()) },
                Err(e) => {
                    for p in installed.iter().rev() { let _ = proc.write(p.address, &p.original, true); }
                    for a in allocations { proc.free(a); }
                    self.fps.clear(); self.fps_allocs.clear(); self.fps_data_addr = 0; Err(e)
                }
            }
        }

        pub fn set_fps_mode(&mut self, proc: &WinProcess, mode: u32) -> Result<(), String> {
            if mode != 120 && mode != 240 { return Err("FPS mode must be 120 or 240".into()); }
            if self.fps.is_empty() || self.fps_data_addr == 0 { return Err("Enable FPS patch before changing mode".into()); }
            let value = if mode == 240 { 4.0f32 } else { 2.0f32 };
            let mut bytes = Vec::new(); for _ in 0..4 { bytes.extend_from_slice(&value.to_le_bytes()); }
            proc.write(self.fps_data_addr, &bytes, true)
        }

        pub fn disable_fps(&mut self, proc: &WinProcess) -> Result<(), String> {
            let mut errors = Vec::new();
            let mut still_installed = Vec::new();
            for p in self.fps.drain(..).rev() {
                match proc.write(p.address, &p.original, true) {
                    Ok(()) => {},
                    Err(e) => { errors.push(format!("{}: {e}", p.name)); still_installed.push(p); }
                }
            }
            still_installed.reverse();
            let needed_caves: HashSet<u64> = still_installed.iter().map(|p| p.cave).collect();
            let mut retained_allocs = Vec::new();
            for address in self.fps_allocs.drain(..) {
                if needed_caves.contains(&address) { retained_allocs.push(address); }
                else { proc.free(address); }
            }
            self.fps = still_installed;
            self.fps_allocs = retained_allocs;
            self.fps_data_addr = self.fps.iter().find(|p| p.name == "FPS Schedule").map(|p| p.cave + 0x200).unwrap_or(0);
            if errors.is_empty() { Ok(()) } else { Err(format!("Some FPS hooks could not be restored; their code caves remain allocated for safety:\n{}", errors.join("\n"))) }
        }

        pub fn disable_all(&mut self, proc: &WinProcess) -> Result<(), String> {
            let mut errors = Vec::new();
            if let Err(e) = self.disable_fps(proc) { errors.push(e); }
            if let Err(e) = self.disable_ultrawide(proc) { errors.push(e); }
            if errors.is_empty() { Ok(()) } else { Err(errors.join("\n\n")) }
        }
    }

    pub struct GameEngine {
        pub proc: WinProcess,
        pub patches: PatchManager,
        pub last_ip: String,
        pub lock_enabled: bool,
        pub last_lock: Instant,
        pub ultrawide_enabled: bool,
        pub fps_enabled: bool,
        pub fps_mode: u32,
    }
    unsafe impl Send for GameEngine {}

    impl GameEngine {
        pub fn attach(exe_path: &str) -> Result<Self, String> {
            if !Path::new(exe_path).is_file() || !Path::new(exe_path).file_name().and_then(|n| n.to_str()).unwrap_or("").eq_ignore_ascii_case(GAME_EXE) {
                return Err(format!("Select the exact {GAME_EXE} file"));
            }
            let pid = WinProcess::find_pid(GAME_EXE)?;
            let proc = WinProcess::open(pid)?;
            proc.module(GAME_EXE)?;
            Ok(Self { proc, patches: PatchManager::new(), last_ip: String::new(), lock_enabled: false,
                last_lock: Instant::now(), ultrawide_enabled: false, fps_enabled: false, fps_mode: 120 })
        }

        /// Reads the IPv4 string currently stored in the game's first
        /// resolvable IP field (the user's own IP when nothing was applied).
        pub fn read_ip(&mut self) -> Result<Option<String>, String> {
            for (module, base, offsets, _label) in IP_POINTERS.iter().take(3) {
                if let Ok(address) = self.proc.resolve_module_ptr(module, *base, offsets) {
                    if let Ok(bytes) = self.proc.read(address, IP_FIELD_LENGTH) {
                        let s = bytes.split(|b| *b == 0).next().unwrap_or(&[]);
                        if let Ok(text) = std::str::from_utf8(s) {
                            if let Ok(ip) = text.parse::<Ipv4Addr>() {
                                return Ok(Some(ip.to_string()));
                            }
                        }
                    }
                }
            }
            Ok(None)
        }

        fn apply_ip_internal(&mut self, ip: &str) -> Result<usize, String> {
            self.proc.refresh_modules()?;
            let addr: Ipv4Addr = ip.parse().map_err(|_| "Enter a valid IPv4 address")?;
            let text = addr.to_string();
            if text.len() + 1 > IP_FIELD_LENGTH { return Err("The original table uses a 14-byte string field; this IPv4 address is too long".into()); }
            let mut bytes = vec![0u8; IP_FIELD_LENGTH]; bytes[..text.len()].copy_from_slice(text.as_bytes());
            let mut written = HashSet::new(); let mut errors = Vec::new();
            for (module, base, offsets, label) in IP_POINTERS {
                match self.proc.resolve_module_ptr(module, base, offsets) {
                    Ok(address) => {
                        if written.contains(&address) { continue; }
                        let current = match self.proc.read(address, IP_FIELD_LENGTH) { Ok(v) => v, Err(e) => { errors.push(format!("{label}: {e}")); continue; } };
                        let s = current.split(|b| *b == 0).next().unwrap_or(&[]);
                        let valid = std::str::from_utf8(s).ok().and_then(|x| x.parse::<Ipv4Addr>().ok()).is_some();
                        if !valid && s != text.as_bytes() { errors.push(format!("{label}: data is not an IPv4 string")); continue; }
                        self.proc.write(address, &bytes, false)?; written.insert(address);
                    }
                    Err(e) => errors.push(format!("{label}: {e}")),
                }
            }
            for stack in self.proc.stack_bases() {
                for (disp, offsets, label) in THREAD_IP_POINTERS {
                    if let Ok(address) = self.proc.resolve_thread_ptr(stack, disp, offsets) {
                        if written.contains(&address) { continue; }
                        if let Ok(current) = self.proc.read(address, IP_FIELD_LENGTH) {
                            let s = current.split(|b| *b == 0).next().unwrap_or(&[]);
                            let valid = std::str::from_utf8(s).ok().and_then(|x| x.parse::<Ipv4Addr>().ok()).is_some();
                            if valid || s == text.as_bytes() {
                                self.proc.write(address, &bytes, false)?; written.insert(address);
                            }
                        }
                    } else { let _ = label; }
                }
            }
            if written.is_empty() { return Err(format!("No validated IP field found. Try again at the game main menu. {}", errors.into_iter().take(4).collect::<Vec<_>>().join("; "))); }
            self.last_ip = text; Ok(written.len())
        }

        pub fn apply_ip(&mut self, ip: &str) -> Result<usize, String> { self.apply_ip_internal(ip) }
        pub fn set_lock(&mut self, enabled: bool, ip: &str) -> Result<(), String> {
            if enabled { self.apply_ip_internal(ip)?; self.lock_enabled = true; self.last_lock = Instant::now(); }
            else { self.lock_enabled = false; }
            Ok(())
        }
        pub fn tick(&mut self) -> Result<(), String> {
            if self.lock_enabled && self.last_lock.elapsed() >= Duration::from_millis(600) {
                self.last_lock = Instant::now();
                let ip = self.last_ip.clone();
                if let Err(error) = self.apply_ip_internal(&ip) {
                    self.lock_enabled = false;
                    return Err(error);
                }
            }
            Ok(())
        }
        pub fn set_ultrawide(&mut self, enabled: bool) -> Result<(), String> {
            self.proc.refresh_modules()?;
            if enabled { self.patches.enable_ultrawide(&self.proc)?; }
            else { self.patches.disable_ultrawide(&self.proc)?; }
            self.ultrawide_enabled = enabled;
            poke_game_window(self.proc.pid);
            Ok(())
        }
        pub fn set_fps(&mut self, enabled: bool, mode: u32) -> Result<(), String> {
            if mode != 120 && mode != 240 { return Err("FPS mode must be 120 or 240".into()); }
            self.proc.refresh_modules()?;
            if enabled { self.patches.enable_fps(&self.proc, mode)?; }
            else { self.patches.disable_fps(&self.proc)?; }
            self.fps_enabled = enabled; self.fps_mode = mode;
            poke_game_window(self.proc.pid);
            Ok(())
        }
        pub fn set_fps_mode(&mut self, mode: u32) -> Result<(), String> {
            if mode != 120 && mode != 240 { return Err("FPS mode must be 120 or 240".into()); }
            if self.fps_enabled {
                self.patches.set_fps_mode(&self.proc, mode)?;
                poke_game_window(self.proc.pid);
            }
            self.fps_mode = mode;
            Ok(())
        }
        pub fn detach(&mut self) -> Result<(), String> {
            self.lock_enabled = false;
            let result = self.patches.disable_all(&self.proc);
            if result.is_ok() { self.proc.close(); }
            result
        }
        pub fn pid(&self) -> u32 { self.proc.pid }

        /// Writes a few code bytes at a module-relative RVA of the running
        /// game, used by the session Raider patch. Refuses to write when the
        /// current memory does not match `expected_current`, and verifies the
        /// write with a read-back.
        pub fn patch_code_bytes(&mut self, rva: u64, expected_current: &[u8], new_bytes: &[u8])
            -> Result<MemoryWriteOutcome, String> {
            self.proc.refresh_modules()?;
            let module = self.proc.module(GAME_EXE)?;
            let address = module.base + rva;
            let current = self.proc.read(address, new_bytes.len())?;
            if current == new_bytes { return Ok(MemoryWriteOutcome::AlreadyMatches); }
            if current != expected_current {
                return Err(format!(
                    "The game's memory at 0x{address:X} does not match the expected original bytes; refusing to patch."
                ));
            }
            self.proc.write(address, new_bytes, true)?;
            let verified = self.proc.read(address, new_bytes.len())?;
            if verified != new_bytes {
                return Err("Live patch verification failed: the memory did not read back the new bytes.".into());
            }
            Ok(MemoryWriteOutcome::Applied)
        }

        /// Reads `len` bytes at a module-relative RVA of the running game,
        /// used to probe the session Raider patch state.
        pub fn read_code_bytes(&mut self, rva: u64, len: usize) -> Result<Vec<u8>, String> {
            self.proc.refresh_modules()?;
            let module = self.proc.module(GAME_EXE)?;
            self.proc.read(module.base + rva, len)
        }
    }
    impl Drop for GameEngine {
        fn drop(&mut self) {
            let _ = self.patches.disable_all(&self.proc);
            self.proc.close();
        }
    }

    pub fn key_down(vk: i32) -> bool {
        #[link(name = "user32")] extern "system" { fn GetAsyncKeyState(vkey: i32) -> i16; }
        unsafe { GetAsyncKeyState(vk) < 0 }
    }

    /// Pokes the game's main window with a synthetic `WM_SIZE` pair (height one
    /// pixel off, then the true height), so the engine's own WndProc re-runs its
    /// resize/reconfigure path and immediately picks up freshly (un)installed
    /// ultrawide / FPS hooks. This restores the immediate-apply behavior the
    /// 1.5.0 build introduced (without the poke, an FPS or ultrawide change only
    /// takes effect the next time the engine reconfigures itself).
    pub fn poke_game_window(pid: u32) {
        #[repr(C)]
        struct WinRect { left: i32, top: i32, right: i32, bottom: i32 }
        struct Pick { pid: u32, best: Handle, best_area: i64 }
        unsafe extern "system" fn pick_window(window: Handle, lparam: isize) -> i32 {
            let pick = unsafe { &mut *(lparam as *mut Pick) };
            let mut owner = 0u32;
            unsafe {
                GetWindowThreadProcessId(window, &mut owner);
                if owner != pick.pid { return 1; }
                if IsWindowVisible(window) == 0 { return 1; }
                let mut rect = WinRect { left: 0, top: 0, right: 0, bottom: 0 };
                if GetClientRect(window, &mut rect) == 0 { return 1; }
                let w = (rect.right - rect.left) as i64;
                let h = (rect.bottom - rect.top) as i64;
                if w <= 0 || h <= 0 { return 1; }
                let area = w * h;
                if area > pick.best_area {
                    pick.best_area = area;
                    pick.best = window;
                }
            }
            1
        }
        #[link(name = "user32")]
        extern "system" {
            fn EnumWindows(callback: Option<unsafe extern "system" fn(Handle, isize) -> i32>, lparam: isize) -> i32;
            fn GetWindowThreadProcessId(window: Handle, pid: *mut u32) -> u32;
            fn IsWindowVisible(window: Handle) -> i32;
            fn GetClientRect(window: Handle, rect: *mut WinRect) -> i32;
            fn SendMessageTimeoutW(window: Handle, message: u32, wparam: usize, lparam: isize,
                                   flags: u32, timeout: u32, result: *mut usize) -> isize;
        }
        const WM_SIZE: u32 = 0x0005;
        const SMTO_ABORTIFHUNG: u32 = 0x0002;
        unsafe {
            let mut pick = Pick { pid, best: ptr::null_mut(), best_area: 0 };
            EnumWindows(Some(pick_window), &mut pick as *mut Pick as isize);
            if pick.best.is_null() { return; }
            let mut rect = WinRect { left: 0, top: 0, right: 0, bottom: 0 };
            if GetClientRect(pick.best, &mut rect) == 0 { return; }
            let w = (rect.right - rect.left).max(1);
            let h = (rect.bottom - rect.top).max(1);
            let make_lparam = |height: i32| ((height.min(32767) as isize) << 16) | (w as isize & 0xFFFF);
            let mut result = 0usize;
            let _ = SendMessageTimeoutW(pick.best, WM_SIZE, 0, make_lparam(h - 1),
                                        SMTO_ABORTIFHUNG, 500, &mut result);
            let _ = SendMessageTimeoutW(pick.best, WM_SIZE, 0, make_lparam(h),
                                        SMTO_ABORTIFHUNG, 500, &mut result);
        }
    }

    /// True while the game executable is running (checked before any on-disk
    /// patch is applied or restored).
    pub fn game_running() -> bool {
        WinProcess::find_pid(GAME_EXE).is_ok()
    }

    /// Primary screen size in pixels (for the compact main-window sizing).
    pub fn screen_size() -> (u32, u32) {
        #[link(name = "user32")] extern "system" { fn GetSystemMetrics(index: i32) -> i32; }
        unsafe {
            let w = GetSystemMetrics(0);
            let h = GetSystemMetrics(1);
            (w.max(1) as u32, h.max(1) as u32)
        }
    }

    pub use self::GameEngine as Engine;
}

#[cfg(not(windows))]
mod win {
    pub struct Engine;
    impl Engine {
        pub fn attach(_: &str) -> Result<Self, String> { Err("Windows x64 required".into()) }
        pub fn apply_ip(&mut self, _: &str) -> Result<usize, String> { Err("Windows x64 required".into()) }
        pub fn set_lock(&mut self, _: bool, _: &str) -> Result<(), String> { Err("Windows x64 required".into()) }
        pub fn tick(&mut self) -> Result<(), String> { Ok(()) }
        pub fn set_ultrawide(&mut self, _: bool) -> Result<(), String> { Err("Windows x64 required".into()) }
        pub fn set_fps(&mut self, _: bool, _: u32) -> Result<(), String> { Err("Windows x64 required".into()) }
        pub fn set_fps_mode(&mut self, _: u32) -> Result<(), String> { Err("Windows x64 required".into()) }
        pub fn detach(&mut self) -> Result<(), String> { Ok(()) }
        pub fn pid(&self) -> u32 { 0 }
        pub fn read_ip(&mut self) -> Result<Option<String>, String> { Ok(None) }
        pub fn patch_code_bytes(&mut self, _: u64, _: &[u8], _: &[u8])
            -> Result<crate::MemoryWriteOutcome, String> { Err("Windows x64 required".into()) }
        pub fn read_code_bytes(&mut self, _: u64, _: usize) -> Result<Vec<u8>, String> { Err("Windows x64 required".into()) }
    }
    pub fn key_down(_: i32) -> bool { false }
    pub fn poke_game_window(_: u32) {}
    pub fn game_running() -> bool { false }
    pub fn screen_size() -> (u32, u32) { (1920, 1080) }
}

pub use win::{game_running, key_down, poke_game_window, screen_size, Engine};

// FFI bridge used by the C++ and Python front ends. This same Rust core powers
// the native Rust UI, so behavior stays consistent across all three packages.
struct GlobalState { engine: Option<Engine>, last_error: String }
static GLOBAL: OnceLock<Mutex<GlobalState>> = OnceLock::new();
fn global() -> &'static Mutex<GlobalState> {
    GLOBAL.get_or_init(|| Mutex::new(GlobalState { engine: None, last_error: String::new() }))
}
fn with_state<F: FnOnce(&mut GlobalState) -> Result<(), String>>(f: F) -> i32 {
    match global().lock() {
        Ok(mut state) => match f(&mut state) { Ok(()) => { state.last_error.clear(); 1 }, Err(e) => { state.last_error = e; 0 } },
        Err(_) => 0,
    }
}
fn utf16_path(p: *const u16) -> Result<String, String> {
    if p.is_null() { return Err("Null game path".into()); }
    unsafe { let mut n=0usize; while *p.add(n)!=0 && n<32768 { n+=1; } if n==32768 { return Err("Path too long".into()); }
        Ok(String::from_utf16_lossy(std::slice::from_raw_parts(p,n))) }
}
fn utf8_arg(p: *const c_char) -> Result<String, String> {
    if p.is_null() { return Err("Null string argument".into()); }
    unsafe { CStr::from_ptr(p).to_str().map(|s| s.to_string()).map_err(|e| e.to_string()) }
}
fn write_out(text: &str, out: *mut c_char, cap: usize) -> usize {
    let bytes = text.as_bytes();
    if out.is_null() || cap == 0 { return bytes.len(); }
    let n = bytes.len().min(cap - 1);
    unsafe { ptr::copy_nonoverlapping(bytes.as_ptr(), out as *mut u8, n); *out.add(n) = 0; }
    bytes.len()
}

#[no_mangle]
pub extern "C" fn dbtb_attach(path_utf16: *const u16) -> i32 {
    let path = match utf16_path(path_utf16) { Ok(x) => x, Err(e) => return with_state(|_| Err(e)) };
    with_state(|s| { s.engine = Some(Engine::attach(&path)?); Ok(()) })
}
#[no_mangle]
pub extern "C" fn dbtb_detach() -> i32 {
    with_state(|s| { if let Some(mut e) = s.engine.take() { e.detach()?; } Ok(()) })
}
#[no_mangle]
pub extern "C" fn dbtb_apply_ip(ip_utf8: *const c_char) -> i32 {
    let ip = match utf8_arg(ip_utf8) { Ok(x) => x, Err(e) => return with_state(|_| Err(e)) };
    with_state(|s| { let e=s.engine.as_mut().ok_or("Not attached")?; e.apply_ip(&ip)?; Ok(()) })
}
#[no_mangle]
pub extern "C" fn dbtb_set_lock(enabled: i32, ip_utf8: *const c_char) -> i32 {
    let ip = if ip_utf8.is_null() { String::new() } else { match utf8_arg(ip_utf8) { Ok(x)=>x,Err(e)=>return with_state(|_|Err(e)) } };
    with_state(|s| { let e=s.engine.as_mut().ok_or("Not attached")?; e.set_lock(enabled!=0, &ip)?; Ok(()) })
}
#[no_mangle]
pub extern "C" fn dbtb_set_ultrawide(enabled: i32) -> i32 {
    with_state(|s| { let e=s.engine.as_mut().ok_or("Not attached")?; e.set_ultrawide(enabled!=0) })
}
#[no_mangle]
pub extern "C" fn dbtb_set_fps(enabled: i32, mode: u32) -> i32 {
    with_state(|s| { let e=s.engine.as_mut().ok_or("Not attached")?; e.set_fps(enabled!=0, mode) })
}
#[no_mangle]
pub extern "C" fn dbtb_set_fps_mode(mode: u32) -> i32 {
    with_state(|s| { let e=s.engine.as_mut().ok_or("Not attached")?; e.set_fps_mode(mode) })
}
#[no_mangle]
pub extern "C" fn dbtb_tick() -> i32 {
    with_state(|s| { if let Some(e)=s.engine.as_mut() { e.tick()?; } Ok(()) })
}
#[no_mangle]
pub extern "C" fn dbtb_is_attached() -> i32 { global().lock().map(|s| if s.engine.is_some(){1}else{0}).unwrap_or(0) }
#[no_mangle]
pub extern "C" fn dbtb_get_last_error(out: *mut c_char, cap: usize) -> usize {
    global().lock().map(|s| write_out(&s.last_error,out,cap)).unwrap_or(0)
}
#[no_mangle]
pub extern "C" fn dbtb_get_status(out: *mut c_char, cap: usize) -> usize {
    #[cfg(windows)]
    let text = global().lock().map(|s| {
        if let Some(e)=&s.engine { format!("Attached to PID {}\nRegion: {}\nRegion lock: {}\nUltrawide: {}\nFPS: {} ({})",e.pid(),e.last_ip,if e.lock_enabled{"ON"}else{"OFF"},if e.ultrawide_enabled{"ON"}else{"OFF"},if e.fps_enabled{"ON"}else{"OFF"},e.fps_mode) }
        else { "Not attached".to_string() }
    }).unwrap_or_else(|_| "Core unavailable".to_string());
    #[cfg(not(windows))]
    let text = "Windows x64 only".to_string();
    write_out(&text,out,cap)
}
