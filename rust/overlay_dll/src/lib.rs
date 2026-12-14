//! `dbtb_overlay.dll` — the DBTB Companion in-game overlay, coded from scratch
//! on hudhook 0.9 (Dear ImGui + its bundled MinHook, **DX11 backend**).
//!
//! Why DX11: DRAGON BALL: THE BREAKERS presents through a D3D11 device's
//! `IDXGISwapChain::Present`. The proven dbtb-improvements overlay (analyzed
//! from its shipped `dbtb_overlay.dll`: 1480 DX11 symbols, zero DX12) hooks
//! exactly that with hudhook's dx11 backend, which pulls the real device from
//! the game's swap chain on the first frame. A DX12 hook set never draws here:
//! `GetDevice::<ID3D12Device>()` fails on the game's swap chain every frame,
//! so the render loop never starts.
//!
//! Behavior (mirrors the companion's Overlay group):
//!
//! - **The mouse is freed only while the full panel is open** — the
//!   companion's Enable-overlay tick keeps the DLL injected, but it no longer
//!   holds the mouse by itself. Two MinHook detours on user32 `SetCursorPos`
//!   and `ClipCursor` swallow the game's pointer re-centering and turn its
//!   clip calls into unclips *while the panel is open* (not just unclipped
//!   for one frame — the game yanks the cursor back to the screen middle
//!   every frame). The moment the panel closes, the detours pass every call
//!   through unchanged: the game regains its original cursor control without
//!   any unhooking, and the custom arrow stops drawing. While the panel is
//!   open, mouse and raw-input messages are kept from the game (the
//!   keyboard too, so the custom IPv4 field can be typed) and the drawn
//!   arrow is the visible cursor (the game's `ShowCursor` counts are
//!   per-thread).
//! - **Eject** — the injection is undone when it is no longer wanted: the
//!   enable flag dropping back to 0 (tick unticked), the companion process
//!   going away (heartbeat stale — it beats from a background thread, so
//!   blocked dialogs do not count), or both trigger a clean self-unload.
//!   The cursor hooks are disabled first (the game regains its original
//!   cursor control byte-for-byte), then hudhook's `eject()` unhooks Present
//!   and calls `FreeLibraryAndExitThread` from its ejection thread.
//! - **Hold the hotkey 1 s** → the full panel slides out of the chosen screen
//!   corner, frees the mouse and draws its own software cursor at the
//!   pointer position. Tap the hotkey again → the panel slides back and the
//!   mouse goes to the game. Holding the hotkey again closes it too. The
//!   panel's X button does the same.
//! - **Tap the hotkey (< 1 s)** → a small quick status slides in, holds 5 s
//!   and slides out. The app chooses which lines it shows (live region,
//!   premade role, FPS unlock setting, FPS counter) through the
//!   `quick_mask` bits of the shared block.
//! - The full panel mirrors the app's premade role toggle (declare Raider /
//!   back to Survivor) and the on-disk checks: compatibility files and Raider
//!   patch installed state, plus the FPS counter. It shows the region the
//!   game is actually on right now ("Unchanged Region" while your own IP is
//!   in use) next to the selected one, and an Apply lock button for the FPS
//!   patch: the mode buttons pick 120/240 (published to the companion right
//!   away) and Apply queues `CMD_APPLY_FPS`, which enables the patch with
//!   that mode or re-patches with a new mode while it is already enabled.
//! - The FPS counter counts **rendered frames**, not present calls: the game
//!   presents twice per rendered frame through the hooked Present function,
//!   so presents closer together than `FRAME_MERGE_SECONDS` are merged (the
//!   old counter reported exactly double what Steam shows).
//! - The panel buttons queue commands (region prev/next, custom IP, Apply/
//!   Undo IP, premade role Raider/Survivor, ultrawide, FPS, 120/240, Apply
//!   lock) into the shared block; the companion executes them with its attached engine. The
//!   DLL itself never patches the game — all game patches stay in `dbtb_core`.
//! - Heartbeats: the DLL ejects when the companion's heartbeat is stale for
//!   3 s; the companion marks the DLL dead after 2 s of silence.

use hudhook::hooks::dx11::ImguiDx11Hooks;
use hudhook::imgui::{Condition, Context, ImColor32, Io, StyleVar, Ui, WindowFlags};
use hudhook::{ImguiRenderLoop, MessageFilter, RenderContext};

mod ffi;
#[path = "../../src/overlay_shared.rs"]
mod overlay_shared;

