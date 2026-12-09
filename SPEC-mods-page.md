# Spec: Mods tab for low-FPS players — V1

Builds on the shipped search / bulk-toggle / escaping change (commit `63a37b9`). Intent was agreed in an interview; this spec turns it into requirements.

## Objective

A Totem SMP player on a weaker PC can raise their FPS from the settings Mods tab without breaking anything.

- Modrinth `optimization` mods are marked "Boosts FPS" and protected from accidental switch-off.
- The page is easier to scan (denser, full width, pinned controls) and feels smoother (transitions).

**User:** a player with a low-FPS machine, unsure which of ~95 mods to cut.
**Why:** rows show only name and version, so FPS helpers can't be told from FPS costs, and switching a helper off lowers FPS. The list is also a long, narrow column (`#settingsModsContainer` is 75% wide).
**Success:** see Success Criteria.

## Assumptions

1. The tag source is Modrinth `categories` (verified live: Async Logger and Better Block Entities return `optimization`; 3D Skin Layers does not).
2. Only mods with a `modrinth.<slug>:…` id are tagged. `github.…` mods and anything offline-and-uncached are untagged and behave as today.
3. The tag is read at distribution-expansion time in Rust (`expand_modrinth`), not by the renderer, so the renderer never calls Modrinth.
4. `distribution::build` keeps unknown raw-module fields reachable at `rawModule`, as `level()` already reads `rawModule.name` from there. **To verify before implementing** (see Open Questions).
5. Layout stays a compact single-column list in the launcher's dark translucent style. No icons, no card grid.

## Tech Stack

- Rust (Tauri shell, `src-tauri/`): `distroapi.rs` (`expand_modrinth`), `settingsmods.rs` (`level`, `view`), `ureq`, `serde_json`.
- Renderer: plain JS in `app/assets/js/scripts/settings.js`, template `app/settings.ejs`, styles `app/assets/css/launcher.css`, strings `app/assets/lang/en_US.toml`.
- Node 22 for lint only. No new dependencies.

## Commands

```
Install:  npm ci
Lint:     npm run lint
Build:    cd src-tauri && cargo build          # also renders app/*.ejs to web/
Test:     cd src-tauri && cargo test
Run:      cd src-tauri && cargo tauri dev      # needs @tauri-apps/cli
```

## Project Structure

```
src-tauri/src/distroapi.rs     expand_modrinth: fetch + cache categories per mod
src-tauri/src/settingsmods.rs  level(): emit the fps flag on each node
app/settings.ejs               mods tab markup
app/assets/js/scripts/settings.js  modsToHtml, toggle/confirm/sort logic
app/assets/css/launcher.css    Mods Tab section (~line 1205)
app/assets/lang/en_US.toml     [settings] and [js.settings.mods] strings
```

## Requirements

### R1. Carry the tag from Modrinth to the UI
- `expand_modrinth` fetches each Modrinth project's `categories` and stores them in `modrinth-cache.json` next to the artifact. One batched request (`/v2/projects?ids=[…]`) for all slugs that lack categories.
- Existing cache entries without categories are filled by that one batched call, not per mod.
- The categories are placed on the raw module so `settingsmods::level` can read them. `level` adds `"fps": true` to a node when `categories` contains `"optimization"`, else `false`.
- Any Modrinth failure for categories (offline, 429, bad JSON) must not fail distribution loading or launching. The mod is untagged and the error is not surfaced. Artifact resolution keeps its current error behaviour.

### R2. Badge and ordering
- Optional mods with `fps: true` show a "Boosts FPS" badge on the row.
- In Optional Mods, `fps` mods sort first, then the rest in their current order. Required mods and sub-mods are unchanged.

### R3. Protect on switch-off
- Turning an `fps` optional mod off by hand shows a confirm: "This mod improves FPS. Turn it off?" with Keep on / Turn off. Keep on leaves it enabled.
- "Disable all" in Optional Mods leaves `fps` mods on and does not prompt. "Enable all" is unchanged.
- The confirm uses the existing overlay (`setOverlayContent` / `setOverlayHandler` / `toggleOverlay`), not `window.confirm`.

