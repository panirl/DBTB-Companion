# DBTB Companion 2.1.3 — Rust

Primary Windows x64 application (egui) with the `dbtb_core` patch engine, plus the injectable in-game overlay DLL (hudhook 0.9 + Dear ImGui, DirectX 12).

## Build requirements
- Rust stable MSVC toolchain (`x86_64-pc-windows-msvc`)
- Visual Studio 2022 C++ Build Tools and Windows SDK
- Standalone CMake 3.20 through 3.31.x (3.31.x recommended for the bundled Keystone source build)

Run `BUILD_WINDOWS.bat`. It builds the application, then builds the overlay DLL inside `overlay_dll/` (its own standalone workspace) and packages the release zip with `dbtb_overlay.dll` next to the executable. The script prefers `C:\Program Files\CMake\bin` when present; set `CMAKE_BIN` to a custom CMake `bin` directory before running if needed. CMake 4.x is rejected because the bundled Keystone CMake sources still use legacy policy settings.

## Layout
- `src/main.rs` — the application (egui UI, preferences, attach/detach flow).
- `src/lib.rs` — `dbtb_core`: process attach, region/IP pointer writes, ultrawide and FPS hooks.
- `src/eos_patch.rs` — the compatibility-files patch (embedded `patch_files/`, verified backups).
- `src/raider_patch.rs` — the premade Raider executable patch (offset-validated, backed up).
- `src/overlay_inject.rs` — app side of the overlay: named shared section (protocol v1) and `CreateRemoteThread` + `LoadLibraryW` injection, with non-Windows stubs so tests run anywhere.
- `src/overlay_shared.rs` — the shared state block (layout version 1), compiled into BOTH the app and the DLL through `#[path]`; single-writer-per-field discipline, 16-slot command queue, heartbeats.
- `overlay_dll/` — standalone-workspace crate building `dbtb_overlay.dll` on hudhook 0.9 (DX11 backend — the game presents through a D3D11 device's IDXGISwapChain::Present, matching the proven dbtb-improvements overlay; hudhook bundles Dear ImGui and MinHook, and every hook in the process goes through hudhook's single MinHook instance — `mh::MhHook` — with no second MinHook crate). `src/lib.rs` implements the `ImguiRenderLoop` (hotkey state machine, corner slide animations, mouse lock/unlock, quick status), `src/ffi.rs` calls plain Win32 (async key state, cursor, shared memory) through hudhook's `windows` re-export.
- `patch_files/` — the two compatibility files embedded at build time.

## Compatibility files patch
- Replaces the game-root `start_game.exe` (one folder above `bin`) and the `bin` folder's `EOSSDK-Win64-Shipping.dll` with the two files embedded from `patch_files/` via `include_bytes!`.
- `start_game.exe`: 21,504 bytes, SHA-1 `788c7f80e2e80e5fbe8796850c900e8a39bc1a40`.
- `EOSSDK-Win64-Shipping.dll`: 58,880 bytes, SHA-1 `29d09d546b03a05e087c448aa04353dec118907c`.
- Verified backups (`.dbtb-original.bak` + `.dbtb-original.sha1`) are made before replacement; restoring turns an applied Raider patch off first. Apply and restore are refused while the game is running; the read-only **Check** buttons of both patch groups always work while a game executable is selected. Both checks also run automatically when the app starts, and the result is mirrored into the in-game full panel.

## Premade Raider patch definition
- Supported executable size: `25,826,816` bytes.
- Patch offset: `0x597291`; replacement bytes: `41 B1 02 90`.
- Original and patched four-byte SHA-1 signatures are validated; unknown builds are rejected.

## In-game overlay behavior
- Injection is manual (**Inject overlay**, requires attach) or automatic (**Auto-inject on attach**, re-injects after game restarts; 5 s backoff after failures). The DLL finds the shared section on its own once the app has created it.
- Hotkey: **hold 1 s** → full panel slides in from the chosen corner, mouse freed (game input filtered, cursor unclipped); **tap again** → panel slides out, cursor re-clipped to the game's client area, pointer hidden; **tap < 1 s** → 5-second quick status, then it slides out. `GetAsyncKeyState` polling is immune to the input filtering.
- **Quick status lines are chosen in the app** (Overlay group tick boxes: Region, Raider, FPS unlock, FPS counter — all on by default, published as `quick_mask` bits). The full panel additionally shows the compatibility-files and Raider patch state the app checked on disk.
- The DLL publishes its heartbeat, measured Present FPS, panel-open and mouse-unlocked flags; the app shows them in the Overlay status line. If the app's heartbeat stops for 3 s the DLL idles and relocks the mouse; if the DLL is silent for 2 s the app reports it.
- The panel queue region/IP and display-patch commands to the app (16-slot ring in the shared block); the app executes them with the attached engine exactly like its desktop buttons. The DLL never patches the game itself.
