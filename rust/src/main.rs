#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

//! DBTB Companion — compact application front end.
//!
//! Applying an IP enables the region lock automatically; Undo restores the
//! game's own region and the label shows "Unchanged Region" for privacy.
//!
//! The in-game overlay (coded from scratch on hudhook 0.9, DX11 backend,
//! vendored with an idle-frame optimization) is an injected Dear ImGui
//! panel. The app injects `dbtb_overlay.dll` while Enable overlay is ticked,
//! publishes its state through a shared section, and executes the panel's
//! commands (region/IP, premade role, ultrawide, FPS). In game the mouse
//! stays with the game while the panel is closed; holding the hotkey for
//! 1 second slides the full panel out of the chosen screen corner, frees
//! the mouse and draws the panel's own cursor; tapping the hotkey again (or
//! the panel's X button) closes the panel and gives the mouse straight
//! back, with nothing filtered. A tap while the panel is closed shows a
//! 5-second quick status whose lines the app selects with tick boxes (live
//! region, premade role, FPS unlock setting, FPS counter). Unticking Enable
//! overlay — or closing the app — ejects the DLL from the game entirely.
//!
//! Install & updates: the GitHub release feed (`updater.rs`) is checked on
//! startup when ticked and applies updates automatically — download,
//! SHA-256 verify, unpack, restart via a generated script — keeping the
//! portable zip in the app folder's `releases/` subfolder. Desktop shortcut
//! and a minimized autostart ("Start with Windows") are per-user shell
//! tasks (`shell_tasks.rs`).
//!
//! The window is resizable and maximizable: the groups reflow into up to
//! three columns to fill the space (no scrollbars at normal zoom) and the
//! UI scale grows with the window size, on top of a manual zoom (100–200%)
//! in the status bar.
//!
//! Convenience at boot: the compatibility-files and Raider patch checks run
//! automatically when the app starts, and an "auto-attach" tickbox attaches
//! whenever the game is detected (and then injects the overlay when
//! Enable overlay is ticked too).

use dbtb_core::raider_live::{ROLE_GAME_DEFAULT, ROLE_RAIDER, ROLE_SURVIVOR};
use dbtb_core::{game_running, screen_size, Engine};
mod eos_patch;
mod overlay_inject;
mod overlay_shared;
mod raider_patch;
mod shell_tasks;
mod updater;
use eframe::egui;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Single version constant for the app title, window and package.
const APP_VERSION: &str = "2.7.0";

const REGIONS: [(&str, &str); 3] = [
    ("Osaka [JP]", "1.112.102.0"),
    ("Atlanta [NA]", "68.1.5.211"),
    ("France [EU]", "1.179.112.136"),
];

const HOTKEYS: [(&str, i32); 48] = [
    ("F1", 0x70), ("F2", 0x71), ("F3", 0x72), ("F4", 0x73), ("F5", 0x74), ("F6", 0x75),
    ("F7", 0x76), ("F8", 0x77), ("F9", 0x78), ("F10", 0x79), ("F11", 0x7A), ("F12", 0x7B),
    ("A", 0x41), ("B", 0x42), ("C", 0x43), ("D", 0x44), ("E", 0x45), ("F", 0x46),
    ("G", 0x47), ("H", 0x48), ("I", 0x49), ("J", 0x4A), ("K", 0x4B), ("L", 0x4C),
    ("M", 0x4D), ("N", 0x4E), ("O", 0x4F), ("P", 0x50), ("Q", 0x51), ("R", 0x52),
    ("S", 0x53), ("T", 0x54), ("U", 0x55), ("V", 0x56), ("W", 0x57), ("X", 0x58),
    ("Y", 0x59), ("Z", 0x5A),
    ("0", 0x30), ("1", 0x31), ("2", 0x32), ("3", 0x33), ("4", 0x34),
    ("5", 0x35), ("6", 0x36), ("7", 0x37), ("8", 0x38), ("9", 0x39),
];

#[derive(Clone)]
struct Preferences {
    game_exe: String,
    region: usize,
    custom_ip: String,
    auto_attach: bool,
    overlay_auto: bool,
    overlay_vk: i32,
    overlay_ctrl: bool,
    overlay_shift: bool,
    overlay_alt: bool,
    overlay_corner: usize,
    quick_region: bool,
    quick_raider: bool,
    quick_fps: bool,
    quick_fps_counter: bool,
    premade_role: u8,
    check_updates: bool,
    desktop_shortcut: bool,
    start_with_windows: bool,
    /// Manual UI zoom on top of the OS DPI scale and the window-size factor.
    ui_zoom: f32,
}
impl Default for Preferences {
    fn default() -> Self {
        Self { game_exe: String::new(), region: 1, custom_ip: String::new(),
            auto_attach: true, overlay_auto: false, overlay_vk: 0x78, overlay_ctrl: true,
            overlay_shift: true, overlay_alt: false, overlay_corner: 0,
            quick_region: true, quick_raider: true, quick_fps: true, quick_fps_counter: true,
            premade_role: ROLE_RAIDER,
            check_updates: true, desktop_shortcut: false, start_with_windows: false,
            ui_zoom: 1.0 }
    }
}

struct Companion {
    prefs: Preferences,
    engine: Option<Engine>,
    status: String,
    lock_enabled: bool,
    ultrawide_enabled: bool,
    fps_enabled: bool,
    fps_mode: u32,
    last_tick: Instant,
    raider_patch_status: String,
    raider_applied: bool,
    raider_live_role: Option<u8>,
    raider_checked: bool,
    raider_last_error: Option<String>,
    compat_applied: bool,
    compat_checked: bool,
    compat_status: String,
    confirm_compat_patch: bool,
    last_compat_exe: String,
    game_ip: Option<String>,
    own_ip: Option<String>,
    applied_ip: Option<String>,
    last_live_refresh: Instant,
    game_is_running: bool,
    ipc: Option<overlay_inject::OverlayIpc>,
    ipc_error: String,
    overlay_injected_pid: u32,
    inject_fail_until: Instant,
    last_inject_check: Instant,
    inject_note: String,
    last_attach_check: Instant,
    attach_fail_until: Instant,
    overlay_alive: bool,
    overlay_last_seen: Instant,
    last_dll_heartbeat: u64,
    overlay_fps: u32,
    overlay_full_open: bool,
    /// The DLL's `mouse_unlocked` flag: true exactly while the in-game panel
    /// is open (the mouse is freed), false while the game has its mouse back.
    overlay_mouse_freed: bool,
    overlay_dll_error: String,
    hotkey_capture: bool,
    update_rx: Option<std::sync::mpsc::Receiver<updater::UpdateMsg>>,
    update_in_flight: bool,
    update_status: String,
    request_close: bool,
    install_status: String,
    autostart_status: String,
    start_minimized: bool,
    minimized_sent: bool,
    fit: UiFit,
}
impl Companion {
    fn new() -> Self {
        let prefs = load_prefs();
        let (ipc, ipc_error) = match overlay_inject::OverlayIpc::create() {
            Ok(ipc) => (Some(ipc), String::new()),
            Err(e) => (None, format!("The overlay shared state could not be created: {e}")),
        };
        let mut app = Self { prefs, engine: None, status: "Choose the game executable, launch the game, then attach.".into(),
            lock_enabled: false, ultrawide_enabled: false, fps_enabled: false, fps_mode: 120,
            last_tick: Instant::now(),
            raider_patch_status: "Select the game executable to inspect patch status.".into(), raider_applied: false, raider_live_role: None, raider_checked: false, raider_last_error: None,
            compat_applied: false, compat_checked: false, compat_status: "Select the game executable to inspect the compatibility files.".into(),
            confirm_compat_patch: false, last_compat_exe: String::new(),
            game_ip: None, own_ip: None, applied_ip: None,
            last_live_refresh: Instant::now().checked_sub(Duration::from_secs(30)).unwrap_or_else(Instant::now),
            game_is_running: false,
            ipc, ipc_error,
            overlay_injected_pid: 0,
            inject_fail_until: Instant::now(),
            last_inject_check: Instant::now().checked_sub(Duration::from_secs(30)).unwrap_or_else(Instant::now),
            inject_note: String::new(),
            last_attach_check: Instant::now().checked_sub(Duration::from_secs(30)).unwrap_or_else(Instant::now),
            attach_fail_until: Instant::now(),
            overlay_alive: false,
            overlay_last_seen: Instant::now().checked_sub(Duration::from_secs(30)).unwrap_or_else(Instant::now),
            last_dll_heartbeat: 0,
            overlay_fps: 0, overlay_full_open: false, overlay_mouse_freed: false,
            overlay_dll_error: String::new(),
            hotkey_capture: false,
            update_rx: None, update_in_flight: false, update_status: String::new(),
            request_close: false, install_status: String::new(), autostart_status: String::new(),
            start_minimized: std::env::args().any(|a| a.contains(shell_tasks::AUTOSTART_FLAG)),
            minimized_sent: false,
            fit: UiFit { base_ppp: None } };
        app.refresh_compat();
        // The Raider patch check is read-only as well: run both at boot so the
        // user never has to press the check buttons first.
        app.refresh_raider();
        // Autostart repair: when the pref says on, make sure the registry
        // value still exists (the user may have removed it by hand).
        #[cfg(windows)]
        {
            if app.prefs.start_with_windows {
                if let Some(exe) = Self::current_exe_path() {
                    let _ = shell_tasks::set_run_key(&exe, true);
                }
            }
        }
        // Startup update check when the tickbox is on.
        if app.prefs.check_updates {
            app.start_update_check();
        }
        app
    }