use overlay_shared::{
    CmdEntry, OverlayBlock, CMD_APPLY_FPS, CMD_APPLY_IP, CMD_QUEUE_LEN, CMD_RAIDER_APPLY,
    CMD_RAIDER_RESTORE, CMD_REGION_NEXT, CMD_REGION_PREV, CMD_SET_CUSTOM_IP, CMD_SET_FPS_MODE,
    CMD_TOGGLE_FPS, CMD_TOGGLE_ULTRAWIDE, CMD_UNDO_IP, CORNER_BOTTOM_LEFT, CORNER_BOTTOM_RIGHT,
    CORNER_TOP_LEFT, CORNER_TOP_RIGHT, MOD_ALT, MOD_CTRL, MOD_SHIFT, QUICK_ALL,
    QUICK_FPS_COUNTER, QUICK_FPS_MODE, QUICK_LIVE_REGION, QUICK_RAIDER,
};

const DLL_VERSION: &str = "2.7.0";
/// Seconds the hotkey must be held before the full panel opens.
const HOLD_SECONDS: f32 = 1.0;
/// Presents closer together than this belong to the same rendered frame: the
/// game presents twice per rendered frame through the hooked Present function
/// (Steam's counter agrees with the rendered-frame rate; the old per-present
/// count reported exactly double), so the FPS counter merges them. True
/// 240 Hz frames are 4.16 ms apart and stay above the threshold.
const FRAME_MERGE_SECONDS: f32 = 0.0025;
/// Seconds the quick status stays fully visible.
const QUICK_HOLD_SECONDS: f32 = 5.0;
/// Slide-in / slide-out duration for both panels.
const SLIDE_SECONDS: f32 = 0.35;
/// Distance between the resting position and fully off-screen, in pixels.
const SLIDE_TRAVEL: f32 = 420.0;
/// Margin between the panel and its corner.
const MARGIN: f32 = 16.0;
/// Companion heartbeat considered lost after this many seconds.
const APP_STALE_SECONDS: f32 = 3.0;

const FULL_WINDOW_TITLE: &str = "DBTB Companion";
const QUICK_WINDOW_TITLE: &str = "DBTB quick status";

/// Panel visibility phase with its animation clock.
#[derive(Clone, Copy, PartialEq)]
enum Phase {
    /// Nothing on screen.
    Idle,
    /// Quick status sliding in (`t` in seconds since start).
    QuickIn { t: f32 },
    /// Quick status fully visible (`t` counts the remaining seconds).
    QuickHold { t: f32 },
    /// Quick status sliding out.
    QuickOut { t: f32 },
    /// Full panel (sliding in until `t` reaches `SLIDE_SECONDS`).
    Full { t: f32 },
}

/// Snapshot of the app-published state, refreshed every frame.
struct Mirror {
    region_text: String,
    live_text: String,
    custom_ip: String,
    region_index: u32,
    corner: u32,
    hotkey_vk: i32,
    hotkey_mods: u32,
    attached: bool,
    lock_enabled: bool,
    /// The role this member declares in premade queues: the app publishes the
    /// OR of its disk patch and live-session patch flags, so `true` is Raider
    /// by either path — the same truth the app's own indicator shows.
    raider_role: bool,
    ultrawide_enabled: bool,
    fps_enabled: bool,
    fps_mode: u32,
    quick_mask: u32,
    compat_installed: bool,
}

impl Mirror {
    fn read(block: &OverlayBlock) -> Self {
        Self {
            region_text: OverlayBlock::read_fixed(&block.region_text),
            live_text: OverlayBlock::read_fixed(&block.live_text),
            custom_ip: OverlayBlock::read_fixed(&block.custom_ip),
            region_index: block.region_index,
            corner: block.corner,
            hotkey_vk: block.hotkey_vk,
            hotkey_mods: block.hotkey_mods,
            attached: block.attached != 0,
            lock_enabled: block.lock_enabled != 0,
            raider_role: block.raider_applied != 0,
            ultrawide_enabled: block.ultrawide_enabled != 0,
            fps_enabled: block.fps_enabled != 0,
            fps_mode: block.fps_mode,
            quick_mask: block.quick_mask,
            compat_installed: block.compat_installed != 0,
        }
    }
}

/// One action generated by the panel this frame, queued afterwards.
enum Action {
    RegionPrev,
    RegionNext,
    SetCustomIp(String),
    ApplyIp,
    UndoIp,
    RaiderApply,
    RaiderRestore,
    ToggleUltrawide,
    ToggleFps,
    SetFpsMode(u32),
    /// Apply the FPS lock with the panel's selected mode.
    ApplyFps(u32),
}