### R4. Layout and look
- A three-button switch above the lists shows one group at a time: **Optional Mods** (default), **Required Mods**, **Drop-ins & Shaders**. Required mods are secondary to the optional ones.
- Rows are tighter (reduced padding), keeping the status dot, name, version, badge and toggle on one line.
- Each enable/disable count and bulk-button pair stays in its section header.
- Transitions: toggling a row changes status colour and badge state smoothly, and filter hide/show does not jump the list. All motion is disabled under `prefers-reduced-motion`.
- Keyboard: the switch, toggles, bulk buttons and the confirm are operable by keyboard with visible focus.
- Changed during build: full-width lists and pinned (sticky) search/headers were tried and dropped. They stretched too far and made scrolling laggy in the app. Width stays at the original 75%.

## Code Style

JS follows eslint (double quotes, semicolons, 2-space indent). Escape anything interpolated into HTML with the existing `esc()`. Rust mirrors the surrounding file: `R<T> = Result<T, String>`, `serde_json::Value`, short doc comments, `// ponytail:` for deliberate shortcuts.

```rust
// level(): add one field; no new struct.
let fps = m["rawModule"]["categories"].as_array()
    .is_some_and(|c| c.iter().any(|x| x == "optimization"));
let node = json!({ "id": id, /* … */ "fps": fps, "subs": subs });
```

## Testing Strategy

No renderer test suite exists, so the logic that matters lives in Rust where tests do.

- **Unit (Rust, `settingsmods.rs` tests):** `level()` sets `fps` from `categories`; a module with no `categories` gives `false`.
- **Unit (Rust, `distroapi.rs` `expand_tests`):** a cache entry with categories is used without network and surfaces on the module; a cache entry without categories triggers exactly one batched lookup (stubbed at the function level, same style as `modrinth_mod_uses_cache_without_network`); a failed categories fetch leaves the mod untagged and `expand_modrinth` still returns `Ok`.
- Parity with the old Node launcher is not a goal. Run the tests for the code touched here: `cargo test --lib`.
- **Manual, in the running app:** badge, ordering, confirm, Disable all, pinned headers, reduced-motion, keyboard, and an offline launch with an empty cache.
- `npm run lint` clean.

## Boundaries

- **Always:** escape interpolated HTML with `esc()`; keep tags optional (missing data = today's behaviour); run `npm run lint` and `cargo test --lib` before committing; commit without a Claude trailer.
- **Ask first:** adding a dependency; changing the saved-config shape or `distribution.json`; changing the `rl.mods.view` return shape beyond one added `fps` field.
- **Never:** make tag fetching able to break distribution load or game launch; let the renderer call Modrinth; hand-maintain a list of FPS mods in `distribution.json`; edit `web/` (generated).

## Success Criteria

1. A mod whose Modrinth `categories` include `optimization` renders the "Boosts FPS" badge; others do not.
2. Optional Mods lists `fps` mods before the others; required mods and sub-mod order are unchanged.
3. Switching an `fps` mod off prompts; Keep on leaves it checked and the saved config unchanged; Turn off disables it.
4. "Disable all" leaves every `fps` mod enabled and shows no prompt; the count reads correctly afterwards.
5. First load after this change makes at most one extra Modrinth request; later loads make none (served from `modrinth-cache.json`).
6. With no network and an old cache, the Mods tab loads, all mods are untagged, and nothing errors.
7. The Mods tab opens on Optional Mods, and the switch shows only the selected group's sections. Scrolling a 90-mod list is not laggy.
8. Under `prefers-reduced-motion`, no transition animates.
9. `npm run lint` and `cargo test --lib` pass.

## Out of Scope (Deferred)

- Low-spec mode button (explicitly declined).
- Full-width lists and pinned search/headers (tried in V1, dropped: stretched and laggy).
- Icons and card grid (chose the compact list).
- Per-mod FPS cost numbers or "heavy mod" marking (Modrinth has no such data).
- Saved presets, drop-in mod tags, shaderpack changes.
- Showing Modrinth descriptions on rows (available, not requested).

## Open Questions

1. Does `distribution::build` preserve an added `categories` field on the module at `rawModule`? If not, `categories` needs a different carrier (e.g. passed through the artifact object). Check first; it decides where R1 writes the data.
2. Confirm placement of the "Boosts FPS" badge: next to the version, or at the right before the toggle?