    // ---- live game state ------------------------------------------------

    /// Label describing the region the game is actually on. Anything that is
    /// neither a known region IP nor an IP applied through this app is the
    /// player's own IP, shown as "Unchanged Region" for privacy.
    fn live_region(&self) -> String {
        let Some(ip) = self.game_ip.as_deref() else { return "Unchanged Region".into() };
        if let Some((name, region_ip)) = REGIONS.iter().find(|(_, r)| *r == ip) {
            return format!("{name} - {region_ip}");
        }
        if self.applied_ip.as_deref() == Some(ip) {
            return format!("Custom - {ip}");
        }
        "Unchanged Region".into()
    }

    fn refresh_live_state(&mut self) {
        if self.last_live_refresh.elapsed() < Duration::from_secs(1) { return; }
        self.last_live_refresh = Instant::now();
        self.game_is_running = game_running();
        if let Some(engine) = self.engine.as_mut() {
            self.game_ip = engine.read_ip().ok().flatten();
        }
        // The game closed: detach automatically.
        if self.engine.is_some() && !self.game_is_running {
            self.detach();
            self.status = "Game closed; companion detached.".into();
        }
    }

    // ---- attach / detach -------------------------------------------------

    fn attach(&mut self) {
        match Engine::attach(&self.prefs.game_exe) {
            Ok(mut engine) => {
                let own = engine.read_ip().ok().flatten();
                let pid = engine.pid();
                self.own_ip = own.clone();
                self.game_ip = own;
                self.applied_ip = None;
                self.engine = Some(engine);
                self.status = "Attached. Select a region and apply it when needed.".into();
                // Probe which declared role (if any) the running game carries
                // in memory (e.g. launched from a disk-patched exe).
                self.raider_live_role = self.engine.as_mut()
                    .and_then(|e| raider_patch::live_active_role(&self.prefs.game_exe, e).ok())
                    .flatten();
                if self.prefs.overlay_auto { self.inject_at(pid); }
            }
            Err(e) => self.status = e,
        }
    }

    fn detach(&mut self) {
        self.lock_enabled = false;
        self.overlay_injected_pid = 0;
        self.overlay_alive = false;
        self.overlay_full_open = false;
        self.overlay_mouse_freed = false;
        self.raider_live_role = None;
        self.game_ip = None;
        self.own_ip = None;
        self.applied_ip = None;
        if let Some(mut e) = self.engine.take() {
            match e.detach() { Ok(()) => self.status = "Detached; installed hooks were restored where possible.".into(),
                Err(err) => self.status = format!("Detached with restoration warning: {err}") }
        } else { self.status = "Not attached.".into(); }
    }

    /// Auto-attach maintenance: while the tickbox is enabled, attaches by
    /// itself at boot and whenever the game is (re)started, as long as the
    /// compatibility files are applied — the same gate the Attach button has.
    fn maybe_auto_attach(&mut self) {
        if !self.prefs.auto_attach || self.engine.is_some() || !self.compat_applied
            || !self.game_is_running || self.prefs.game_exe.trim().is_empty() {
            return;
        }
        if self.last_attach_check.elapsed() < Duration::from_secs(2) { return; }
        if Instant::now() < self.attach_fail_until { return; }
        self.last_attach_check = Instant::now();
        self.attach();
        if self.engine.is_none() {
            // Attach failed (game still loading, permissions...): retry after
            // a short backoff instead of hammering the process every 2 s.
            self.attach_fail_until = Instant::now() + Duration::from_secs(5);
        }
    }

    // ---- compatibility files ----------------------------------------------

    fn refresh_compat(&mut self) {
        self.last_compat_exe = self.prefs.game_exe.clone();
        if self.prefs.game_exe.trim().is_empty() {
            self.compat_applied = false;
            self.compat_checked = false;
            self.compat_status = "Select the game executable to inspect the compatibility files.".into();
            return;
        }
        self.compat_checked = true;
        match eos_patch::status(&self.prefs.game_exe) {
            Ok((text, applied)) => { self.compat_applied = applied; self.compat_status = text; }
            Err(error) => { self.compat_applied = false; self.compat_status = format!("Compatibility status check failed: {error}"); }
        }
    }

    /// Read-only Raider patch inspection, run by the boot-time auto check and
    /// when the game attaches.
    fn refresh_raider(&mut self) {
        self.raider_last_error = None;
        if self.prefs.game_exe.trim().is_empty() {
            self.raider_applied = false;
            self.raider_live_role = None;
            self.raider_checked = false;
            self.raider_patch_status = "Select the game executable to inspect patch status.".into();
            return;
        }
        match raider_patch::status(&self.prefs.game_exe) {
            Ok((message, applied)) => {
                self.raider_patch_status = message;
                self.raider_applied = applied;
                self.raider_checked = true;
            }
            Err(error) => self.raider_patch_status = format!("Status check failed: {error}"),
        }
        // Session state: probe the running game's memory when attached.
        let probe = self.engine.as_mut()
            .map(|e| raider_patch::live_active_role(&self.prefs.game_exe, e).ok())
            .flatten();
        self.raider_live_role = probe.flatten();
    }

    fn apply_compat(&mut self) {
        if self.game_is_running {
            self.compat_status = "Close the game before applying the compatibility files.".into();
            return;
        }
        let message = match eos_patch::apply(&self.prefs.game_exe) {
            Ok(m) => m,
            Err(e) => format!("Compatibility file apply failed: {e}"),
        };
        match eos_patch::status(&self.prefs.game_exe) {
            Ok((text, applied)) => { self.compat_applied = applied; self.compat_status = format!("{message}\n{text}"); }
            Err(error) => { self.compat_applied = false; self.compat_status = format!("{message}\nStatus re-check failed: {error}"); }
        }
        self.compat_checked = true;
    }

    fn restore_compat(&mut self) {
        if self.game_is_running {
            self.compat_status = "Close the game before restoring the compatibility files.".into();
            return;
        }
        let message = match eos_patch::restore(&self.prefs.game_exe) {
            Ok(m) => m,
            Err(e) => format!("Compatibility file restore failed: {e}"),
        };
        match eos_patch::status(&self.prefs.game_exe) {
            Ok((text, applied)) => { self.compat_applied = applied; self.compat_status = format!("{message}\n{text}"); }
            Err(error) => { self.compat_applied = false; self.compat_status = format!("{message}\nStatus re-check failed: {error}"); }
        }
        self.compat_checked = true;
    }

    // ---- region / IP -----------------------------------------------------

    fn selected_ip(&self) -> Result<String, String> {
        let value = if self.prefs.region == 3 { self.prefs.custom_ip.trim().to_string() }
            else { REGIONS[self.prefs.region.min(2)].1.to_string() };
        let ip: std::net::Ipv4Addr = value.parse().map_err(|_| "Enter a valid IPv4 address".to_string())?;
        let out = ip.to_string();
        if out.len() + 1 > 14 { return Err("The original .CT uses a 14-byte IP string field; this address is too long".into()); }
        Ok(out)
    }