pub struct OverlayLoop {
    /// Mapped shared block; null until the section opens.
    view: *mut OverlayBlock,
    /// Last DLL-side error, published for the companion's status line.
    dll_error: Option<String>,
    /// Sticky hook-install failure, published until the eject.
    hook_error: Option<String>,
    mirror: Mirror,
    app_heartbeat_seen: u64,
    app_stale_secs: f32,
    app_announced_stale: bool,
    phase: Phase,
    hk_was_down: bool,
    hk_down_secs: f32,
    hk_hold_consumed: bool,
    /// Last frame's enable flag (edge detection for the eject).
    enabled: bool,
    /// Set once the enable flag was seen at 1; when it later reads 0 the DLL
    /// ejects instead of idling.
    enabled_seen: bool,
    /// Set by the one-way eject path; render does nothing after it.
    ejecting: bool,
    fps_frames: u32,
    fps_wall_secs: f32,
    fps: u32,
    custom_ip_buf: String,
    /// FPS mode picked in the panel (the `*` marker and Apply lock use it);
    /// synced from the app's published mode when the panel opens.
    fps_sel: u32,
}

// The loop object is owned by hudhook's pipeline on the game's render thread;
// the raw pointer targets process-shared memory with a single-writer-per-field
// discipline (see overlay_shared.rs), so moving/using it across those threads
// is sound.
unsafe impl Send for OverlayLoop {}
unsafe impl Sync for OverlayLoop {}

impl OverlayLoop {
    pub fn new() -> Self {
        Self {
            view: std::ptr::null_mut(),
            dll_error: None,
            hook_error: None,
            mirror: Mirror {
                region_text: String::new(),
                live_text: String::new(),
                custom_ip: String::new(),
                region_index: 1,
                corner: CORNER_TOP_LEFT,
                hotkey_vk: 0x78,
                hotkey_mods: MOD_CTRL | MOD_SHIFT,
                attached: false,
                lock_enabled: false,
                raider_role: false,
                ultrawide_enabled: false,
                fps_enabled: false,
                fps_mode: 120,
                quick_mask: QUICK_ALL,
                compat_installed: false,
            },
            app_heartbeat_seen: 0,
            app_stale_secs: 0.0,
            app_announced_stale: false,
            phase: Phase::Idle,
            hk_was_down: false,
            hk_down_secs: 0.0,
            hk_hold_consumed: false,
            enabled: false,
            enabled_seen: false,
            ejecting: false,
            fps_frames: 0,
            fps_wall_secs: 0.0,
            fps: 0,
            custom_ip_buf: String::new(),
            fps_sel: 120,
        }
    }

    fn phase_full_open(&self) -> bool {
        matches!(self.phase, Phase::Full { .. })
    }

    /// Opens the shared section (retry every frame until the companion has
    /// created it).
    fn ensure_block(&mut self) {
        if !self.view.is_null() {
            return;
        }
        match ffi::open_block() {
            Ok(view) => {
                self.view = view;
                self.dll_error = None;
            }
            Err(e) => self.dll_error = Some(e),
        }
    }

    fn send_cmd(&mut self, cmd: u32, arg_u32: u32, arg_ip: &str) {
        if self.view.is_null() {
            return;
        }
        unsafe {
            let block = &mut *self.view;
            let head = block.cmd_head;
            if head.wrapping_sub(block.cmd_tail) >= CMD_QUEUE_LEN as u32 {
                self.dll_error =
                    Some("Command queue full; the companion is not draining commands".into());
                return;
            }
            let slot: &mut CmdEntry = &mut block.cmds[(head as usize) % CMD_QUEUE_LEN];
            slot.cmd = cmd;
            slot.arg_u32 = arg_u32;
            OverlayBlock::write_fixed(&mut slot.arg_ip, arg_ip);
            block.cmd_head = head.wrapping_add(1);
        }
    }

