# JS → Rust port checklist

About 5,100 lines of JS remain: UI scripts (~4,500), shim glue (~520), build tooling.

## A. Verify the Rust side first
- [ ] Run a real launch end to end: login, download, launch, game starts. (2026-12-06: debug build, saved Microsoft account -> downloaded 904 MB, Fabric 26.3 launched with 216 mods, user set, joined server. NOT verified: a fresh Microsoft sign-in, blocked by the Azure redirect URI.)
- [x] `dl` runs in the app: `feat/port-helios-dl` is stale, master already has identical `src-tauri/src/dl` (same commits under other hashes; merging conflicts, don't). Full repair downloaded the whole instance in the real app.
- [x] `processbuilder` ran a real game: Fabric 26.3, jre-25, ZGC args, 216 mods loaded, `Setting user`, LWJGL up, connected to the server.
- [x] N/A: the only server (`tsmp-26-3`) has Fabric/FabricMod/Library/VersionManifest modules, no Forge. forgepatcher is unreachable.
- [ ] (user) Add the `nativeclient` redirect URI to the Azure app so Microsoft auth can be tested end to end.
- [x] `Forge` module type: deleted forgepatcher (rs, shim, landing.js call, tests) and processbuilder's erroring Forge branch; restore from git if a Forge server returns.

## Leftovers (done 2026-12-07)
- [x] File selectors: `/dialog` endpoint on `rfd` (native open dialog, files or folders, extension filters). Builds; the dialog itself not clicked through.
- [x] Natives temp folder cleanup at startup (`lib.rs` setup), verified by a leftover `/tmp/WCNatives` being removed.

## B. Delete dead glue
- [x] `distromanager.js` is NOT dead: now built into `rl.js` (`rl.DistroAPI`); the file is gone.
- [x] `ipcconstants.js` removed (constants now in `tauri-shim.js`). `tauri-pre.js` is gone too (the vendored types now fill `window.rlTypes`).
- [x] `langloader.js` removed along with `render-views.js` (`lang.rs` is shared with `build.rs`). Unused npm deps (`ejs`, `fs-extra`, `lodash.merge`, `toml`) dropped.
- [x] `ipcRenderer.send` now throws on unknown channels (all channels the scripts use are handled). Not yet exercised in the running app.

## C. Move remaining logic into Rust
- [x] Discord activity is built in Rust (`lib.rs` `/discord` init, using `lang.rs`); the shim only forwards `{gen, serv, details}`. Builds and the app boots; presence itself untested (needs a running Discord client).
- [x] `scripts/render-views.js` replaced by `src-tauri/build.rs` (mini EJS evaluator + post-processing). Its `web/` output is byte-identical to the Node render. Still needs `npm ci` for jquery and the vendored types.

## D. UI scripts (decision needed)
`RUST_PORT.md` plans to keep the JS UI. ~4,500 lines of DOM glue.
- [x] Decided 2026-12-07: the UI scripts stay JS. Only data logic moves to Rust (done: mods tab tree and toggles, launch sequence, change logs, Discord, dialogs).
- [x] Keeping the JS UI. `tauri-shim.js` is replaced by `rl.js` (`window.rl`): no `require`/`electron`/`process` emulation; scripts call `rl.*` directly. Debug app boots to the landing view; login, settings, launch flows not re-tested by hand.
- [ ] ~~If porting, smallest first~~ (not planned):
  - [ ] `welcome.js` (9), `loginOptions.js` (54)
  - [ ] `login.js` (256)
  - [ ] `uicore.js` (240)
  - [ ] `overlay.js` (400)
  - [ ] `uibinder.js` (521)
  - [ ] `landing.js` (1148)
  - [ ] `settings.js` (1801)

## E. Tooling and docs
- [x] N/A: JS stays, so ESLint stays.
- [ ] Update `CLAUDE.md` and `RUST_PORT.md` after each step.