    /// Applies the selected IP and enables the region lock unconditionally.
    fn apply_ip(&mut self) {
        let ip = match self.selected_ip() { Ok(v) => v, Err(e) => { self.status = e; return; } };
        let Some(engine) = self.engine.as_mut() else { self.status = "Attach to the game first.".into(); return; };
        if self.own_ip.is_none() {
            self.own_ip = engine.read_ip().ok().flatten();
        }
        match engine.set_lock(true, &ip) {
            Ok(()) => {
                self.lock_enabled = true;
                self.applied_ip = Some(ip.clone());
                self.game_ip = engine.read_ip().ok().flatten().or(Some(ip.clone()));
                self.status = format!("Applied {ip} and enabled the region lock.");
            }
            Err(x) => { self.lock_enabled = false; self.status = x; }
        }
    }

    /// Undoes the applied IP: stops the lock, writes the game's original IP
    /// back and verifies it before reporting "Unchanged Region" again.
    fn undo_ip(&mut self) {
        let Some(engine) = self.engine.as_mut() else { self.status = "Attach to the game first.".into(); return; };
        let _ = engine.set_lock(false, "");
        self.lock_enabled = false;
        match self.own_ip.clone() {
            Some(own) => match engine.apply_ip(&own) {
                Ok(_) => {
                    let back = engine.read_ip().ok().flatten();
                    self.applied_ip = None;
                    self.game_ip = back.clone();
                    if back.as_deref() == Some(own.as_str()) {
                        self.status = "Region lock off; the game is back on your own region.".into();
                    } else {
                        self.status = format!("Region lock off; restore verification read back {}.", back.unwrap_or_default());
                    }
                }
                Err(x) => self.status = x,
            },
            None => {
                self.applied_ip = None;
                self.status = "Region lock off; no stored original IP to restore.".into();
            }
        }
    }

    // ---- display patches ---------------------------------------------------

    fn set_ultrawide(&mut self, enabled: bool) {
        match self.engine.as_mut() {
            Some(e) => match e.set_ultrawide(enabled) { Ok(()) => { self.ultrawide_enabled=enabled; self.status=if enabled {"21:9 ultrawide patch enabled.".into()} else {"Ultrawide patch disabled; original bytes restored.".into()}; }, Err(x)=>{self.ultrawide_enabled=false;self.status=x;} },
            None => { self.ultrawide_enabled=false; self.status="Attach to the game first.".into(); }
        }
    }
    fn set_fps(&mut self, enabled: bool) {
        match self.engine.as_mut() {
            Some(e) => match e.set_fps(enabled,self.fps_mode) { Ok(())=>{self.fps_enabled=enabled;self.status=if enabled {format!("FPS patch enabled ({}).",self.fps_mode)} else {"FPS patch disabled; original bytes restored.".into()};},Err(x)=>{self.fps_enabled=false;self.status=x;} },
            None => {self.fps_enabled=false;self.status="Attach to the game first.".into();}
        }
    }
    fn set_fps_mode(&mut self, mode:u32) {
        self.fps_mode=mode;
        if self.fps_enabled {
            if let Some(e)=self.engine.as_mut() { if let Err(x)=e.set_fps_mode(mode) { self.status=x; } }
        }
    }

    // ---- in-game overlay --------------------------------------------------

    fn hotkey_label(&self) -> String {
        let key = HOTKEYS.iter().find(|(_, vk)| *vk == self.prefs.overlay_vk)
            .map(|(name, _)| *name).unwrap_or("F9");
        format!("{}{}{}{}",
            if self.prefs.overlay_ctrl { "Ctrl+" } else { "" },
            if self.prefs.overlay_shift { "Shift+" } else { "" },
            if self.prefs.overlay_alt { "Alt+" } else { "" },
            key)
    }

    fn hotkey_mods(&self) -> u32 {
        let mut mods = 0;
        if self.prefs.overlay_ctrl { mods |= overlay_shared::MOD_CTRL; }
        if self.prefs.overlay_shift { mods |= overlay_shared::MOD_SHIFT; }
        if self.prefs.overlay_alt { mods |= overlay_shared::MOD_ALT; }
        mods
    }

    /// QUICK_* bits describing what the in-game quick status banner shows.
    fn quick_mask_bits(&self) -> u32 {
        let mut mask = 0;
        if self.prefs.quick_region { mask |= overlay_shared::QUICK_LIVE_REGION; }
        if self.prefs.quick_raider { mask |= overlay_shared::QUICK_RAIDER; }
        if self.prefs.quick_fps { mask |= overlay_shared::QUICK_FPS_MODE; }
        if self.prefs.quick_fps_counter { mask |= overlay_shared::QUICK_FPS_COUNTER; }
        mask
    }

    /// Manual injection (the button): ignores the auto-inject backoff.
    /// Applies the Enable-overlay tick. On: inject immediately when the game
    /// is attached (the attach watcher covers later launches). Off: eject —
    /// the DLL unhooks, unloads from the game and the mouse goes back.
    fn set_overlay_enabled(&mut self, on: bool) {
        if on {
            if let Some(pid) = self.engine.as_ref().map(|e| e.pid()).filter(|pid| *pid != 0) {
                self.inject_fail_until = Instant::now();
                self.inject_at(pid);
            } else {
                self.status = "Overlay enabled — it injects automatically when the game runs.".into();
            }
        } else {
            if let Some(ipc) = &self.ipc {
                ipc.request_eject();
            }
            self.overlay_injected_pid = 0;
            self.overlay_alive = false;
            self.overlay_full_open = false;
            self.overlay_mouse_freed = false;
            self.overlay_fps = 0;
            self.last_dll_heartbeat = 0;
            self.status = "Overlay disabled — ejected from the game; the mouse is back with the game.".into();
        }
    }

    /// Injection with status reporting and a 5 s failure backoff.
    fn inject_at(&mut self, pid: u32) {
        match overlay_inject::inject(pid) {
            Ok(()) => {
                self.overlay_injected_pid = pid;
                self.inject_note.clear();
                self.overlay_alive = false;
                self.last_dll_heartbeat = 0;
                self.status = format!(
                    "Overlay injected. In game: hold {} 1 second for the panel (it frees the mouse); tap or hold again to close it; tap when closed shows the quick status.",
                    self.hotkey_label());
            }
            Err(e) => {
                self.overlay_injected_pid = 0;
                self.inject_fail_until = Instant::now() + Duration::from_secs(5);
                self.inject_note = e.clone();
                self.status = format!("Overlay injection failed: {e}");
            }
        }
    }

    /// Auto-inject maintenance: injects after attach and re-injects after a
    /// game restart while the auto-inject tickbox is enabled.
    fn overlay_maintain(&mut self) {
        if !self.prefs.overlay_auto { return; }
        let Some(pid) = self.engine.as_ref().map(|e| e.pid()).filter(|pid| *pid != 0) else { return; };
        let same_process = self.overlay_injected_pid == pid;
        if same_process && self.overlay_alive { return; }
        if self.last_inject_check.elapsed() < Duration::from_secs(2) { return; }
        self.last_inject_check = Instant::now();
        if same_process && overlay_inject::is_injected(pid) {
            // The DLL is loaded but its heartbeat has not come up yet.
            return;
        }
        if Instant::now() < self.inject_fail_until { return; }
        self.inject_at(pid);
    }

    /// Publishes the app side of the shared block (~10 Hz). The app heartbeat
    /// itself beats from `OverlayIpc`'s background thread, independent of the
    /// UI loop, so blocked dialogs never read as "companion gone".
    fn publish_overlay(&mut self) {
        let region_label: &'static str = if self.prefs.region == 3 { "Custom IPv4" }
            else { REGIONS[self.prefs.region.min(2)].0 };
        let live = self.live_region();
        let custom = self.prefs.custom_ip.clone();
        let Some(ipc) = &self.ipc else { return };
        ipc.with(|s| {
            s.corner = self.prefs.overlay_corner as u32;
            s.hotkey_vk = self.prefs.overlay_vk;
            s.hotkey_mods = self.hotkey_mods();
            s.attached = self.engine.is_some() as u32;
            s.overlay_enabled = self.prefs.overlay_auto as u32;
            s.lock_enabled = self.lock_enabled as u32;
            s.raider_applied = (self.raider_applied || self.raider_live_role.is_some()) as u32;
            s.ultrawide_enabled = self.ultrawide_enabled as u32;
            s.fps_enabled = self.fps_enabled as u32;
            s.fps_mode = self.fps_mode;
            s.quick_mask = self.quick_mask_bits();
            s.compat_installed = self.compat_applied as u32;
            s.region_index = self.prefs.region as u32;
            overlay_shared::OverlayBlock::write_fixed(&mut s.region_text, region_label);
            overlay_shared::OverlayBlock::write_fixed(&mut s.live_text, &live);
            overlay_shared::OverlayBlock::write_fixed(&mut s.custom_ip, &custom);
        });
    }

