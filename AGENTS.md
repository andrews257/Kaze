# Kaze

Kaze is a native Windows x64 overlay written in Rust with Win32, Direct2D, DirectWrite, and DWM. Preserve the compact notch, the expanded control hub, and existing behavior unless the task calls for a change.

## Build and test

Use stable Rust with the `x86_64-pc-windows-msvc` toolchain, Visual Studio C++ Build Tools, and a Windows SDK. From the repository root:

```powershell
cargo build --release --locked
cargo test --release --locked
```

The app builds to `target\release\kaze.exe`. The installer uses `installer\build_installer.ps1` and Inno Setup 6. Use that workflow for installer changes and release work.

## Code map

- `src/main.rs` owns the HWND, message loop, focus and visibility, input routing, and renderer lifecycle.
- `src/state.rs` owns UI state, animation, layout targets, hit actions, and the media clock.
- `src/render/` draws the shell and tabs. `src/theme.rs` defines shared appearance tokens and metrics.
- `src/sys/` handles Windows integrations and background work. `src/sys/worker.rs` receives commands and publishes state snapshots.
- `src/config.rs` owns settings defaults and the legacy Athena data migration. Keep existing user data readable.

## Windows smoke tests

Kaze is single-instance. Check for an existing process before launching a build and distinguish the binary you test from an installed copy. Launch can update or remove per-user sign-in entries and migrate `%APPDATA%\Athena` to `%APPDATA%\Kaze`. A temporary `APPDATA` isolates the profile files under that path. The sign-in entries still belong to the current Windows user. Preserve the user's installed instance, sign-in entry, and data when testing.

Use [kaze-design](.agents/skills/kaze-design/SKILL.md) for changes to appearance, layout, and interaction design. Use [kaze-engineering](.agents/skills/kaze-engineering/SKILL.md) for work on the renderer, message loop, system integrations, persistence, or performance. Use both when a change crosses those areas.
