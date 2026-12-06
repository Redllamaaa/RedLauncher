# Shell port report

Done: `src-tauri/src/shell.rs` (trash, `tauri-plugin-updater` auto update, Discord IPC presence), endpoints `/trash`, `/updater`, `/discord` in `lib.rs`, shim wiring in `tauri-shim.js` (`autoUpdateAction`, `discordwrapper`, TRASH_ITEM), Tauri bundle config + icons, rewritten `.github/workflows/build.yml`, `RUST_PORT.md`. `cargo test --offline` passes (all suites, incl. new `shell_golden`: 4 tests).

Golden: semver ordering (what the plugin uses) vs node-semver `gt` (`tests/record/shell_golden.js`, recorded with npm's bundled semver 7.7.4 because the worktree's `node_modules` are empty stubs).

Untested: live update check/download/install, signing, `latest.json` generation, Discord socket (payload test is hand-written, `discord-rpc-patch` is not installed), real trash on a desktop (test tolerates a trashless box), CI workflow, the bundles themselves, the renderer wiring in the running app. I had to `mkdir web` (gitignored) so `generate_context!` compiles; `scripts/render-views.js` needs `npm ci`.

Before the first release (yours to do):
1. Add GitHub secret `TAURI_SIGNING_PRIVATE_KEY` = contents of `updater.key` in the shared notes folder (generated without a password; the matching pubkey is in `tauri.conf.json`). Keep the key out of the repo; if you rather make your own pair, `cargo tauri signer generate` and replace `plugins.updater.pubkey`.
2. The first Tauri release must be newer than 2.1.9, and Electron installs will not auto-update into it (different updater/format): users install it once by hand.
3. Prereleases are not offered (updater endpoint is `releases/latest`).
4. `npm run dist`/electron-builder still exist; delete once the Tauri build is trusted.