    /// Hotkey state machine: press-and-hold >= 1 s opens the full panel
    /// (consuming the hold so the release does nothing), and closes it when
    /// it is already open; a release before 1 s closes the full panel if it
    /// is open, otherwise starts the quick status.
    fn poll_hotkey(&mut self, dt: f32) {
        let vk = self.mirror.hotkey_vk;
        let mods = self.mirror.hotkey_mods;
        let down = ffi::key_down(vk, mods);
        if down && !self.hk_was_down {
            self.hk_down_secs = 0.0;
            self.hk_hold_consumed = false;
        }
        if down {
            self.hk_down_secs += dt;
            if !self.hk_hold_consumed && self.hk_down_secs >= HOLD_SECONDS {
                self.hk_hold_consumed = true;
                if self.phase_full_open() {
                    self.close_full();
                } else {
                    self.open_full();
                }
            }
        } else if self.hk_was_down && !self.hk_hold_consumed {
            if self.phase_full_open() {
                self.close_full();
            } else {
                self.start_quick();
            }
        }
        self.hk_was_down = down;
    }

    fn start_quick(&mut self) {
        self.phase = Phase::QuickIn { t: 0.0 };
    }

    fn open_full(&mut self) {
        self.phase = Phase::Full { t: 0.0 };
        self.custom_ip_buf = self.mirror.custom_ip.clone();
        self.fps_sel = self.mirror.fps_mode;
        // The mouse is now ours: clear any clip the game took before the
        // panel opened (the clip detour only neutralizes the game's *new*
        // clip calls).
        ffi::unlock_mouse();
    }

    fn close_full(&mut self) {
        self.phase = Phase::Idle;
    }

    /// Advances the animation clock of the current phase.
    fn advance_phase(&mut self, dt: f32) {
        self.phase = match self.phase {
            Phase::Idle => Phase::Idle,
            Phase::QuickIn { t } => {
                if t + dt >= SLIDE_SECONDS {
                    Phase::QuickHold { t: QUICK_HOLD_SECONDS }
                } else {
                    Phase::QuickIn { t: t + dt }
                }
            }
            Phase::QuickHold { t } => {
                if t - dt <= 0.0 {
                    Phase::QuickOut { t: 0.0 }
                } else {
                    Phase::QuickHold { t: t - dt }
                }
            }
            Phase::QuickOut { t } => {
                if t + dt >= SLIDE_SECONDS {
                    Phase::Idle
                } else {
                    Phase::QuickOut { t: t + dt }
                }
            }
            Phase::Full { t } => Phase::Full { t: (t + dt).min(SLIDE_SECONDS) },
        };
    }

    /// 0..=1 slide progress with an ease-out curve (eased, not linear).
    fn slide_progress(phase: Phase) -> f32 {
        let t = match phase {
            Phase::QuickIn { t } | Phase::QuickOut { t } | Phase::Full { t } => {
                (t / SLIDE_SECONDS).clamp(0.0, 1.0)
            }
            Phase::QuickHold { .. } => 1.0,
            Phase::Idle => 0.0,
        };
        let eased = 1.0 - (1.0 - t).powi(3);
        if matches!(phase, Phase::QuickOut { .. }) {
            1.0 - eased // sliding out: 1 → 0
        } else {
            eased
        }
    }

    /// Resting position and pivot of a panel anchored at the chosen corner.
    /// Top corners slide down from above the screen; bottom corners slide up
    /// from below it.
    fn corner_layout(corner: u32, width: f32, height: f32) -> ([f32; 2], [f32; 2], [f32; 2]) {
        let (pivot, rest, outward): ([f32; 2], [f32; 2], [f32; 2]) = match corner {
            CORNER_TOP_LEFT => ([0.0, 0.0], [MARGIN, MARGIN], [0.0, -1.0]),
            CORNER_TOP_RIGHT => ([1.0, 0.0], [width - MARGIN, MARGIN], [0.0, -1.0]),
            CORNER_BOTTOM_LEFT => ([0.0, 1.0], [MARGIN, height - MARGIN], [0.0, 1.0]),
            CORNER_BOTTOM_RIGHT => ([1.0, 1.0], [width - MARGIN, height - MARGIN], [0.0, 1.0]),
            // Unknown value: fall back to the top-left corner.
            _ => ([0.0, 0.0], [MARGIN, MARGIN], [0.0, -1.0]),
        };
        (pivot, rest, outward)
    }

    fn position_for(&self, phase: Phase, width: f32, height: f32) -> ([f32; 2], [f32; 2]) {
        let progress = Self::slide_progress(phase);
        let (pivot, rest, outward) = Self::corner_layout(self.mirror.corner, width, height);
        let remaining = 1.0 - progress;
        let pos = [
            rest[0] + outward[0] * SLIDE_TRAVEL * remaining,
            rest[1] + outward[1] * SLIDE_TRAVEL * remaining,
        ];
        (pivot, pos)
    }