    /// Executes commands queued by the panel (region/IP, display patches).
    fn drain_overlay_commands(&mut self) {
        // Scope the read so the borrow ends before the &mut self commands run.
        let (tail, entries) = {
            let Some(ipc) = &self.ipc else { return };
            let Some((tail, entries)) = ipc.read(|s| {
                let head = s.cmd_head;
                let tail = s.cmd_tail;
                let count = head.saturating_sub(tail).min(overlay_shared::CMD_QUEUE_LEN as u32);
                let entries: Vec<overlay_shared::CmdEntry> =
                    (tail..tail + count).map(|i| s.cmd_slot(i)).collect();
                (tail, entries)
            }) else { return };
            (tail, entries)
        };
        if entries.is_empty() { return; }
        let consumed = entries.len() as u32;
        for entry in entries {
            match entry.cmd {
                overlay_shared::CMD_REGION_PREV => {
                    self.prefs.region = if self.prefs.region == 0 { 3 } else { self.prefs.region - 1 };
                    save_prefs(&self.prefs);
                }
                overlay_shared::CMD_REGION_NEXT => {
                    self.prefs.region = (self.prefs.region + 1) % 4;
                    save_prefs(&self.prefs);
                }
                overlay_shared::CMD_APPLY_IP => self.apply_ip(),
                overlay_shared::CMD_UNDO_IP => self.undo_ip(),
                overlay_shared::CMD_SET_CUSTOM_IP => {
                    self.prefs.custom_ip = overlay_shared::OverlayBlock::read_fixed(&entry.arg_ip);
                    save_prefs(&self.prefs);
                }
                overlay_shared::CMD_TOGGLE_ULTRAWIDE => { let enabled = !self.ultrawide_enabled; self.set_ultrawide(enabled); }
                overlay_shared::CMD_TOGGLE_FPS => { let enabled = !self.fps_enabled; self.set_fps(enabled); }
                overlay_shared::CMD_SET_FPS_MODE => self.set_fps_mode(entry.arg_u32),
                overlay_shared::CMD_APPLY_FPS => {
                    let mode = entry.arg_u32;
                    if mode == 120 || mode == 240 {
                        if self.fps_enabled {
                            self.set_fps_mode(mode);
                        } else {
                            self.fps_mode = mode;
                            self.set_fps(true);
                        }
                    }
                }
                overlay_shared::CMD_RAIDER_APPLY => self.overlay_set_raider(true),
                overlay_shared::CMD_RAIDER_RESTORE => self.overlay_set_raider(false),
                _ => {}
            }
        }
        if let Some(ipc) = &self.ipc {
            ipc.with(|s| { s.cmd_tail = tail.wrapping_add(consumed); });
        }
    }

    /// Executes the panel's premade role switch — the same paths as the
    /// Premade role patch group's Apply and Restore buttons. A no-op while
    /// the companion is not attached (the panel shows that state itself).
    fn overlay_set_raider(&mut self, apply: bool) {
        let Some(engine) = self.engine.as_mut() else { return };
        let result = if apply {
            self.prefs.premade_role = ROLE_RAIDER;
            save_prefs(&self.prefs);
            raider_patch::apply_live(&self.prefs.game_exe, engine, ROLE_RAIDER)
        } else {
            raider_patch::undo_live(&self.prefs.game_exe, engine)
        };
        match result {
            Ok(message) => {
                self.raider_patch_status = message;
                self.raider_live_role = if apply { Some(ROLE_RAIDER) } else { None };
                self.raider_checked = true;
                self.raider_last_error = None;
            }
            Err(error) => {
                let text = if apply {
                    format!("Patch failed: {error}")
                } else {
                    format!("Restore failed: {error}")
                };
                self.raider_patch_status = text.clone();
                self.raider_last_error = Some(text);
            }
        }
    }

    // ---- install & updates ----------------------------------------------

    /// This application's exe (the target of shortcut/pin/autostart).
    fn current_exe_path() -> Option<PathBuf> {
        std::env::current_exe().ok()
    }

