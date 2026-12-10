# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## Overview

RedLauncher: a Tauri (Rust shell in `src-tauri/`, Node 22 for the build scripts, see `.nvmrc`) modded-Minecraft launcher for the Totem SMP. It is a fork of [HeliosLauncher](https://github.com/dscalzi/HeliosLauncher) and relies on `helios-core` / `helios-distribution-types` for distribution parsing, asset/mod validation and Microsoft/Mojang auth.

## Commands

```bash
npm ci               # install
cargo build          # from src-tauri/; build.rs renders app/*.html into web/ (needs npm ci first)
npm run lint         # eslint . (double quotes, semicolons, 2-space indent; enforced via @stylistic)
cargo tauri build    # from src-tauri/, needs @tauri-apps/cli
```

There is no test suite. Releases are built by the manual `workflow_dispatch` workflow `.github/workflows/build.yml` on all three OSes.

## Architecture

- **Shell** — `src-tauri/` (Rust): window, IPC endpoints, updater, the distribution, download, Java and auth code originally from helios-core. `app/assets/js/rl.js` is the renderer's client for it (`window.rl`: plain proxies over sync/async requests to Rust, no `require` emulation); `src-tauri/build.rs` renders `app/app.html` to `web/`.
- **Renderer** — `app/assets/js/scripts/*.js` (`uicore.js`, `uibinder.js`, per-view scripts) run in the webview against the shim.
- **Shared modules** in `app/assets/js/`: `configmanager.js` (persisted launcher/game config — the central state store), `authmanager.js` (account add/remove/validate), `processbuilder.js` (builds the Java launch args/classpath and spawns Minecraft, including Forge/Fabric handling and mod-config), `forgepatcher.js`, `dropinmodutil.js` (user drop-in mods), `serverstatus.js`, `discordwrapper.js`, `app/assets/lang/*.toml` strings (`_custom.toml` overrides; loaded by `src-tauri/src/lang.rs`).
- **Distribution index** — served from `https://cdn.redllamaaa.uk/launcher/distribution.json` (set as `REMOTE_DISTRO_URL` in `rl.js`; managed on the dashboard, not in this repo). Its `version`/server `version` fields are separate from `package.json`'s version.
- **Auto-update** — `tauri-plugin-updater` against GitHub releases (`src-tauri/tauri.conf.json`).