    /// Frame bookkeeping: FPS counter, DLL-owned block fields, heartbeat.
    ///
    /// The counter accumulates wall time across ALL presents but only counts
    /// a frame when the present gap exceeds `FRAME_MERGE_SECONDS`, so the
    /// game's same-frame double presents do not double the reported rate.
    fn update_block(&mut self, dt: f32) {
        self.fps_wall_secs += dt;
        if dt >= FRAME_MERGE_SECONDS {
            self.fps_frames += 1;
        }
        if self.fps_wall_secs >= 0.5 {
            self.fps = (self.fps_frames as f32 / self.fps_wall_secs) as u32;
            self.fps_frames = 0;
            self.fps_wall_secs = 0.0;
        }
        if self.view.is_null() {
            return;
        }
        unsafe {
            let block = &mut *self.view;
            block.dll_heartbeat = block.dll_heartbeat.wrapping_add(1);
            block.dll_fps = self.fps;
            block.full_open = self.phase_full_open() as u32;
            // The mouse is captured exactly while the panel is open.
            block.mouse_unlocked = self.phase_full_open() as u32;
            OverlayBlock::write_fixed(&mut block.dll_version, DLL_VERSION);
            let error = self.hook_error.clone().or(self.dll_error.clone()).unwrap_or_default();
            OverlayBlock::write_fixed(&mut block.dll_error, &error);
        }
    }

    /// Reads the app-published state and tracks the app heartbeat.
    fn refresh_app_state(&mut self, dt: f32) -> bool {
        if self.view.is_null() {
            return false;
        }
        let (mirror, heartbeat) = unsafe {
            let block = &mut *self.view;
            (Mirror::read(block), block.app_heartbeat)
        };
        self.mirror = mirror;
        if heartbeat != self.app_heartbeat_seen {
            self.app_heartbeat_seen = heartbeat;
            self.app_stale_secs = 0.0;
            if heartbeat != 0 {
                self.app_announced_stale = false;
            }
        } else {
            self.app_stale_secs += dt;
        }
        self.app_stale_secs < APP_STALE_SECONDS
    }

    /// Draws the quick status banner. The app selects the lines through the
    /// `quick_mask` bits (live region, premade role, FPS unlock setting, FPS
    /// counter); with no bits set nothing is drawn.
    fn draw_quick(&mut self, ui: &Ui, width: f32, height: f32) {
        let mask = self.mirror.quick_mask;
        let mut lines: Vec<String> = Vec::new();
        if mask & QUICK_LIVE_REGION != 0 {
            lines.push(format!("Region: {}", self.mirror.live_text));
        }
        if mask & QUICK_RAIDER != 0 {
            lines.push(format!(
                "Premade role: {}",
                if self.mirror.raider_role { "Raider" } else { "Survivor" }
            ));
        }
        if mask & QUICK_FPS_MODE != 0 {
            lines.push(format!(
                "FPS unlock: {}",
                if self.mirror.fps_enabled {
                    self.mirror.fps_mode.to_string()
                } else {
                    "off".to_string()
                }
            ));
        }
        if mask & QUICK_FPS_COUNTER != 0 {
            lines.push(format!("FPS: {}", self.fps));
        }
        if lines.is_empty() {
            return;
        }
        let progress = Self::slide_progress(self.phase);
        let (pivot, pos) = self.position_for(self.phase, width, height);
        let alpha = progress.clamp(0.05, 1.0);
        let _guard = ui.push_style_var(StyleVar::Alpha(alpha));
        ui.window(QUICK_WINDOW_TITLE)
            .flags(
                WindowFlags::NO_TITLE_BAR
                    | WindowFlags::NO_COLLAPSE
                    | WindowFlags::NO_MOVE
                    | WindowFlags::ALWAYS_AUTO_RESIZE
                    | WindowFlags::NO_SAVED_SETTINGS
                    | WindowFlags::NO_BRING_TO_FRONT_ON_FOCUS,
            )
            .position(pos, Condition::Always)
            .position_pivot(pivot)
            .build(|| {
                for line in &lines {
                    ui.text(line);
                }
            });
    }