    /// Starts a background update check unless one is already running.
    fn start_update_check(&mut self) {
        if self.update_in_flight {
            return;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        self.update_rx = Some(rx);
        self.update_in_flight = true;
        self.update_status = "Checking for updates…".into();
        updater::spawn_check(APP_VERSION, tx);
    }

    /// Applies the desktop-shortcut tickbox (create on tick, remove on untick).
    fn apply_desktop_shortcut(&mut self) {
        let result = match Self::current_exe_path() {
            Some(exe) => shell_tasks::set_desktop_shortcut(&exe, self.prefs.desktop_shortcut),
            None => Err("Cannot locate this application's exe.".into()),
        };
        self.install_status = result.unwrap_or_else(|e| format!("Desktop shortcut: {e}"));
    }

    /// Applies the autostart tickbox (Run key add or remove).
    fn apply_autostart(&mut self) {
        let result = match Self::current_exe_path() {
            Some(exe) => shell_tasks::set_run_key(&exe, self.prefs.start_with_windows),
            None => Err("Cannot locate this application's exe.".into()),
        };
        self.autostart_status = result.unwrap_or_else(|e| format!("Autostart: {e}"));
    }

    /// Opens the app folder's `releases` subfolder (portable copies).
    fn open_releases_folder(&mut self) {
        let Some(app_dir) = updater::exe_dir() else {
            self.install_status = "Cannot locate the application folder.".into();
            return;
        };
        let dir = app_dir.join("releases");
        if let Err(e) = fs::create_dir_all(&dir) {
            self.install_status = format!("releases folder: {e}");
            return;
        }
        let result = Self::explorer_open(&dir);
        self.install_status = result.unwrap_or_else(|e| e);
    }

    #[cfg(windows)]
    fn explorer_open(dir: &Path) -> Result<String, String> {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        std::process::Command::new("explorer")
            .arg(dir)
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map(|_| format!("Opened {}.", dir.display()))
            .map_err(|e| format!("explorer: {e}"))
    }

    #[cfg(not(windows))]
    fn explorer_open(dir: &Path) -> Result<String, String> {
        Err(format!("The folder opens on Windows: {}", dir.display()))
    }

    /// Mirrors the DLL's live status (heartbeat, FPS, panel state, mouse) for
    /// the status line and marks the DLL dead after 2 s of silence.
    fn poll_overlay_status(&mut self) {
        let Some(ipc) = &self.ipc else { return };
        let snapshot = ipc.read(|s| (s.dll_heartbeat, s.dll_fps, s.full_open, s.mouse_unlocked,
            overlay_shared::OverlayBlock::read_fixed(&s.dll_error)));
        let Some((heartbeat, fps, full_open, mouse_unlocked, dll_error)) = snapshot else { return };
        if heartbeat != self.last_dll_heartbeat {
            self.last_dll_heartbeat = heartbeat;
            self.overlay_alive = true;
            self.overlay_fps = fps;
            self.overlay_full_open = full_open != 0;
            self.overlay_mouse_freed = mouse_unlocked != 0;
            self.overlay_dll_error = dll_error;
            self.overlay_last_seen = Instant::now();
        } else if self.overlay_alive && self.overlay_last_seen.elapsed() > Duration::from_secs(2) {
            self.overlay_alive = false;
            self.overlay_full_open = false;
            self.overlay_mouse_freed = false;
        }
    }

    /// Status line for the Overlay group: (text, color).
    fn overlay_note(&self) -> (String, egui::Color32) {
        let green = egui::Color32::from_rgb(120, 200, 120);
        let amber = egui::Color32::from_rgb(225, 170, 90);
        let gray = egui::Color32::GRAY;
        if !self.ipc_error.is_empty() { return (self.ipc_error.clone(), amber); }
        if self.overlay_alive {
            let mut note = format!("active · {} FPS", self.overlay_fps);
            if self.overlay_mouse_freed {
                note.push_str(" · panel open — mouse freed");
            } else {
                note.push_str(" · panel closed — the game has the mouse");
            }
            if !self.overlay_dll_error.is_empty() { note.push_str(&format!(" · {}", self.overlay_dll_error)); }
            return (note, green);
        }
        if self.overlay_injected_pid != 0 {
            return ("injected; waiting for the game's frames…".into(), gray);
        }
        if !self.inject_note.is_empty() { return (format!("injection failed: {}", self.inject_note), amber); }
        if !self.prefs.overlay_auto {
            return ("disabled — the game has its mouse".into(), gray);
        }
        ("enabled — injects when the game runs".into(), gray)
    }

    /// Captures a pressed key as the overlay hotkey (Esc cancels).
    fn capture_hotkey_event(&mut self, ctx: &egui::Context) {
        if !self.hotkey_capture { return; }
        let event = ctx.input(|input| input.raw.events.iter().find_map(|event| match event {
            egui::Event::Key { key, pressed: true, modifiers, .. } => Some((*key, *modifiers)),
            _ => None,
        }));
        if let Some((key, modifiers)) = event {
            if key == egui::Key::Escape {
                self.hotkey_capture = false;
                self.status = "Overlay hotkey assignment cancelled.".into();
                return;
            }
            let raw_name = format!("{key:?}");
            let name = raw_name.strip_prefix("Num").unwrap_or(&raw_name).to_string();
            if let Some((_, vk)) = HOTKEYS.iter().find(|(label, _)| label.eq_ignore_ascii_case(&name)) {
                self.prefs.overlay_vk = *vk;
                self.prefs.overlay_ctrl = modifiers.ctrl;
                self.prefs.overlay_shift = modifiers.shift;
                self.prefs.overlay_alt = modifiers.alt;
                self.hotkey_capture = false;
                self.status = format!("Overlay hotkey assigned: {}", self.hotkey_label());
                save_prefs(&self.prefs);
            } else {
                self.status = "Unsupported key. Choose F1-F12, A-Z or 0-9; press Esc to cancel.".into();
            }
        }
    }

    // ---- per-frame tick ---------------------------------------------------

    fn tick(&mut self) {
        if self.last_tick.elapsed() >= Duration::from_millis(100) {
            self.refresh_live_state();
            self.maybe_auto_attach();
            if let Some(e) = self.engine.as_mut() {
                if let Err(x) = e.tick() { self.status = format!("Region lock stopped: {x}"); self.lock_enabled = false; }
            }
            self.publish_overlay();
            self.drain_overlay_commands();
            self.overlay_maintain();
            self.poll_overlay_status();
            self.last_tick = Instant::now();
        }
    }
}

impl eframe::App for Companion {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Update-check results arrive on a channel from the background thread.
        let mut update_msgs = Vec::new();
        if let Some(rx) = &self.update_rx {
            while let Ok(msg) = rx.try_recv() {
                update_msgs.push(msg);
            }
        }
        for msg in update_msgs {
            match msg {
                updater::UpdateMsg::Status(text) => self.update_status = text,
                updater::UpdateMsg::Failed(text) => {
                    self.update_status = format!("Update check: {text}");
                    self.update_in_flight = false;
                    self.update_rx = None;
                }
                updater::UpdateMsg::Ready { bat, zip, name, version } => {
                    let applied = updater::stage_and_spawn(&bat, &zip, &name)
                        .map(|kept| format!("Update {version} installed — restarting. Portable copy: {kept}"))
                        .map_err(|e| format!("Update failed: {e}"));
                    self.update_in_flight = false;
                    self.update_rx = None;
                    match applied {
                        Ok(text) => { self.update_status = text; self.request_close = true; }
                        Err(text) => self.update_status = text,
                    }
                }
            }
        }
        // Autostart launches open minimized; the user restores via taskbar.
        if self.start_minimized && !self.minimized_sent {
            self.minimized_sent = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
        }
        self.capture_hotkey_event(ctx);
        self.tick();
        // Header (pinned top panel), status bar + UI-scale dropdown (pinned
        // bottom panel) and the groups flowing in 1-3 responsive columns
        // between them: the window is resizable and maximizable, and nothing
        // scrolls at normal zoom.
        egui::TopBottomPanel::top("header").show(ctx, |ui| {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.heading(format!("🎮 DBTB Companion {APP_VERSION}"));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let (color, text) = if self.engine.is_some() {
                        (egui::Color32::from_rgb(120,200,120), "● Attached")
                    } else {
                        (egui::Color32::from_rgb(225,170,90), "● Not attached")
                    };
                    ui.colored_label(color, text);
                });
            });
            ui.add_space(2.0);
        });
        egui::TopBottomPanel::bottom("statusbar").show(ctx, |ui| {
            ui.separator();
            ui.add_space(2.0);
            ui.horizontal(|ui| {
                ui.label(&self.status);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    // Fixed zoom steps as a dropdown — the slider invited
                    // values in between that made rows wrap unpredictably.
                    let zoom = self.prefs.ui_zoom;
                    egui::ComboBox::from_id_salt("ui-scale")
                        .selected_text(format!("{}%", (zoom * 100.0).round() as i32))
                        .width(76.0)
                        .show_ui(ui, |ui| {
                            for pct in [100, 125, 150, 175, 200] {
                                let value = pct as f32 / 100.0;
                                if ui.selectable_label((zoom - value).abs() < 0.005, format!("{pct}%"))
                                    .clicked() {
                                    self.prefs.ui_zoom = value;
                                    save_prefs(&self.prefs);
                                }
                            }
                        })
                        .response
                        .on_hover_text("Zoom the whole interface. Fixed steps keep every row laid out as designed.");
                    if ui.button("💾").on_hover_text("Save preferences.").clicked() { save_prefs(&self.prefs); }
                    ui.label("ℹ").on_hover_text(
                        "Memory patches may be detected or violate game rules; game updates can invalidate signatures.");
                });
            });
            ui.add_space(2.0);
        });
        egui::CentralPanel::default().show(ctx, |ui| {
            let width = ui.available_width();
            // Narrow window: one column with everything. Medium: two balanced
            // columns. Wide: three, so a maximized window shows every group
            // with room to spare. `columns` gives each column the full
            // remaining height and a proper top-down layout — a plain child
            // inside a horizontal row would inherit the horizontal layout and
            // flow the groups side by side. A column only scrolls if the user
            // zoom makes its content taller than the window.
            let columns: &[&[fn(&mut Self, &mut egui::Ui)]] = if width < 700.0 {
                &[&[Self::group_game, Self::group_compat, Self::group_role,
                    Self::group_region, Self::group_display, Self::group_overlay,
                    Self::group_install]]
            } else if width < 1150.0 {
                &[&[Self::group_game, Self::group_compat, Self::group_role, Self::group_display],
                  &[Self::group_region, Self::group_overlay, Self::group_install]]
            } else {
                &[&[Self::group_game, Self::group_compat],
                  &[Self::group_role, Self::group_region, Self::group_display],
                  &[Self::group_overlay, Self::group_install]]
            };
            let num = columns.len();
            ui.columns(num, |column_uis| {
                for (column, ui) in columns.iter().zip(column_uis.iter_mut()) {
                    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                        for group in *column {
                            group(self, ui);
                            ui.add_space(6.0);
                        }
                    });
                }
            });
        });

        // Scale the UI with the window size and the user zoom (see
        // apply_ui_scale).
        apply_ui_scale(ctx, &mut self.fit, self.prefs.ui_zoom);
        if self.request_close {
            self.request_close = false;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }

        if self.confirm_compat_patch {
            let mut apply_files = false;
            let mut cancel_files = false;
            egui::Window::new("Confirm compatibility files")
                .collapsible(false)
                .resizable(false)
                .show(ctx, |ui| {
                    ui.label("start_game.exe and EOSSDK-Win64-Shipping.dll will be replaced on disk.");
                    ui.label("Close the game and its launcher completely.");
                    ui.horizontal(|ui| {
                        if ui.button("Apply files").clicked() { apply_files = true; }
                        if ui.button("Cancel").clicked() { cancel_files = true; }
                    });
                });
            if apply_files {
                self.apply_compat();
                self.confirm_compat_patch = false;
            } else if cancel_files {
                self.confirm_compat_patch = false;
            }
        }

        ctx.request_repaint_after(Duration::from_millis(50));
    }
}

impl Companion {
    // ---- UI groups (update() arranges them in responsive columns) -------

