# Implementation Plan: Mods tab for low-FPS players

Source spec: SPEC-mods-page.md (approved)

## Overview
Carry Modrinth `optimization` tags from Rust to the Mods tab, badge and protect those mods, and
make the page denser, full width, pinned and smoother. No new dependencies, no config-shape change.

## Findings (spec Open Question 1 resolved)
- `distribution::build_module` stores `rawModule = raw.clone()` (distribution.rs:246), so a
  `categories` field added to the raw module in `expand_modrinth` is readable in
  `settingsmods::level` as `m["rawModule"]["categories"]`. No other carrier needed.
- `expand_modrinth` today only sets `m["artifact"]`; cache entries are keyed by module id and hold
  the artifact. Tags are per project, so they go under a separate cache key, not inside the artifact.
- `settingsmods::view` is the one place that returns the tree, so fps-first ordering is done there
  (stable sort on required, then fps) and stays unit-testable. Sub-mod order is untouched.
- The confirm reuses `setOverlayContent(title, desc, acknowledge, dismiss)` / `setOverlayHandler`.

## Architecture Decisions
- Tags are read in Rust only; the renderer never calls Modrinth (spec boundary).
- Cache key `"project:<slug>"` -> `{"categories": [...]}` in `modrinth-cache.json`. Existing artifact
  entries are untouched, so old caches keep working and only gain tag entries.
- One batched `GET /v2/projects?ids=[...]` for all slugs with no tag entry. A failed fetch writes
  nothing (retried next load) and never fails `expand_modrinth`.
- The `fps` flag is a boolean added to each node; the renderer puts it on the toggle as `data-fps`.
- Bulk "Disable all" and the confirm both key off `data-fps`.

## Task List
### Phase 1: Data (Rust)
- [x] Task 1: Fetch and cache Modrinth categories
- [x] Task 2: Emit `fps` and order optimization mods first
### Checkpoint: Data
- [x] `cargo test --lib` passes

### Phase 2: Behaviour (renderer)
- [x] Task 3: Badge, confirm on switch-off, Disable all skips fps mods
### Checkpoint: Behaviour
- [x] `npm run lint`, `cargo build`; manual run shows badge/order/confirm/bulk

### Phase 3: Layout and look
- [x] Task 4: Tighter rows and Optional/Required/Drop-ins switch (full width and sticky dropped)
- [ ] Task 5: Transitions and reduced-motion
### Checkpoint: Complete
- [ ] All spec success criteria met; manual pass incl. offline launch with old cache

## Risks and Mitigations
| Risk | Impact | Mitigation |
|------|--------|------------|
| Offline launch now makes an extra request for tags; `fetch_json` has a 30s timeout | High | Tag fetch uses a short timeout (about 5s) and runs only when a slug lacks a tag entry; failure is swallowed |
| Repeated failed tag fetch on every load | Med | Accepted: only when tags are missing, short timeout; revisit with negative caching if it shows up |
| Sticky headers misbehave inside the settings scroller (fixed top bar, `settingsTabScrollListener`) | Med | Task 4 checks the real scroll container and top offset in the running app before finishing |
| Modrinth rate limit (429) | Low | One batched request; failure is non-fatal |
| `ids` query too long for 95 slugs | Low | About 95 short slugs fits well under URL limits; chunk at 50 if the test shows otherwise |
| Disable-all state vs confirm interplay (count, status colour) | Low | Bulk path skips fps boxes entirely and reuses `onchange`; covered by manual check |

## Open Questions
- Badge placement (spec Q2). Plan assumes next to the version; trivial to move.