    /// Draws the full panel and turns its widgets into queued actions.
    fn draw_full(&mut self, ui: &Ui, width: f32, height: f32) {
        let (pivot, pos) = self.position_for(self.phase, width, height);
        let alpha = Self::slide_progress(self.phase).clamp(0.05, 1.0);
        let _guard = ui.push_style_var(StyleVar::Alpha(alpha));
        let region_text = self.mirror.region_text.clone();
        let region_index = self.mirror.region_index;
        let live_text = self.mirror.live_text.clone();
        let attached = self.mirror.attached;
        let lock = self.mirror.lock_enabled;
        let raider_role = self.mirror.raider_role;
        let compat_installed = self.mirror.compat_installed;
        let ultrawide = self.mirror.ultrawide_enabled;
        let fps = self.mirror.fps_enabled;
        let mut fps_sel = self.fps_sel;
        let measured_fps = self.fps;
        let hotkey = hotkey_label(self.mirror.hotkey_vk, self.mirror.hotkey_mods);
        let mut open = true;
        let mut ip_buf = self.custom_ip_buf.clone();
        let mut actions: Vec<Action> = Vec::new();
        ui.window(FULL_WINDOW_TITLE)
            .flags(
                WindowFlags::NO_COLLAPSE
                    | WindowFlags::NO_MOVE
                    | WindowFlags::ALWAYS_AUTO_RESIZE
                    | WindowFlags::NO_SAVED_SETTINGS
                    | WindowFlags::NO_BRING_TO_FRONT_ON_FOCUS,
            )
            .position(pos, Condition::Always)
            .position_pivot(pivot)
            .opened(&mut open)
            .build(|| {
                ui.text(format!("Region (selected): {region_text}"));
                // The region the game is actually on: the companion publishes
                // it as "Unchanged Region" while the player's own IP is in
                // use, so the unchanged case reads as itself.
                ui.text(if attached {
                    format!("Current region: {live_text}")
                } else {
                    "Current region: unknown — companion not attached".to_string()
                });
                if region_index == 3 {
                    let ip_changed = ui.input_text("Custom IPv4", &mut ip_buf).build();
                    if ip_changed {
                        actions.push(Action::SetCustomIp(ip_buf.clone()));
                    }
                }
                if ui.button("< Prev") {
                    actions.push(Action::RegionPrev);
                }
                ui.same_line();
                if ui.button("Next >") {
                    actions.push(Action::RegionNext);
                }
                ui.same_line();
                if ui.button(if lock { "Undo region" } else { "Apply IP" }) {
                    actions.push(if lock { Action::UndoIp } else { Action::ApplyIp });
                }
                ui.separator();
                let mut wide = ultrawide;
                if ui.checkbox("Ultrawide 21:9", &mut wide) && wide != ultrawide {
                    actions.push(Action::ToggleUltrawide);
                }
                let mut fps_on = fps;
                if ui.checkbox("FPS patch", &mut fps_on) && fps_on != fps {
                    actions.push(Action::ToggleFps);
                }
                ui.text("Mode:");
                ui.same_line();
                if ui.button(if fps_sel == 120 { "120 *" } else { "120" }) {
                    if fps_sel != 120 {
                        fps_sel = 120;
                        actions.push(Action::SetFpsMode(120));
                    }
                }
                ui.same_line();
                if ui.button(if fps_sel == 240 { "240 *" } else { "240" }) {
                    if fps_sel != 240 {
                        fps_sel = 240;
                        actions.push(Action::SetFpsMode(240));
                    }
                }
                ui.same_line();
                // The explicit application step: enables the patch with the
                // selected mode (or re-patches with a new mode while it is
                // already enabled).
                if ui.button(if fps { "Reapply lock" } else { "Apply lock" }) {
                    actions.push(Action::ApplyFps(fps_sel));
                }
                ui.separator();
                // Premade role: the same toggle as the app's Premade role
                // patch group. One click declares Raider; one click goes back
                // to the unpatched Survivor default.
                ui.text(format!("Premade role: {}", if raider_role { "Raider" } else { "Survivor" }));
                if ui.button(if raider_role { "Restore Survivor" } else { "Declare Raider" }) {
                    actions.push(if raider_role { Action::RaiderRestore } else { Action::RaiderApply });
                }
                ui.separator();
                ui.text(if lock { "IP lock: ON" } else { "IP lock: OFF" });
                ui.text(format!(
                    "Compat files: {}",
                    if compat_installed { "installed" } else { "not installed" }
                ));
                ui.text(format!("FPS: {measured_fps}"));
                if !attached {
                    ui.text("The companion is not attached; Apply/Undo and patch changes will do nothing.");
                }
                ui.text(format!("Hotkey {hotkey}: tap or hold it again to close the panel"));
            });
        self.custom_ip_buf = ip_buf;
        self.fps_sel = fps_sel;
        if !open {
            // The X button was clicked: close like the hotkey tap would.
            self.close_full();
            return;
        }
        for action in actions {
            match action {
                Action::RegionPrev => self.send_cmd(CMD_REGION_PREV, 0, ""),
                Action::RegionNext => self.send_cmd(CMD_REGION_NEXT, 0, ""),
                Action::SetCustomIp(ip) => self.send_cmd(CMD_SET_CUSTOM_IP, 0, &ip),
                Action::ApplyIp => self.send_cmd(CMD_APPLY_IP, 0, ""),
                Action::UndoIp => self.send_cmd(CMD_UNDO_IP, 0, ""),
                Action::RaiderApply => self.send_cmd(CMD_RAIDER_APPLY, 0, ""),
                Action::RaiderRestore => self.send_cmd(CMD_RAIDER_RESTORE, 0, ""),
                Action::ToggleUltrawide => self.send_cmd(CMD_TOGGLE_ULTRAWIDE, 0, ""),
                Action::ToggleFps => self.send_cmd(CMD_TOGGLE_FPS, 0, ""),
                Action::SetFpsMode(mode) => self.send_cmd(CMD_SET_FPS_MODE, mode, ""),
                Action::ApplyFps(mode) => self.send_cmd(CMD_APPLY_FPS, mode, ""),
            }
        }
    }
    /// Draws the panel's software cursor at the pointer position. The game
    /// hides the real cursor and `ShowCursor` counters are per-thread, so the
    /// arrow is painted into the overlay's foreground draw list (on top of
    /// every window) — it renders whenever the panel does. imgui reports no
    /// mouse position as `[f32::MAX; 2]`.
    fn draw_cursor(&mut self, ui: &Ui) {
        let pos = ui.io().mouse_pos;
        if pos[0] >= f32::MAX || pos[1] >= f32::MAX {
            return;
        }
        let [x, y] = pos;
        let tip = [x, y];
        let down = [x, y + 18.0];
        let right = [x + 13.0, y + 13.5];
        let dl = ui.get_foreground_draw_list();
        // Black rim first (a closed stroke through the tip again), then the
        // white fill on top leaves a ~1.5 px outline visible on any backdrop.
        dl.add_polyline(vec![tip, down, right, tip], ImColor32::from_rgb(0, 0, 0))
            .thickness(3.0)
            .build();
        dl.add_polyline(vec![tip, down, right], ImColor32::from_rgb(255, 255, 255))
            .filled(true)
            .build();
    }
}

