# DBTB Companion 2.5.0

A Windows x64 desktop companion for Dragon Ball: The Breakers, reconstructed from the supplied `DBTB-Improvements-1.2.0-xFPSUltrawide.CT` table and the earlier Python conversion. It restores the original region/IP, IP-lock, ultrawide, and FPS controls, plus the premade Raider patch and a hudhook-based in-game overlay panel.

## Features

- **Compatibility files:** mandatory `start_game.exe` + `EOSSDK-Win64-Shipping.dll` replacement with verified backups and one-click restoration; all other features stay disabled until both files are applied. Apply and restore are blocked while the game is running; the **Check** button is a read-only inspection of the two files on disk and always works while a game executable is selected.
- **Region/IP:** Osaka [JP] (`1.112.102.0`), Atlanta [NA] (`68.1.5.211`), France [EU] (`1.179.112.136`), and custom IPv4. The app reads the IP the game is actually on and shows it live; anything that is not a known region or one you applied yourself is your own IP and shows as **"Unchanged Region"** (your IP is never displayed). **Apply IP** writes the selected IP and enables the region lock automatically; **Undo region** restores the game's original IP, verifies it and returns the label to "Unchanged Region".
- **Ultrawide:** the four original xgcore.dll aspect-ratio / camera hooks from the CT table. Enabling, disabling, or changing them pokes the game window with a `WM_SIZE` pair so the engine applies the change immediately.
- **FPS:** the two original FPS/input-buffer hooks and the CT table's 120 / 240 multiplier choices. Enabling, disabling, or switching the mode applies immediately through the same `WM_SIZE` poke.
- **In-game overlay (hudhook 0.9 + Dear ImGui):** `dbtb_overlay.dll` is injected into the running game (on click via **Inject overlay**, or automatically with **Auto-inject on attach**) and draws a Dear ImGui panel inside the game's own DirectX 11 frames. Bind a hotkey in the Overlay group (key + Ctrl/Shift/Alt, or **Assign key**), and pick which screen corner the panel slides out of. **Hold the hotkey 1 second** and the full panel slides in from that corner, frees the mouse and draws its own cursor so you can control region/IP, the display patches and the premade role toggle; **tap the hotkey again** (or click the panel's X) and it slides back out and the mouse relocks to the game. **Tap the hotkey** (shorter than 1 second) at any time and a quick status banner — live region + premade role — slides in for 5 seconds, then slides out. The panel executes region/IP, premade role and ultrawide/FPS changes through the companion; it applies no game patches itself.
- **Install & auto-update (new in 2.4.0):** a new *Install & updates* group. *Check for updates on startup* / **Check now** query the GitHub release feed (`releases/latest.json` in the repository, baked in at build time) and apply an update automatically — download, SHA-256 verify, unpack, restart — keeping the portable zip in the app folder's `releases\` subfolder. *Desktop shortcut* creates/removes a shortcut on your desktop, **Pin to taskbar** invokes the shell's pin action, and *Start with Windows* adds a minimized per-user autostart so the companion attaches the moment Breakers runs. The window auto-fits every element to the monitor (scale + window size solve directly from the content's point size, with scrolling as last resort), which fixes the cut-off UI on smaller screens.
- **Premade Raider patch:** offline, exact-build-validated four-byte executable patch based on the supplied `flexWithPremades.py`; requires the game to be closed, creates a verified original backup, and offers one-click restoration. Its **Check** button is a read-only inspection of the executable and always works while a game executable is selected (even before the compatibility files are applied or while the game runs); apply and restore still require the game to be closed. Turning the compatibility files off turns an applied Raider patch off first.
- **Settings:** remembers the selected game executable and UI preferences.
- **No anti-cheat configuration handling:** the application does not inspect, replace, or modify `Settings.json`, and contains no anti-cheat bypass.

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

### Trial-match options for premade lobbies: what is and is not possible

Trial matches pick a role and a map, but they are a private, session-based flow that needs a full 8-player lobby before the room can start. A premade lobby cannot literally become a trial match — but the role half of the trial-match selection **is** achievable for public queues: the declared-role patch above lets each premade member announce Raider/Survivor/game-default while the party queues into normal matchmaking with any lobby size, no 8-player requirement. Declare **only one Raider per premade** — a match has a single Raider slot. Two hard limits come from the game's protocol and cannot be lifted by a client patch:

- **Map choice** does not exist on the public queue path. The members' request carries an identifier string, a flag byte and the role; the host's command payload carries two strings, search-range words and a flag — no map field anywhere. The trial room's map setting lives inside its private session-creation data, which the public matchmaker never reads.
- **The 8-player requirement** is enforced on the *server* side of the room-open protocol (see the next section), and a started private session still never queues into public matchmaking — the two flows are disjoint by design.
- **Roles cannot be assigned to members who do not run the Companion (including console players).** The role declaration travels only inside each member's own queue request, sent by that member's own game client and authenticated to their session — the patch edits that declaration in the member's own process, so it cannot reach a machine it does not run on. The host side was re-examined byte by byte in 2.3.1: the host's *TeamMatchMakerHost* payload (`0xD1`/`0xC8`) holds two identifier strings, search-range words and a host-migration flag, and the *Join/Search* requests (Diarkis command `0xCA`, flag `1`/`0`) hold a flag byte plus two or three identifier strings — every host-side request was dumped and none contains a role field or a per-member list, so there is no wire field a patched host could write "member X is Raider" into. A console client sends its own declaration from code nothing external can change. The server's own premade-flex behaviour (the base game's flexWithPremades) still applies to unpatched members, but it is probabilistic and decided server-side.