    /// Game executable, attach state and auto-attach.
    fn group_game(&mut self, ui: &mut egui::Ui) {
        ui.group(|ui| {
            ui.set_min_width(ui.available_width());
            ui.heading("🎮 Game").on_hover_text("Select DRAGON BALL THE BREAKERS.exe, start the game, then attach.");
            ui.horizontal_wrapped(|ui| {
                let exe_response = ui.add(egui::TextEdit::singleline(&mut self.prefs.game_exe)
                    .hint_text("Path to DRAGON BALL THE BREAKERS.exe")
                    .desired_width((ui.available_width() * 0.5).max(160.0)));
                if exe_response.lost_focus() && self.prefs.game_exe != self.last_compat_exe {
                    self.refresh_compat(); save_prefs(&self.prefs);
                }
                if ui.button("📂 Browse").on_hover_text("Browse for the game executable.").clicked() {
                    if let Some(path) = rfd::FileDialog::new().add_filter("Game executable", &["exe"]).pick_file() {
                        self.prefs.game_exe = path.display().to_string(); save_prefs(&self.prefs); self.refresh_compat();
                    }
                }
                if self.engine.is_none() {
                    if ui.add_enabled(self.compat_applied, egui::Button::new("▶ Attach"))
                        .on_disabled_hover_text("Apply the compatibility files first.")
                        .on_hover_text("Attach to the running game process.")
                        .clicked() { self.attach(); save_prefs(&self.prefs); }
                } else if ui.button("⏹ Detach").on_hover_text("Detach, restore installed hooks where possible, and turn off auto-attach.").clicked() {
                    // Detaching is a deliberate opt-out: also untick
                    // auto-attach so the companion does not re-attach
                    // while the game keeps running.
                    self.prefs.auto_attach = false;
                    save_prefs(&self.prefs);
                    self.detach();
                }
            });
            let mut auto_attach = self.prefs.auto_attach;
            if ui.checkbox(&mut auto_attach, "Auto-attach when the game runs").on_hover_text(
                "At launch and whenever the game is detected, the companion attaches by itself (the compatibility files must be applied). With auto-inject enabled the overlay is injected too.")
                .changed() { self.prefs.auto_attach = auto_attach; save_prefs(&self.prefs); }
            if !self.compat_applied {
                ui.colored_label(egui::Color32::from_rgb(225,170,90),
                    "🔒 Locked until the compatibility files are applied.");
            }
        });
    }

    /// Compatibility files check / apply / restore.
    fn group_compat(&mut self, ui: &mut egui::Ui) {
        ui.group(|ui| {
            ui.set_min_width(ui.available_width());
            ui.heading("🛡 Compatibility files").on_hover_text(
                "Replaces start_game.exe and EOSSDK-Win64-Shipping.dll with the supplied files; verified backups are made first.");
            ui.horizontal(|ui| {
                let path_set = !self.prefs.game_exe.trim().is_empty();
                // Checking is a read-only inspection of the two files on
                // disk, so it always works while a game executable is
                // selected — even while the game is running.
                let can_check = path_set;
                let can_patch = path_set && !self.game_is_running;
                if ui.add_enabled(can_check, egui::Button::new("🔍 Check"))
                    .on_disabled_hover_text("Select the game executable first.")
                    .on_hover_text("Inspect which compatibility files are currently installed.")
                    .clicked() { self.refresh_compat(); }
                if ui.add_enabled(can_patch, egui::Button::new("✔ Apply…"))
                    .on_disabled_hover_text("Close the game first.")
                    .on_hover_text("Replace both files with the supplied ones.")
                    .clicked() { self.confirm_compat_patch = true; }
                if ui.add_enabled(can_patch, egui::Button::new("🔄 Restore"))
                    .on_disabled_hover_text("Close the game first.")
                    .on_hover_text("Put the original files back from the verified backups.")
                    .clicked() { self.restore_compat(); }
            });
            if self.compat_checked {
                let (marker, color, text) = if self.compat_applied {
                    ("✔", egui::Color32::from_rgb(120,200,120), "Compatibility files applied")
                } else {
                    ("⚠", egui::Color32::from_rgb(225,170,90), "Compatibility files not applied")
                };
                ui.horizontal(|ui| {
                    ui.colored_label(color, marker);
                    ui.label(text).on_hover_text(&self.compat_status);
                });
            } else {
                ui.label(&self.compat_status);
            }
        });
    }