impl ImguiRenderLoop for OverlayLoop {
    fn initialize(&mut self, ctx: &mut Context, _render_context: &mut dyn RenderContext) {
        // Integer scaling of imgui's bitmap font keeps it crisp on
        // high-resolution screens; 1.0 is right for 1080p/1440p.
        let height = ctx.io().display_size[1];
        ctx.io_mut().font_global_scale = if height >= 1800.0 { 2.0 } else { 1.0 };
        // Cursor-control hooks first: they are what makes the panel's freed
        // mouse real (the game's SetCursorPos re-centering and its ClipCursor
        // confinement are neutralized while the panel is open and pass
        // through unchanged otherwise). Failure is non-fatal — the app's
        // status line shows the error and the panel still works, only the
        // cursor may fight the game.
        if let Err(e) = ffi::install_mouse_hooks() {
            self.hook_error = Some(format!("Mouse hooks: {e}"));
        }
    }

    fn render(&mut self, ui: &mut Ui) {
        let dt = ui.io().delta_time;
        let [width, height] = ui.io().display_size;
        if width <= 0.0 || height <= 0.0 {
            return;
        }
        self.ensure_block();
        self.update_block(dt);
        let app_alive = self.refresh_app_state(dt);
        // Enable flag + eject edges: the tick unticking (1 → 0) or the
        // companion process going away both unload the DLL. Note the mouse
        // is NOT captured by the tick itself any more — only the panel holds
        // it — so enabling just means "injected and idle".
        let enabled = !self.view.is_null() && unsafe { (*self.view).overlay_enabled != 0 };
        if enabled {
            self.enabled_seen = true;
        } else if self.enabled_seen {
            self.request_eject("Overlay disabled — ejected; the game has its mouse back.");
            return;
        }
        self.enabled = enabled;
        if !app_alive {
            if self.view.is_null() {
                // The section never opened (the companion never ran): idle
                // out and wait as before.
                self.phase = Phase::Idle;
                if !self.app_announced_stale {
                    self.app_announced_stale = true;
                    self.dll_error =
                        Some("Companion heartbeat lost; overlay idle until the app returns".into());
                }
                return;
            }
            // The companion process is gone (or hung past the stale window —
            // its heartbeat beats from a background thread): undo the
            // injection entirely.
            self.request_eject("Companion closed — ejected; the game has its mouse back.");
            return;
        }
        self.dll_error = None;
        self.poll_hotkey(dt);
        self.advance_phase(dt);
        // The mouse belongs to the user exactly while the full panel is
        // open: the detours swallow the game's re-centering/clipping, the
        // message filter keeps input from the game and the arrow draws.
        // Closing the panel (hotkey tap/hold, X button) flips this off in
        // the same frame and the game's calls pass through again.
        let captured = self.phase_full_open();
        ffi::set_mouse_captured(captured);
        match self.phase {
            Phase::Idle => {}
            Phase::QuickIn { .. } | Phase::QuickHold { .. } | Phase::QuickOut { .. } => {
                self.draw_quick(ui, width, height);
            }
            Phase::Full { .. } => self.draw_full(ui, width, height),
        }
        // While the panel is open the arrow is the visible cursor (the game
        // hides the real pointer); it draws whenever the mouse is captured.
        if captured {
            self.draw_cursor(ui);
        }
    }

