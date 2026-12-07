# Notes for agents

TileRider ported from C# / MonoGame (`suilevap/rokets`) to Rust, Bevy 0.20
and Avian 2D. Read `README.md` (running, options) and `ARCHITECTURE.md`
(modules, conventions, what is not ported) first, and `docs/BACKLOG.md`
for agreed work not yet scheduled. The migration plan is in
the C# repository: `docs/plans/RUST_BEVY_MIGRATION.md`.

- **Port intent, not implementation.** Find the C# code a feature comes
  from, work out what it was for (its git history goes back to 2009 and
  says why), and build what is natural in Bevy. Name the C# origin in the
  module's doc comment.
- **The port is a starting point, not a museum.** The game will be
  improved and developed further, so do not carry the old engine's
  quirks over: no imitating C# bugs, XNA's sRGB sums, fake random tables,
  dead code or workarounds for its platforms. Keep what the player sees
  and feels (the look, timings, handling); where C# got there by a bug or
  a hack, get there the clean way and name the difference.
- The C# game is the reference: compare screenshots (`--screenshot`) and
  driving with it rather than copying its structure.
- **C# space is not ours**: it has y down and depth away from the
  camera. Translate positions, angles and rotations as `src/units.rs`
  describes (`from_cs`, `from_cs_rotation`), never by copying the signs.
- **Port every branch, or name it.** Porting intent is not a licence to
  drop details. Before writing, list every branch and condition of the
  C# methods being ported (each `if`, special case, early return,
  clamp, magic number); after writing, go through the list against the
  Rust code. Each item is either ported or named in the module's "Not
  ported" doc paragraph with the reason. Silent simplifications are how
  behaviour drifts (the magnet once lost `MoveCargo`'s guard that keeps
  a dragged box from shoving the car).
- **Every pull request lists its differences from C#** under
  "Differences from C#" (see `.github/pull_request_template.md`): what
  is left out, simplified or behaves otherwise, down to single
  conditions, and why. "None" only when that is checked. The reviewer
  checks the list, not their memory of the original.
- **One finished piece of work, one pull request.** A system that
  stands on its own (navigation, a weapon, a behaviour tree, a fix) gets
  its own pull request, small enough to review. Do not add the next
  piece to a pull request that is still open: once it is merged, start
  the next one. While it waits, the next piece may be prepared but stays
  uncommitted (agents limited to one branch cannot open a second
  pull request beside it).
- Keep `content/`, `map/grid`, `light/bake` and `car/drive` free of Bevy
  app code so they stay unit-testable.
- Content comes from the C# repository via `tools/import_content.py`; do
  not edit files under `assets/` by hand.
- **Tests live apart from the code they test**, never in the same file:
  - a test of public behaviour goes in `tests/` (an integration test);
  - a test that needs private items goes in its own file next to the
    module, `src/<module>/tests.rs` (or `src/<module>_tests.rs` for a
    single-file module), pulled in by one line in the module:
    `#[cfg(test)] mod tests;` (with `#[path = "<module>_tests.rs"]` where
    needed);
  - no `#[cfg(test)] mod tests { ... }` blocks inside a source file, and no
    test-only helpers in production code. Some existing modules still have
    inline tests; move them out when touching those modules.
- **Tests check behaviour, not pixels.** No binary test data (images,
  dumps, recordings) and no tests that only pin output to a saved copy:
  they break on every deliberate change and weigh down the repository.
  Compare with the C# game by hand (`examples/light_dump`, `--screenshot`)
  and put the numbers in the pull request instead.
- Documentation and code comments are in English.
- Toolchain: Rust 1.97.1 (`rust-toolchain.toml`). Run `cargo test` and
  `cargo clippy --all-targets` before committing.

## Web build and pull request previews

The game runs in the browser. `.github/workflows/pages.yml` builds it to
WebAssembly and publishes it to GitHub Pages from the `gh-pages` branch:
`main` at https://suilevap.github.io/rokets_rust/ and each pull request from
this repository at `https://suilevap.github.io/rokets_rust/pr/<number>/`
(built from the branch's own commit, about 10 minutes per push; removed
when the pull request closes). A push to the branch of an open pull request
builds its preview with the branch's own copy of the workflow (the
`pull_request_target` runs, which use `main`'s copy, have failed to start
since December 2026), so a change to `.github/workflows/pages.yml` or
`.github/scripts/` applies to that branch's previews at once. A preview
is built on the first push after the pull request is opened. The page's
bottom-right corner names the build it serves (`PR #<n> · <sha>`).

When a pull request changes anything a player could notice in the browser,
put the preview link in its description, pointed at what changed with URL
options (`map`, `start`, `drive`, e.g. `.../pr/42/?map=LetItSnowDay`), and
say what to try. Pull requests that only touch `**.md`, `docs/`, `tests/`,
`tools/` or `.claude/` build no preview; for other changes nobody needs to
play, add the `no-preview` label. Do not link a preview that does not exist.