    /// Premade role patch indicator and buttons.
    fn group_role(&mut self, ui: &mut egui::Ui) {
        ui.group(|ui| {
            ui.set_min_width(ui.available_width());
            ui.heading("😈 Premade role patch").on_hover_text(
                "One-click role declaration for premade queues: Apply declares this member as the Raider while the party queues (session-only memory patch); Restore removes it again. Unpatched members queue as Survivor.");
            ui.add_space(4.0);
            // One indicator: the role this member will declare in premade
            // queues. Raider while the patch is live (or present on disk
            // from an earlier apply), Survivor otherwise.
            let (role_color, role_label, role_detail) = if self.raider_live_role.is_some() && self.raider_applied {
                (egui::Color32::from_rgb(120,200,120), premade_role_label(ROLE_RAIDER),
                 "Raider — patch present on disk (applies at every game launch) and active in the running game.".to_string())
            } else if self.raider_live_role.is_some() {
                (egui::Color32::from_rgb(120,200,120), premade_role_label(ROLE_RAIDER),
                 "Raider — session-only patch of the running game's memory; reverts when the game closes.".to_string())
            } else if self.raider_applied {
                (egui::Color32::from_rgb(120,200,120), premade_role_label(ROLE_RAIDER),
                 "Raider — patch present on disk from an earlier apply; it declares Raider at every game launch.".to_string())
            } else {
                (egui::Color32::from_rgb(210,210,210), premade_role_label(ROLE_SURVIVOR),
                 "Survivor — no patch applied. Premade members queue as Survivor by default; Apply declares this member as the Raider.".to_string())
            };
            ui.horizontal(|ui| {
                ui.label("Current role:");
                ui.colored_label(role_color, role_label)
                    .on_hover_text(role_detail);
            });
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                let path_set = !self.prefs.game_exe.trim().is_empty();
                // The patch is applied to the running game's memory
                // (Windows maps a running executable's image read-only);
                // nothing is ever written to disk.
                let can_patch = path_set && self.engine.is_some();
                if ui.add_enabled(can_patch, egui::Button::new("✔ Apply"))
                    .on_disabled_hover_text("Attach to the running game first.")
                    .on_hover_text("Declare this member as the Raider in premade queues: applies the role patch to the running game's memory (session-only: reverts when the game closes, nothing is written to disk). Declare Raider in only one member per premade — the match has a single Raider slot.")
                    .clicked() {
                    self.prefs.premade_role = ROLE_RAIDER;
                    save_prefs(&self.prefs);
                    let result = self.engine.as_mut()
                        .map(|e| raider_patch::apply_live(&self.prefs.game_exe, e, ROLE_RAIDER));
                    match result {
                        Some(Ok(message)) => {
                            self.raider_patch_status = message;
                            self.raider_live_role = Some(ROLE_RAIDER);
                            self.raider_checked = true;
                            self.raider_last_error = None;
                        }
                        Some(Err(error)) => {
                            self.raider_patch_status = format!("Patch failed: {error}");
                            self.raider_last_error = Some(format!("Patch failed: {error}"));
                        }
                        None => {}
                    }
                }
                if ui.add_enabled(can_patch, egui::Button::new("🔄 Restore"))
                    .on_disabled_hover_text("Attach to the running game first.")
                    .on_hover_text("Remove the patch from the running game's memory; the member queues as Survivor again (the premade host and unpatched members always queue as Survivor). Nothing is written to disk.")
                    .clicked() {
                    let result = self.engine.as_mut()
                        .map(|e| raider_patch::undo_live(&self.prefs.game_exe, e));
                    match result {
                        Some(Ok(message)) => {
                            self.raider_patch_status = message;
                            self.raider_live_role = None;
                            self.raider_checked = true;
                            self.raider_last_error = None;
                        }
                        Some(Err(error)) => {
                            self.raider_patch_status = format!("Restore failed: {error}");
                            self.raider_last_error = Some(format!("Restore failed: {error}"));
                        }
                        None => {}
                    }
                }
            });
            // The indicator doubles as the error line when the last
            // operation failed, so failures stay visible without adding
            // permanent text.
            if let Some(error) = &self.raider_last_error {
                ui.colored_label(egui::Color32::from_rgb(225,170,90), format!("⚠ {error}"));
            }
        });
    }

    /// Region / IP selection and apply / undo.
    fn group_region(&mut self, ui: &mut egui::Ui) {
        ui.group(|ui| {
            ui.set_min_width(ui.available_width());
            ui.heading("🌐 Region / IP").on_hover_text(
                "Writes the selected server IP into the game process; it does not change your public IP.");
            ui.horizontal(|ui| {
                ui.label("Region:");
                let (text, color) = if self.engine.is_some() {
                    (self.live_region(), egui::Color32::from_rgb(120,200,120))
                } else if self.game_is_running {
                    ("unknown — attach to read the game's current region".to_string(),
                     egui::Color32::from_rgb(225,170,90))
                } else {
                    ("Unchanged Region (game not running)".to_string(), egui::Color32::GRAY)
                };
                ui.colored_label(color, text);
            }).response.on_hover_text(
                "The region the game is actually on right now — the same label the overlay's quick status shows. \"Unchanged Region\" means your own IP is in use; a custom or region IP shows the name and address.");
            ui.horizontal(|ui| {
                egui::ComboBox::from_id_salt("region")
                    .selected_text(if self.prefs.region == 3 { "Custom IPv4" } else { REGIONS[self.prefs.region.min(2)].0 })
                    .show_ui(ui, |ui| {
                        for (idx, (name, _)) in REGIONS.iter().enumerate() { ui.selectable_value(&mut self.prefs.region, idx, *name); }
                        ui.selectable_value(&mut self.prefs.region, 3, "Custom IPv4");
                    });
                if self.prefs.region == 3 {
                    ui.add(egui::TextEdit::singleline(&mut self.prefs.custom_ip)
                        .hint_text("IPv4").desired_width(120.0));
                }
            });
            ui.horizontal(|ui| {
                let can_ip = self.engine.is_some();
                if self.lock_enabled {
                    if ui.add_enabled(can_ip, egui::Button::new("↩ Undo region"))
                        .on_disabled_hover_text("Attach to the running game first.")
                        .on_hover_text("Stop the lock and restore the game's original region.")
                        .clicked() { self.undo_ip(); }
                } else if ui.add_enabled(can_ip, egui::Button::new("✔ Apply IP"))
                    .on_disabled_hover_text("Attach to the running game first.")
                    .on_hover_text("Apply the selected IP and enable the region lock.")
                    .clicked() { self.apply_ip(); }
                if self.lock_enabled {
                    ui.colored_label(egui::Color32::from_rgb(120,200,120), "🔒 IP lock ON");
                }
            });
        });
    }

    /// Ultrawide and FPS patches.
    fn group_display(&mut self, ui: &mut egui::Ui) {
        ui.add_enabled_ui(self.engine.is_some() && self.compat_applied, |ui| {
            ui.group(|ui| {
                ui.set_min_width(ui.available_width());
                ui.heading("🖥 Display").on_hover_text(
                    "Ultrawide 21:9 and FPS unlock; Mode picks 120 or 240.");
                ui.horizontal(|ui| {
                    let mut wide = self.ultrawide_enabled;
                    if ui.checkbox(&mut wide, "21:9").on_hover_text("Enable the 21:9 ultrawide fixes.").changed() { self.set_ultrawide(wide); }
                    let mut fps = self.fps_enabled;
                    if ui.checkbox(&mut fps, "FPS").on_hover_text("Enable the FPS and input-buffer patch.").changed() { self.set_fps(fps); }
                    let selected = if self.fps_mode == 240 { "240" } else { "120" };
                    egui::ComboBox::from_id_salt("fps-mode").selected_text(selected).width(70.0).show_ui(ui, |ui| {
                        if ui.selectable_label(self.fps_mode == 120, "120").clicked() { self.set_fps_mode(120); }
                        if ui.selectable_label(self.fps_mode == 240, "240").clicked() { self.set_fps_mode(240); }
                    });
                });
            });
        });
    }

    /// Overlay enable tick, hotkey, quick status lines and corner.
    fn group_overlay(&mut self, ui: &mut egui::Ui) {
        ui.group(|ui| {
            ui.set_min_width(ui.available_width());
            ui.heading("👁 Overlay").on_hover_text(
                "Injected Dear ImGui panel (hudhook 0.9, DX11). Hold the hotkey 1 s to slide in the full panel and free the mouse; tap or hold again to close it. A tap while it is closed shows the 5 s quick status.");
            ui.horizontal(|ui| {
                let mut enabled = self.prefs.overlay_auto;
                if ui.checkbox(&mut enabled, "Enable overlay").on_hover_text(
                    "Injects dbtb_overlay.dll when the game runs and keeps it injected until you untick this or close the companion. The game keeps its mouse while the panel is closed; in game, hold the hotkey 1 s — the panel slides in, frees the mouse and shows its own cursor — and tapping the hotkey again (or the panel's X button) hands the mouse straight back. Unticking — or closing this app — ejects the DLL.")
                    .changed() {
                    self.prefs.overlay_auto = enabled; save_prefs(&self.prefs);
                    self.set_overlay_enabled(enabled);
                }
            });
            ui.horizontal(|ui| {
                let (note, color) = self.overlay_note();
                ui.colored_label(color, "🎮");
                ui.small(format!("Overlay: {note}")).on_hover_text(
                    "Injected and idle: the game has the mouse. Hold the hotkey 1 s in game — the panel slides in from the chosen corner and frees the mouse; tap or hold again closes it. Untick or close the app to eject.");
            });
            ui.horizontal_wrapped(|ui| {
                ui.label("Key");
                let current = HOTKEYS.iter().find(|(_, vk)| *vk == self.prefs.overlay_vk).map(|(n, _)| *n).unwrap_or("F9");
                egui::ComboBox::from_id_salt("overlay-key").selected_text(current).width(70.0).show_ui(ui, |ui| {
                    for (name, vk) in HOTKEYS { if ui.selectable_label(self.prefs.overlay_vk == vk, name).clicked() { self.prefs.overlay_vk = vk; save_prefs(&self.prefs); } }
                });
                let mut mods_changed = false;
                mods_changed |= ui.checkbox(&mut self.prefs.overlay_ctrl, "Ctrl").changed();
                mods_changed |= ui.checkbox(&mut self.prefs.overlay_shift, "Shift").changed();
                mods_changed |= ui.checkbox(&mut self.prefs.overlay_alt, "Alt").changed();
                if mods_changed { save_prefs(&self.prefs); }
                if ui.button("Assign key").on_hover_text("Assign the overlay hotkey by pressing a key (Esc cancels).").clicked() {
                    self.hotkey_capture = true;
                    self.status = "Press a supported key combination. Press Esc to cancel.".into();
                }
                if self.hotkey_capture { ui.colored_label(egui::Color32::YELLOW, "…"); }
            });
            ui.horizontal_wrapped(|ui| {
                ui.label("Quick status");
                let mut region = self.prefs.quick_region;
                let mut raider = self.prefs.quick_raider;
                let mut fps_mode = self.prefs.quick_fps;
                let mut fps_counter = self.prefs.quick_fps_counter;
                let mut changed = false;
                changed |= ui.checkbox(&mut region, "Region").changed();
                changed |= ui.checkbox(&mut raider, "Raider").changed();
                changed |= ui.checkbox(&mut fps_mode, "FPS unlock").changed();
                changed |= ui.checkbox(&mut fps_counter, "FPS counter").changed();
                if changed {
                    self.prefs.quick_region = region;
                    self.prefs.quick_raider = raider;
                    self.prefs.quick_fps = fps_mode;
                    self.prefs.quick_fps_counter = fps_counter;
                    save_prefs(&self.prefs);
                }
            }).response.on_hover_text(
                "Lines shown by the in-game quick status banner (hotkey tap). At least one item keeps the banner visible.");
            ui.horizontal(|ui| {
                ui.label("Corner");
                const CORNERS: [(usize, &str); 4] =
                    [(0, "Top left"), (1, "Top right"), (2, "Bottom left"), (3, "Bottom right")];
                let current = CORNERS.iter().find(|(idx, _)| *idx == self.prefs.overlay_corner)
                    .map(|(_, name)| *name).unwrap_or("Top left");
                egui::ComboBox::from_id_salt("overlay-corner").selected_text(current).width(110.0).show_ui(ui, |ui| {
                    for (idx, name) in CORNERS {
                        if ui.selectable_label(self.prefs.overlay_corner == idx, name).clicked() {
                            self.prefs.overlay_corner = idx; save_prefs(&self.prefs);
                        }
                    }
                });
            });
        });
    }

    /// Update feed, shortcuts, autostart and releases folder.
    fn group_install(&mut self, ui: &mut egui::Ui) {
        ui.group(|ui| {
            ui.set_min_width(ui.available_width());
            ui.heading("📦 Install & updates").on_hover_text(
                "Update feed, shortcuts and autostart — all per-user, nothing needs admin rights.");
            ui.horizontal(|ui| {
                let mut check = self.prefs.check_updates;
                if ui.checkbox(&mut check, "Check for updates on startup").on_hover_text(
                    "Queries the GitHub release feed when the companion starts and applies an update automatically (download → verify → restart).").changed() {
                    self.prefs.check_updates = check; save_prefs(&self.prefs);
                }
                if ui.add_enabled(!self.update_in_flight, egui::Button::new("Check now")).on_hover_text(
                    "Checks the release feed now.").clicked() {
                    self.start_update_check();
                }
            });
            ui.label(&self.update_status);
            ui.horizontal_wrapped(|ui| {
                let mut shortcut = self.prefs.desktop_shortcut;
                if ui.checkbox(&mut shortcut, "Desktop shortcut").on_hover_text(
                    "Creates (or removes) a DBTB Companion shortcut on your desktop.").changed() {
                    self.prefs.desktop_shortcut = shortcut; save_prefs(&self.prefs);
                    self.apply_desktop_shortcut();
                }
                if ui.button("Open releases folder").on_hover_text(
                    "Shows the releases subfolder in the app folder (downloaded portable packages).").clicked() {
                    self.open_releases_folder();
                }
            });
            ui.label(&self.install_status);
            let mut autostart = self.prefs.start_with_windows;
            if ui.checkbox(&mut autostart, "Start with Windows (attaches when Breakers runs)").on_hover_text(
                "Adds the companion to your user's autostart list, launched minimized. With Auto-attach on, it attaches — and auto-injects — the moment the game starts. Windows has no supported launch-on-process-start trigger, so autostart minimized is the reliable way to be ready when Breakers runs.").changed() {
                self.prefs.start_with_windows = autostart; save_prefs(&self.prefs);
                self.apply_autostart();
            }
            ui.label(&self.autostart_status);
        });
    }
}

