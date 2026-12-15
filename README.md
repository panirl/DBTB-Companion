<p align="left">
  <img width="128" height="128" alt="appicon" src="https://github.com/user-attachments/assets/796c7cef-890b-4492-856f-dc857b7fbffa" /> 
</p> 

## DBTB Companion 2.7.0

A Windows x64 desktop companion for Dragon Ball: The Breakers, coded in Rust, reconstructed from the supplied `DBTB-Improvements-1.2.0-xFPSUltrawide.CT` table and the earlier Python conversion. It enables region selection, setting FPS cap to 120/240 controls, queueing up Raider in a premade complete with a hudhook-based in-game overlay panel.

<img width="858" height="570" alt="image" src="https://github.com/user-attachments/assets/52948d20-fb75-49e6-ba3d-2d7a28dfa284" />

## Features

- **Compatibility files:** mandatory to run this app, files are: `start_game.exe` + `EOSSDK-Win64-Shipping.dll` replacement with verified backups and one-click restoration; the **Check** button is a read-only inspection of the two files on disk and always works while a game executable is selected. 
- **Region/IP Selection:** Functions the same as a VPN only specifically changes the region of the game, available preset regions are Osaka [JP], Atlanta [NA], France [EU]. The app reads the IP the game is actually on and shows it live; anything that is not a known region or one you applied yourself is your own IP and shows as **"Unchanged Region"** (your IP is never displayed). **Apply IP** writes the selected IP and switches the matchmaking region.
- **Ultrawide:** custom 21:9 aspect ratio for ultrawide monitors
- **FPS cap unlock:** 120 / 240 fps cap choices. Enabling, disabling, or switching the mode applies the changes immediately.
- **In-game overlay (hudhook 0.9 + Dear ImGui):** Injects an overlay into the game. Bind a hotkey in the Overlay group (key + Ctrl/Shift/Alt, or **Assign key**), and pick which screen corner the panel will appear, on hotkey held it will free the mouse and draws its own cursor so you can control region/IP, the display patches and the premade role toggle; **Tap the hotkey** (shorter than 1 second) at any time and a quick status banner — live region + premade role. The panel executes region/IP, premade role and ultrawide/FPS changes through the companion; it applies no game patches itself.
- **Install & auto-update (new in 2.4.0):** a new *Install & updates* group. *Check for updates on startup* 
- **Premade Raider patch:** will allow you to queue Raider while being part of a premade, changing this setting can be done ingame although it will require you to leave the current lobby you're in and join again to apply the change.
- **Settings:** remembers the selected game executable and UI preferences.

<img width="304" height="109" alt="image" src="https://github.com/user-attachments/assets/2315c764-aa11-49a3-b94e-2bc9773e6b09" />

<img width="432" height="391" alt="image" src="https://github.com/user-attachments/assets/7553effc-a474-4990-bd3a-060191d216ed" />

## Important technical notes

1. The four CE `THREADSTACK0` pointer paths are runtime-thread-relative and are written only when their destination holds a valid IPv4 string. This is a best-effort adaptation, not a guaranteed one-to-one reproduction of Cheat Engine's behavior.
2. The ultrawide and FPS hooks depend on exact byte signatures from the supplied table; a game update can change them. The tool refuses ambiguous/missing signatures rather than guessing.
3. Attaching to the game and modifying its memory is a form of in-process modification: no EasyAntiCheat files are touched, but the memory patches themselves may be detected by the game or its protections. This is an experimental user-mode utility; use it only with software and accounts you are authorized to modify.
4. **Region warning:** do not change region while matchmaking or during an active match; it may cause unexpected behavior or a crash.
5. The companion detaches from the game (restoring installed hooks) when it is closed, and auto-detaches when the game closes.

## Compatibility files patch

The **Compatibility files** group replaces two files from the supplied premade-Raider package, both embedded at build time from `rust/patch_files/`:

- `start_game.exe` — the game-root launcher, one folder **above** the `bin` folder (21,504 bytes, SHA-1 `788c7f80e2e80e5fbe8796850c900e8a39bc1a40`).
- `EOSSDK-Win64-Shipping.dll` — the EOS SDK DLL inside the `bin` folder (58,880 bytes, SHA-1 `29d09d546b03a05e087c448aa04353dec118907c`).

Each original is copied to `<file>.dbtb-original.bak` with its SHA-1 recorded beside it before anything is changed, and every copy is hash-verified. **Restore originals** puts both back (and turns off an applied Raider patch first). Apply and restore require the game and its launcher to be fully closed; neither `Settings.json` nor any EasyAntiCheat file is modified.

## Premade role executable patch

The **Premade role patch** group applies the same supported build as the supplied script: a 25,826,816-byte executable with a four-byte change at offset `0x597291`. The bytes are `41 B1 <role> 90` — `mov r9b, <role>` plus a `nop` — where `<role>` is the declared role a premade **member** sends with the party's queue request. Since 2.3.0 the role is selectable: **Raider** (`2`, the original flexWithPremades behaviour), **Survivor** (`0`, the server will not flex the member), or **Game default** (`3`, the game's own flex value — the server may pick the member). Check, Apply and Restore recognize every variant (and the legacy Raider-only disk patches written by companion versions up to 2.1.2), the choice persists in `preferences.ini`, and switching the role while the patch is live re-applies it in place. Since 2.1.3 the patch is **session-only**: Apply writes the bytes into the running game's memory and Restore removes them again; nothing on disk is touched, and the patch reverts by design when the game closes. It does not modify `Settings.json` or any EasyAntiCheat file.

## Windows build requirements

All builds target Windows 10/11 x64. No precompiled Windows executable is included; the build script compiles on Windows.

- **Rust app + overlay DLL:** Rust stable MSVC toolchain, Visual Studio C++ Build Tools, CMake 3.20–3.31.x, and the Windows SDK. Run `rust\BUILD_WINDOWS.bat`. It builds `DBTB_Companion_Rust.exe` with the `dbtb_core.dll` engine, builds `dbtb_overlay.dll` (hudhook 0.9 + Dear ImGui) and packages the release zip. The overlay DLL must stay next to `DBTB_Companion_Rust.exe`; the app locates it there and injects it on demand.

## First run

1. Launch DBTB Companion (a compact, non-resizable window). Browse to `DRAGON BALL THE BREAKERS/bin/DRAGON BALL THE BREAKERS.exe` once; the path is saved.
2. In the **Compatibility files** group, click **Check**, then **Apply…** while the game is fully closed.
3. Start the game and wait for the main menu, then click **Attach**.
4. Select a region and click **Apply IP** (the region lock turns on with it); click **Undo region** to return to your own region ("Unchanged Region").
5. Enable **21:9** or **FPS** as needed.
6. In the **Overlay** group, click **Enable overlay**, bind a hotkey, pick a corner, and use it in game: hold the hotkey 1 s for the full panel, tap it for the quick status, tap again to close.

The application restores installed code hooks on detach and during shutdown. Always close the companion (or press Detach) before closing the game when practical.

## Install & updates (2.7.0)

- **Install:** run the installer (`DBTB_Companion_v2.7.0_Setup.exe`, built with Inno Setup 6). It installs per-user into a folder you choose (default `%LOCALAPPDATA%\Programs\DBTB Companion`, no admin rights), offers a desktop shortcut, and the auto-updater can update it in place.
- **Update:** with *Check for updates on startup* ticked the companion checks the release feed and updates itself automatically (the portable zip is kept in the app folder's `releases\` subfolder).
