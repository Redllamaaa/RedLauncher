# Shell port report

Done: `src-tauri/src/shell.rs` (trash, GitHub-release update check, Discord IPC presence), endpoints `/trash`, `/updater`, `/discord` in `lib.rs`, shim wiring in `tauri-shim.js` (`autoUpdateAction`, `discordwrapper`, TRASH_ITEM), Tauri bundle config + icons, rewritten `.github/workflows/build.yml`, `RUST_PORT.md`. `cargo test --offline` passes (all suites, incl. new `shell_golden`: 4 tests).

Golden: version ordering vs node-semver `gt` (`tests/record/shell_golden.js`, recorded with npm's bundled semver 7.7.4 because the worktree's `node_modules` are empty stubs).

Untested: live GitHub call, Discord socket (payload test is hand-written, `discord-rpc-patch` is not installed), real trash on a desktop (test tolerates a trashless box), CI workflow, the bundles themselves, the renderer wiring in the running app. I had to `mkdir web` (gitignored) so `generate_context!` compiles; `scripts/render-views.js` needs `npm ci`.

Open questions:
1. Updater repo: task said `RedLauncherOLD`; the Electron config and uicore's darwin link use `Redllamaaa/RedLauncher`. Which is right?
2. Real in-place updates: want `tauri-plugin-updater`? It needs a signing keypair (secret in CI) and a pubkey in `tauri.conf.json`; I did not generate one.
3. Release asset names change (`RedLauncher_<v>_amd64.AppImage`, `..._x64-setup.exe`, `..._aarch64.dmg`); uicore's hard-coded darwin download URL (`RedLauncher-setup-<v>-<arch>.dmg`) no longer matches.
4. `npm run dist`/electron-builder still exist; delete once the Tauri build is trusted.