    fn message_filter(&self, _io: &Io) -> MessageFilter {
        // While the full panel is open the mouse belongs to the user, not
        // the game: mouse and raw-input messages are kept from the game so
        // clicks only affect the panel or the desktop, and the keyboard is
        // filtered too so the custom IPv4 field can be typed. With the
        // panel closed nothing is filtered and the game has all input back.
        // hudhook still feeds every message into imgui before the filter,
        // so the panel itself keeps working.
        if self.phase_full_open() {
            MessageFilter::InputAll
        } else {
            MessageFilter::empty()
        }
    }
}

impl OverlayLoop {
    /// One-way eject: disable the cursor hooks (the game regains its original
    /// cursor control), publish the reason, and ask hudhook to unhook Present
    /// and unload this DLL (`FreeLibraryAndExitThread`). Runs on the game's
    /// render thread inside the Present hook; hudhook performs the actual
    /// ejection after the in-flight present returns, so simply returning is
    /// safe.
    fn request_eject(&mut self, reason: &str) {
        if self.ejecting {
            return;
        }
        self.ejecting = true;
        self.phase = Phase::Idle;
        ffi::disable_mouse_hooks();
        if !self.view.is_null() {
            unsafe { OverlayBlock::write_fixed(&mut (*self.view).dll_error, reason) };
        }
        self.dll_error = Some(reason.to_string());
        hudhook::eject();
    }
}

/// Hotkey label like "Ctrl+Shift+F9" — the same table the app uses.
fn hotkey_label(vk: i32, mods: u32) -> String {
    const KEYS: [(i32, &str); 48] = [
        (0x70, "F1"), (0x71, "F2"), (0x72, "F3"), (0x73, "F4"), (0x74, "F5"), (0x75, "F6"),
        (0x76, "F7"), (0x77, "F8"), (0x78, "F9"), (0x79, "F10"), (0x7A, "F11"), (0x7B, "F12"),
        (0x41, "A"), (0x42, "B"), (0x43, "C"), (0x44, "D"), (0x45, "E"), (0x46, "F"),
        (0x47, "G"), (0x48, "H"), (0x49, "I"), (0x4A, "J"), (0x4B, "K"), (0x4C, "L"),
        (0x4D, "M"), (0x4E, "N"), (0x4F, "O"), (0x50, "P"), (0x51, "Q"), (0x52, "R"),
        (0x53, "S"), (0x54, "T"), (0x55, "U"), (0x56, "V"), (0x57, "W"), (0x58, "X"),
        (0x59, "Y"), (0x5A, "Z"),
        (0x30, "0"), (0x31, "1"), (0x32, "2"), (0x33, "3"), (0x34, "4"),
        (0x35, "5"), (0x36, "6"), (0x37, "7"), (0x38, "8"), (0x39, "9"),
    ];
    let key = KEYS.iter().find(|(code, _)| *code == vk).map(|(_, name)| *name).unwrap_or("?");
    format!(
        "{}{}{}{}",
        if mods & MOD_CTRL != 0 { "Ctrl+" } else { "" },
        if mods & MOD_SHIFT != 0 { "Shift+" } else { "" },
        if mods & MOD_ALT != 0 { "Alt+" } else { "" },
        key
    )
}

hudhook::hudhook!(ImguiDx11Hooks, OverlayLoop::new());
