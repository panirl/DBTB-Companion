# Publishing DBTB Companion to GitHub (owner guide)

This is the one-time setup plus the per-release routine for the auto-updater.
Everything here runs on your Windows machine with [Git for Windows](https://git-scm.com/download/win) installed; the optional GitHub-Release step additionally uses the [gh CLI](https://cli.github.com/).

## 1. One-time repository setup

1. Create the repository on GitHub — **owner: PanIRL**, name e.g. `DBTB-Companion`, and make it **public**. The updater reads `releases/latest.json` through `raw.githubusercontent.com`, which needs no token **only for public repositories**; a private repo would force you to bake a personal access token into the app.
2. **Who may commit:** a fresh repository under your account has exactly one writer — you. Do not add collaborators. Optionally also protect `main` (Settings → Branches → Add rule → require a pull request before merging is *not* needed; "restrict who can push" with just your account is enough). Client-side, `COMMIT_RELEASE.bat` warns when `git user.name` is not `PanIRL` and asks before continuing — but the real enforcement is the repository's collaborator list.
3. Put this source folder into git and push it:

   ```bat
   cd /d "C:\path\to\DBTB_Companion_v2.4.0"
   git init -b main
   git add .
   git commit -m "DBTB Companion 2.4.0 source"
   git remote add origin https://github.com/PanIRL/DBTB-Companion.git
   git push -u origin main
   ```

   `.gitignore` already excludes `rust\target\`, `rust\release\`, `rust\overlay_dll\target\` and `dist\`; the `releases\` folder is intentionally tracked — it is what the updater reads.

## 2. Per-release routine

1. **Build:** run `BUILD_RELEASE.bat` from the source root. It
   - reads the version from `rust\Cargo.toml`,
   - bakes `DBTB_GITHUB_REPO=<owner/name>` (first argument, default `PanIRL/DBTB-Companion`) into the binary as the updater feed,
   - builds app + overlay DLL (`rust\BUILD_WINDOWS.bat`),
   - packs `dist\DBTB_Companion_v<VER>_Portable.zip`,
   - compiles `dist\DBTB_Companion_v<VER>_Setup.exe` with Inno Setup 6 (if installed),
   - writes `dist\releases\latest.json` (version + SHA-256 per file).

   To publish under a different repository name, pass it explicitly: `BUILD_RELEASE.bat 2.4.0 PanIRL/SomeOtherName` — the same string must stay the same for every later build, because installed copies only ever talk to the repository that was baked in.
2. **Publish:** run `COMMIT_RELEASE.bat`. It opens file dialogs to select the portable zip (required) and the installer exe (optional), copies both into `releases\`, regenerates `releases\latest.json`, commits and pushes. Optionally also creates a GitHub Release with the same files if `gh` is installed. The updater only needs the repository files — the GitHub Release page is cosmetic.
3. **Verify:** open `https://raw.githubusercontent.com/PanIRL/DBTB-Companion/main/releases/latest.json` in a browser; it must show the new version. Raw CDN caching is short (~5 min), so installed apps pick the update up within minutes.

## 3. How the updater behaves in the app

- *Check for updates on startup* (ticked by default) checks once at launch; *Check now* checks on demand. A newer `version` in `latest.json` triggers: download the portable zip → verify SHA-256 → unpack to `%TEMP%\DBTB_update` → run a generated apply script → the app closes; the script copies the new files over the install folder, **saves the portable zip into `<app folder>\releases\`**, restarts the companion and deletes itself.
- The update target is the folder the running exe is in. The installer's default (`%LOCALAPPDATA%\Programs\DBTB Companion`) is user-writable; if someone installs into `Program Files` the update will fail with a clear message instead of silently breaking.
- Preferences (including the three tickboxes) live in `%APPDATA%\DBTBCompanion\preferences.ini` and survive updates.