### Why the premade host is not flexed to Raider

The role argument only exists in the search-style request a premade member sends when the party queues. The premade **host** submits through a different code path entirely: the game's Diarkis networking issues a *TeamMatchMakerHost* command (Diarkis commands `0xD1`/`0xC8`) whose wire payload — built from the MatchMaker object's fields — contains two strings, search-range values and a host-migration flag, but **no role field at all**. The host's client never transmits a role declaration, so there is nothing a four-byte patch could flip: the server pins the team creator to the Survivor side by protocol design. (The one boolean in the host payload was investigated and identified as Diarkis host-migration state, not a role; forcing it would corrupt host migration.) To play the Raider, join a friend's premade as a member instead of hosting one — patched members declare the role chosen in the app exactly as before.

### Why "Trials Match with fewer than 8 players" is not a client patch (2.3.2 investigation)

Follow-up reverse-engineering pass into whether the trial/private-room mode could be modded to start with fewer than 8 players or queue into normal matchmaking. The room layer maps out cleanly in the binary — the network protocol classes (`ProtocolRequest*` / `ProtocolNotify*`), the Diarkis Room module (room events at `0xD8DEF0`, member-count queries, broadcast, chat, reserve handlers), and the data-driven room UI (`ShowStartRoomMenu`, `SetEnableRoomMenu`, `SetPracticeMode`, `ShowStartRoleMap`, `SetRole`, `SetMapName`, `SetBattleStartText`, `SetReadyButton` binding tables) — and the map shows three walls a client patch cannot climb:

- **Room lifecycle and the open gate.** Private rooms (trial matches) and public rooms (normal matchmaking) are two protocol families over the same room engine: `CasualRoom*` and `PracticeRoom*` each with Create → Join → RoleRequest → **Open** → CanOpen → OpenRoom → SDP exchange → battle. The decisive message, `ProtocolNotifyPracticeCanOpen` / `ProtocolNotifyCasualCanOpen`, is a **server-issued notification**: the client asks to open the room and the server tells it when opening is allowed. The room-start condition therefore lives behind the server's room service — a patched client can send the Open request early, but nothing in the client grants the permission that actually starts the battle. (Role selection inside a trial room, by contrast, is protocol-level — `PracticeRoomRoleRequest` — which is why console players can pick Raider there with no mod at all.)
- **The rule values are not in the binary.** There is no "8 players" client-side check in the room-start flow, and the condition key name found in earlier passes (`conConditionPlayerNum`) turned out to be a substring of the battle rule `RuleScrambleSpawnBeaconConditionPlayerNum` (beacon-spawn count), not a room gate. The room/mode rules live in external `.dt` data files loaded from disk (the `data/Common/CommonCsv/*.dt` family) and are enforced by the server's room service, so even the value to relax is not present in the executable.
- **A started private room never queues.** Even hypothetically opening a practice room with fewer members would yield a private P2P session with empty slots — the room protocol and the TeamMatchMaker queue share no bridge message on any side a client patch reaches. Filling the empty slots from the public queue would require the game's servers to route one flow into the other.

The practical consequence is unchanged from 2.3.0: trial-style **role** selection is achievable in public queues through the Premade role patch (each Companion member declares a role), while trial-style **map** selection and fewer-than-8 trial rooms are server-side decisions no client mod can make.

## Windows build requirements

All builds target Windows 10/11 x64. No precompiled Windows executable is included; the build script compiles on Windows.

- **Rust app + overlay DLL:** Rust stable MSVC toolchain, Visual Studio C++ Build Tools, CMake 3.20–3.31.x, and the Windows SDK. Run `rust\BUILD_WINDOWS.bat`. It builds `DBTB_Companion_Rust.exe` with the `dbtb_core.dll` engine, builds `dbtb_overlay.dll` (hudhook 0.9 + Dear ImGui) and packages the release zip. The overlay DLL must stay next to `DBTB_Companion_Rust.exe`; the app locates it there and injects it on demand.

## First run

1. Launch DBTB Companion (a compact, non-resizable window). Browse to `DRAGON BALL THE BREAKERS/bin/DRAGON BALL THE BREAKERS.exe` once; the path is saved.
2. In the **Compatibility files** group, click **Check**, then **Apply…** while the game is fully closed.
3. Start the game and wait for the main menu, then click **Attach**.
4. Select a region and click **Apply IP** (the region lock turns on with it); click **Undo region** to return to your own region ("Unchanged Region").
5. Enable **21:9** or **FPS** as needed.
6. In the **Overlay** group, click **Inject overlay** (or enable **Auto-inject on attach**), bind a hotkey, pick a corner, and use it in game: hold the hotkey 1 s for the full panel, tap it for the quick status, tap again to close.

The application restores installed code hooks on detach and during shutdown. Always close the companion (or press Detach) before closing the game when practical.

## Install & updates (2.4.0)

- **Install:** run the installer (`DBTB_Companion_v<VER>_Setup.exe`, built with Inno Setup 6). It installs per-user into a folder you choose (default `%LOCALAPPDATA%\Programs\DBTB Companion`, no admin rights), offers a desktop shortcut, and the auto-updater can update it in place.
- **Update:** with *Check for updates on startup* ticked the companion checks the release feed and updates itself automatically (the portable zip is kept in the app folder's `releases\` subfolder).
- **Release (owner):** see `GITHUB_SETUP.md` — `BUILD_RELEASE.bat` builds the app + overlay DLL + portable zip + installer, `COMMIT_RELEASE.bat` publishes them to the GitHub repository the updater reads.