impl Drop for Companion {
    fn drop(&mut self) {
        // Undo the injection: flip the enable flag so the DLL unhooks and
        // unloads itself (its cursor hooks are disabled first, so the game
        // regains its original mouse control). The heartbeat thread inside
        // OverlayIpc stops on its drop — the frozen heartbeat is the eject
        // backstop if the game stopped presenting.
        if let Some(ipc) = &self.ipc {
            ipc.with(|s| { s.attached = 0; s.overlay_enabled = 0; });
        }
    }
}

fn config_path() -> PathBuf {
    std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir)
        .join("DBTBCompanion").join("preferences.ini")
}

/// Human-readable name for a declared premade role value.
fn premade_role_label(role: u8) -> &'static str {
    match role {
        ROLE_RAIDER => "Raider",
        ROLE_SURVIVOR => "Survivor",
        ROLE_GAME_DEFAULT => "Game default",
        _ => "unknown",
    }
}
fn load_prefs() -> Preferences {
    let mut p = Preferences::default();
    if let Ok(txt) = fs::read_to_string(config_path()) { for line in txt.lines() { if let Some((k, v)) = line.split_once('=') {
        match k { "game_exe" => p.game_exe = v.to_string(), "region" => p.region = v.parse::<usize>().unwrap_or(1).min(3), "custom_ip" => p.custom_ip = v.to_string(),
            "auto_attach" => p.auto_attach = v == "1",
            "overlay_auto" => p.overlay_auto = v == "1", "overlay_vk" => p.overlay_vk = v.parse().unwrap_or(0x78),
            "overlay_ctrl" => p.overlay_ctrl = v == "1", "overlay_shift" => p.overlay_shift = v == "1",
            "overlay_alt" => p.overlay_alt = v == "1", "overlay_corner" => p.overlay_corner = v.parse::<usize>().unwrap_or(0).min(3),
            "quick_region" => p.quick_region = v == "1", "quick_raider" => p.quick_raider = v == "1",
            "quick_fps" => p.quick_fps = v == "1", "quick_fps_counter" => p.quick_fps_counter = v == "1",
            "premade_role" => p.premade_role = v.parse::<u8>().ok()
                .filter(|r| matches!(*r, ROLE_SURVIVOR | ROLE_RAIDER | ROLE_GAME_DEFAULT))
                .unwrap_or(ROLE_RAIDER),
            "check_updates" => p.check_updates = v == "1",
            "desktop_shortcut" => p.desktop_shortcut = v == "1",
            "start_with_windows" => p.start_with_windows = v == "1",
            "ui_zoom" => p.ui_zoom = v.parse::<f32>().map(|z| z.clamp(1.0, 2.0)).unwrap_or(1.0),
            _ => {} }
    } } }
    p
}
fn save_prefs(p: &Preferences) {
    let path = config_path();
    if let Some(parent) = path.parent() { let _ = fs::create_dir_all(parent); }
    let text = format!("game_exe={}\nregion={}\ncustom_ip={}\nauto_attach={}\noverlay_auto={}\noverlay_vk={}\noverlay_ctrl={}\noverlay_shift={}\noverlay_alt={}\noverlay_corner={}\nquick_region={}\nquick_raider={}\nquick_fps={}\nquick_fps_counter={}\npremade_role={}\ncheck_updates={}\ndesktop_shortcut={}\nstart_with_windows={}\nui_zoom={}\n",
        p.game_exe, p.region, p.custom_ip, p.auto_attach as u8, p.overlay_auto as u8, p.overlay_vk,
        p.overlay_ctrl as u8, p.overlay_shift as u8, p.overlay_alt as u8, p.overlay_corner,
        p.quick_region as u8, p.quick_raider as u8, p.quick_fps as u8, p.quick_fps_counter as u8,
        p.premade_role, p.check_updates as u8, p.desktop_shortcut as u8, p.start_with_windows as u8,
        p.ui_zoom);
    let _ = fs::write(path, text);
}

/// Auto-scale state: remembers the OS DPI baseline (captured on the first
/// frame) so the scale math never drifts from the user's display setting.
struct UiFit {
    base_ppp: Option<f32>,
}

/// Scales the whole UI with the window: every element (text, buttons,
/// spacing) renders at `OS DPI scale × window factor × user zoom` relative
/// to a 96-DPI pixel. The window factor grows from 1.0 to 1.35 as the
/// window grows past ~1300×860 physical pixels, so a maximized window shows
/// larger text and controls instead of small ones floating in empty space;
/// the user zoom (100–200%, status bar) sits on top for accessibility.
///
/// The layout itself runs in egui points and is unaffected by the factor —
/// each point just covers more physical pixels — so `update` reflows the
/// groups into columns based on the window size and nothing else.
fn apply_ui_scale(ctx: &egui::Context, fit: &mut UiFit, zoom: f32) {
    let p = ctx.pixels_per_point();
    let base = *fit.base_ppp.get_or_insert(p);
    // Physical pixels of the content area — independent of the scale
    // factor, so this computation cannot feed back into itself.
    let px = ctx.screen_rect().size() * p;
    let factor = (px.x / 1300.0).min(px.y / 860.0).clamp(1.0, 1.35);
    let target = base * factor * zoom.clamp(1.0, 2.0);
    // Apply only real changes; setting pixels_per_point every frame would
    // churn the whole layout for no visible difference.
    if (target - p).abs() / p > 0.005 {
        ctx.set_pixels_per_point(target);
        ctx.request_repaint();
    }
}

fn main() -> eframe::Result<()> {
    // One instance at a time: the overlay state section is named shared memory,
    // and a second instance writing it is what makes the overlay flicker.
    if overlay_inject::ensure_single_instance().is_err() {
        // The warning dialog was already shown by the guard.
        return Ok(());
    }
    // Roomy starting guess; the UI scales with the window (apply_ui_scale)
    // and the user can resize or maximize freely.
    let (screen_w, screen_h) = screen_size();
    let width = (screen_w as f32 * 0.34).clamp(520.0, 900.0);
    let height = (screen_h as f32 * 0.62).clamp(560.0, 940.0);
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([width, height])
            .with_min_inner_size([420.0, 360.0])
            // Freely resizable and maximizable: the groups reflow into
            // columns and the UI scale follows the window size.
            .with_resizable(true),
        ..Default::default()
    };
    eframe::run_native(&format!("DBTB Companion {APP_VERSION}"), options, Box::new(|_| Ok(Box::new(Companion::new()))))
}
