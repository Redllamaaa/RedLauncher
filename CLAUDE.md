# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## Overview

RedLauncher: an Electron (Node 22, see `.nvmrc`) modded-Minecraft launcher for the Totem SMP. It is a fork of [HeliosLauncher](https://github.com/dscalzi/HeliosLauncher) and relies on `helios-core` / `helios-distribution-types` for distribution parsing, asset/mod validation and Microsoft/Mojang auth.

## Commands

```bash
npm ci               # install
npm start            # run the app (electron .)
npm run lint         # eslint . (double quotes, semicolons, 2-space indent; enforced via @stylistic)
npm run dist:linux   # also dist:win / dist:mac (electron-builder; config in electron-builder.yml)
```

There is no test suite. Releases are built by the manual `workflow_dispatch` workflow `.github/workflows/build.yml` on all three OSes.

## Architecture

- **Main process** — `index.js`: window creation, IPC (auto-updater, Microsoft login/logout windows, trash), `ejs-electron` templating of the `app/*.ejs` views (`frame.ejs` wraps `landing`/`login`/`settings`/`welcome`/`overlay`/etc.).
- **Preloader** — `app/assets/js/preloader.js` is the BrowserWindow `preload`. It loads `ConfigManager`, injects the common/instance dirs into `DistroAPI` (a known hack), fetches the distribution index, then sends `distributionIndexDone` to main, which relays it to the renderer.
- **Renderer** — runs with `nodeIntegration: true, contextIsolation: false`, so `app/assets/js/scripts/*.js` (loaded by `app.ejs`: `uicore.js`, `uibinder.js`, then per-view scripts such as `landing.js`, `settings.js`) use Node modules directly. `uibinder.js` handles view switching and binding.
- **Shared modules** in `app/assets/js/`: `configmanager.js` (persisted launcher/game config — the central state store), `authmanager.js` (account add/remove/validate), `processbuilder.js` (builds the Java launch args/classpath and spawns Minecraft, including Forge/Fabric handling and mod-config), `forgepatcher.js`, `dropinmodutil.js` (user drop-in mods), `serverstatus.js`, `discordwrapper.js`, `langloader.js` (+ `app/assets/lang/*.toml` strings; `_custom.toml` overrides), `ipcconstants.js` (IPC opcodes, Azure client ID).
- **Distribution index** — `app/assets/distribution.json` defines the servers, modpack files and `untrackedFiles` rules. `distromanager.js` points `REMOTE_DISTRO_URL` at this file on GitHub `master`, so the launcher reads it **remotely from the master branch**; changes to it take effect for users once merged. Its `version`/server `version` fields are separate from `package.json`'s version.
- **Auto-update** — `electron-updater` against GitHub releases; `dev-app-update.yml` is used in dev.
- `libraries/java/PackXZExtract.jar` is a bundled helper for extracting `.pack.xz` Forge libraries.

<!-- graphicle:start (added by graphicle setup; graphicle disconnect removes it) -->
## Graphicle
Use the `graphicle` MCP server for where or how something works, for questions across files or history, and before changing unfamiliar code: `recall_project` or `query_graph` with the question, then `get_node` and `get_neighbors` for one symbol; answers cite file and lines. For an exact identifier you already know, grep is enough.
Without the server, run `graphicle context "<question>"` in a terminal.
<!-- graphicle:end -->
