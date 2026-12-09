# Tasks: Mods tab for low-FPS players (see tasks/plan.md, SPEC-mods-page.md)

## Task 1: Fetch and cache Modrinth categories
Add category lookup to `expand_modrinth` and put `categories` on the raw module.
- Acceptance:
  - [x] Slugs without a `project:<slug>` cache entry are fetched in one batched `/v2/projects?ids=[...]` call and cached
  - [x] Cached entries need no network; module gets `categories` from cache
  - [x] Fetch failure leaves the module untagged, caches nothing, `expand_modrinth` still returns Ok
  - [x] Tag fetch uses a short timeout (~5s), artifact fetch behaviour unchanged
  - [x] github.* mods untouched
- Verify: `cd src-tauri && cargo test expand_tests` (new tests: cached tags surface; failed fetch tolerated) and existing `modrinth_mod_uses_cache_without_network` still passes
- Dependencies: None
- Files: `src-tauri/src/distroapi.rs`
- Scope: Small

## Task 2: Emit `fps` and order optimization mods first
- Acceptance:
  - [x] `level()` adds `"fps": true` when `rawModule.categories` contains `"optimization"`, else `false`
  - [x] `view()` orders top level: required, then optional fps, then other optional (stable); sub-mods unchanged
- Verify: `cd src-tauri && cargo test settingsmods` (new tests for flag, missing categories, ordering)
- Dependencies: None (Task 1 supplies real data; tests use json fixtures)
- Files: `src-tauri/src/settingsmods.rs`
- Scope: XS

### Checkpoint: Data
- [x] `cd src-tauri && cargo test --lib` all green

## Task 3: Badge, confirm, protected bulk-disable
- Acceptance:
  - [x] `modsToHtml` renders a "Boosts FPS" badge and `data-fps` on the toggle for `m.fps`
  - [x] Unchecking an fps toggle reverts it and opens the overlay "This mod improves FPS. Turn it off?" with Keep on / Turn off; Turn off applies it (status colour and count update)
  - [x] "Disable all" skips fps toggles without prompting; "Enable all" unchanged
  - [x] Badge/strings in `en_US.toml`; all interpolated values still escaped
- Verify: `npm run lint`; `cd src-tauri && cargo build`; manual in app (badge, confirm both ways, Disable all, count)
- Dependencies: Tasks 1-2
- Files: `app/assets/js/scripts/settings.js`, `app/assets/css/launcher.css`, `app/assets/lang/en_US.toml`
- Scope: Small

### Checkpoint: Behaviour
- [x] Lint and build clean; spec criteria 1-4 observed in the running app; commit

## Task 4: Layout (full width, tighter rows, pinned controls)
- Acceptance:
  - [ ] `#settingsModsContainer` and `#settingsModsSearch` use full content width
  - [ ] Row padding reduced; dot, name, version, badge, toggle on one line
  - [ ] Search box and section headers (count + bulk buttons) stay visible while scrolling a 90-mod list; verified against the real scroll container
- Verify: `npm run lint`; manual at default window size with the real distribution
- Dependencies: Task 3 (badge affects row width)
- Files: `app/assets/css/launcher.css`, possibly `app/settings.ejs`
- Scope: Small

## Task 5: Transitions and reduced motion
- Acceptance:
  - [ ] Toggle changes status colour/badge smoothly; filter show/hide does not jump the list
  - [ ] `@media (prefers-reduced-motion: reduce)` disables all of it
  - [ ] Toggles, bulk buttons and the confirm are keyboard-operable with visible focus
- Verify: `npm run lint`; manual incl. reduced-motion emulation and keyboard-only pass
- Dependencies: Task 4
- Files: `app/assets/css/launcher.css`, `app/assets/js/scripts/settings.js` (only if filter needs a class instead of `hidden`)
- Scope: Small

### Checkpoint: Complete
- [ ] All 9 spec success criteria met (incl. offline launch with an old cache)
- [ ] `npm run lint` and `cargo test --lib` pass; review with human
