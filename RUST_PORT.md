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
4. **Launch**: `processbuilder` (JVM args, classpath, mods), `forgepatcher` (done), `authmanager`.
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
Debug smoke test: the renderer boots to the welcome view. `helios-core/dl` (hash validation, download engine, Mojang and distribution index processors, full repair; `dl_call` shim) is on `feat/port-helios-dl`, golden-tested against Node (54 scenarios) but not yet run in the app. `processbuilder` (`processbuilder.rs`: JVM args, classpath, mod lists, natives extraction, spawn; shim module `processbuilder`, output and exit polled via `drain`) is golden-tested against Node (25 scenarios: Forge 1.7.10/1.12/1.16/1.20/NeoForge 1.21, Fabric, LiteLoader, per platform/arch) and its spawn path is tested with `echo` for java; not yet run against a real game. Differences: a module of type `Forge` errors (the original calls a method helios-core 2.3.0 does not have), natives zip entries containing `..` are skipped, `os.release` comes from the kernel version (`10.0.<build>` on Windows), no `**********`-masked argument logging. `forgepatcher` (`forgepatcher.rs`: needsPatching, installer processors run through java; shim module `forgepatcher`, route `/forgepatcher`) is golden-tested against Node (19 scenarios, java stubbed; the real spawn is tested with a script). It is dead on the live path: helios-core 2.3.0 modules have no `isForgeGradle3`/`processors`/`installerVariables`/`clientPatch`, so the original throws `m.isForgeGradle3 is not a function` for any server with a `Forge` module (ported the same) and only Forge 1.13-1.16 data would reach the rest, which is ported faithfully including its quirks (`[x]` args become the libraries dir; a non-zero java exit throws inside an event handler in Node, the port returns `Unable to patch the game`; `gameDir` is never set so java runs in the launcher's cwd). `authmanager` (`authmanager.rs`: add/remove/validate for Mojang and Microsoft accounts, token refresh, selected-account bookkeeping, persisted through the shared `ConfigManager`; shim module `authmanager`, route `/authmanager`, async) is golden-tested against Node (73 scenarios against a scripted mock server and a temp launcher dir: requests sent, what each call settles with, the config file left on disk). Calls settle as the original's promise did (value, plain `{title, desc}` rejection, or `Error`); Error messages differ (got's vs `Response code N`). Differences: the original `console.log`s the whole Mojang authenticate response, tokens included, and logs error objects; the port logs nothing. A token missing from a server reply is stored as `null` (JS dropped the key); a Mojang refresh reply without `accessToken` counts as a failed refresh instead of wiping the token. Mojang validate resolves `undefined` when the request itself fails, as before, so uibinder drops the account. Not testable end to end: the Azure app registration lacks the `nativeclient` redirect URI. Next: a real launch end to end.

Shell (`shell.rs`, tests `shell_golden.rs`): **trash** (`/trash`, `trash` crate; Electron's `shell.trashItem` cannot run in Node, so the test checks file moved or error shape). **Auto update** (`/updater`: check, download, install+restart): `tauri-plugin-updater` against the signed `latest.json` of the latest `Redllamaaa/RedLauncherOLD` release (pubkey in `tauri.conf.json`; private key is a CI secret `TAURI_SIGNING_PRIVATE_KEY`). The plugin's version comparison is `semver::Version`, checked against node-semver `gt` (121 pairs). The live check/download/install, signing and `latest.json` generation are untested. "Allow prerelease" does nothing (`releases/latest` has none). **Discord** (`/discord`): activity built in the shim as before, IPC (unix socket `discord-ipc-N`, Windows pipe) in Rust; the SET_ACTIVITY payload is checked against a hand-written expectation, NOT recorded (the `discord-rpc-patch` package is hollow in `node_modules`); the socket was never run against a real Discord; replies are not read. **Packaging**: `tauri.conf.json` bundles AppImage/NSIS/DMG (icons generated into `src-tauri/icons`), `.github/workflows/build.yml` builds linux, windows, macOS arm64 and x64, signs, writes `latest.json` and publishes; never run in CI. The Electron files (`index.js`, `electron-builder.yml`, `dev-app-update.yml`) are left in place.
