# JS → Rust port checklist

About 5,100 lines of JS remain: UI scripts (~4,500), shim glue (~520), build tooling.

## A. Verify the Rust side first
- [ ] Run a real launch end to end: login, download, launch, game starts. (2026-12-06: debug build, saved Microsoft account -> downloaded 904 MB, Fabric 26.3 launched with 216 mods, user set, joined server. NOT verified: a fresh Microsoft sign-in, blocked by the Azure redirect URI.)
- [x] `dl` runs in the app: `feat/port-helios-dl` is stale, master already has identical `src-tauri/src/dl` (same commits under other hashes; merging conflicts, don't). Full repair downloaded the whole instance in the real app.
- [x] `processbuilder` ran a real game: Fabric 26.3, jre-25, ZGC args, 216 mods loaded, `Setting user`, LWJGL up, connected to the server.
- [x] N/A: the only server (`tsmp-26-3`) has Fabric/FabricMod/Library/VersionManifest modules, no Forge. forgepatcher is unreachable.
- [ ] (user) Add the `nativeclient` redirect URI to the Azure app so Microsoft auth can be tested end to end.
- [x] `Forge` module type: deleted forgepatcher (rs, shim, landing.js call, tests) and processbuilder's erroring Forge branch; restore from git if a Forge server returns.

## B. Delete dead glue
- [x] `distromanager.js` is NOT dead: the shim bundles it and runs it at startup against the Rust-backed `helios-core/common`. Keep until the UI stops using `require`.
- [x] `ipcconstants.js` removed (constants now in `tauri-shim.js`). `tauri-pre.js` must stay: the vendored helios-distribution-types scripts need `window.exports`.
- [ ] `langloader.js` is still needed at build time by `scripts/render-views.js` (renders EJS); only removable together with that script (section C).
- [x] `ipcRenderer.send` now throws on unknown channels (all channels the scripts use are handled). Not yet exercised in the running app.

## C. Move remaining logic into Rust
- [ ] Build the Discord activity in Rust (`shell.rs`) instead of the shim; presence already runs there.
- [ ] (Optional) Replace `scripts/render-views.js` with a `build.rs` step.

## D. UI scripts (decision needed)
`RUST_PORT.md` plans to keep the JS UI. ~4,500 lines of DOM glue.
- [ ] Decide: keep or port.
- [ ] If keeping: replace the shim's fake `require`/`electron` with direct `invoke()` calls, then drop `tauri-shim.js` (452 lines).
- [ ] If porting, smallest first:
  - [ ] `welcome.js` (9), `loginOptions.js` (54)
  - [ ] `login.js` (256)
  - [ ] `uicore.js` (240)
  - [ ] `overlay.js` (400)
  - [ ] `uibinder.js` (521)
  - [ ] `landing.js` (1148)
  - [ ] `settings.js` (1801)

## E. Tooling and docs
- [ ] Remove `eslint.config.mjs` and `npm run lint` once no JS is left.
- [ ] Update `CLAUDE.md` and `RUST_PORT.md` after each step.
