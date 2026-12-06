# RedLauncher → Rust (Tauri) port plan

Decisions: Tauri shell, existing HTML/CSS/JS UI kept in a webview, **helios-core reimplemented in Rust**
(no Node sidecar). Every ported module is recorded against the Node original and must pass
`rust-anything gate` before it replaces anything.

Size: 5,761 lines in the repo (no tests) plus ~3,600 lines of compiled `helios-core` JS.

## Phases

0. **Scaffold**: `src-tauri/` crate. Pre-render the `app/*.ejs` views to static HTML (ejs-electron is
   gone). Replace `ipcRenderer`/`@electron/remote`/`nodeIntegration` in `app/assets/js/scripts/*.js`
   with a thin `invoke()` layer. Nothing else changes yet.
1. **Leaf logic** (pure, recordable): `langloader` (+toml), `configmanager` (JSON state, paths),
   `serverstatus` (net ping), `dropinmodutil`, `ipcconstants`, `launcherutil`.
2. **helios-core, pure parts**: `common` (maven ids, library/version paths, rules/OS checks),
   `model` (distribution index + types from `helios-distribution-types`), `java` discovery.
3. **helios-core, I/O parts**: `dl` (download + hash validation, the real hot path), then
   `mojang`/`microsoft` auth (needs recorded HTTP fixtures; never record with real credentials).
4. **Launch**: `processbuilder` (JVM args, classpath, mods), `forgepatcher`, `authmanager`.
5. **Shell**: window/login windows, auto-update (`tauri-plugin-updater` against GitHub releases),
   Discord RPC, trash, packaging for win/mac/linux.

## Constraints and risks

- `rust-anything` ports one directory at a time and verifies by recording the Node original, so it
  fits phases 1-4. It cannot verify the window UI or Tauri glue (phases 0, 5): check those by hand.
- Auth and download code needs recorded or mocked network responses, not live calls.
- `distribution.json` is read remotely from `master`; the Rust parser must stay compatible with it.
- Per-module gates pass before moving on; a module stays off until it matches every recorded case.

## Status

Ported and golden-tested against Node: langloader, serverstatus, configmanager, dropinmodutil, maven/mojang utils,
distribution model, DistributionAPI, `semver.prerelease`/`satisfies`, helios-core `java` (validation, discovery,
ranking; JDK download/extract and `loadMojangLauncherData` are ported but only unit-tested, no Node golden).
Debug smoke test: the renderer boots to the welcome view. `helios-core/dl` (hash validation, download engine, Mojang and distribution index processors, full repair; `dl_call` shim) is on `feat/port-helios-dl`, golden-tested against Node (54 scenarios) but not yet run in the app. Next: run a real launch through it, then `processbuilder`, `forgepatcher`, `authmanager`.
