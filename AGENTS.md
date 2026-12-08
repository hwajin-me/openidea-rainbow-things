# Agent instructions

Rust WASM plugin (`wasm32-wasip2`) for OpenIDEA: rainbow brackets, indents, variables, lambdas.

## Layout
- `src/lib.rs`: plugin entry, settings cache, file bookkeeping.
- `src/publish.rs`: publishing styled decorations; `src/marks.rs`: syntax marks for host requests.
- `src/events.rs`: event handling (caret, document, file/project lifecycle) and background indexing.
- `src/commands.rs`: command dispatch, previews and scope toggles.
- `src/state.rs`: per-file state, scanning and huge-file window construction.
- `src/settings.rs`: `Settings::load`, per-language `kinds_for`; `settings/read.rs` holds the setting helpers (`s_bool`/`s_num`/`s_str`), `settings/languages.rs` the extensions.
- `src/scanner/`: `mod.rs` holds language rules, bitsets, cursor and lexer; `brackets.rs` scans brackets/arrows/lambdas; `brackets/context.rs` (arrow/anon-function byte checks) and `brackets/lookup.rs` (scope/bracket at caret); `lexer.rs` with `lexer/rules.rs` and `lexer/tests.rs`; `indents.rs`, `words.rs` (including doc parameters) and `tags.rs` scan their respective features. Public crate paths are re-exported by `mod.rs`.
- `src/render.rs`: styled decorations (static items, caret/scope/indent items).
- `src/blocks.rs`: `{}` block regions (disjoint fill segments, borders) for `blockFill`/`blockBorder`.
- `src/words.rs`: variable coloring (neighbor graph coloring), arrow colors.
- `src/huge/`: windowed index for files over 4 MB (`mod.rs`), delta-encoded checkpoints (`checkpoints.rs`), intra-line marks and caret byte spans for very long lines (`span.rs`), tests (`tests.rs`); per-call budget.
- `src/palette.rs`, `src/presets.rs`, `src/preview.rs`: palettes, presets, preview samples.
- `src/tests/`: shared `helpers.rs` and area files for brackets, lambdas, indents, variables, caret/scope, settings/presets and huge-file/bench tests. `mod.rs` includes area files to retain test names; both benchmarks remain ignored.
- `settings/*.schema.json` (one page per feature: overview, colors, brackets, caret, indents, variables, advanced) and `settings-preview.schema.json` (Preview page), declared as pages in `plugin.toml`.

## Rules
- Every setting read in code must exist in one `settings/*.schema.json` page with the same default.
- Host limits: 5e9 fuel per call, 256 MiB memory, `on-schedule` minimum 60 s. Never do whole-file work per event for huge files; respect `INDEX_BUDGET`.
- `contributes.settings` takes either `schema` or `pages`, never both: a bad manifest stops the plugin from loading.
- Do not call the tasks API from event handlers (it hangs the plugin).
- Keep `plugin.toml` and `Cargo.toml` versions equal; add a CHANGELOG entry.

## Checks
```sh
export PATH="$HOME/.cargo/bin:$PATH"   # rustup toolchain, not Homebrew
cargo test --profile checked   # release speed + overflow checks (CI uses this)
cargo build --release --target wasm32-wasip2   # no warnings
cargo test --release bench_two_million_lines -- --ignored --nocapture   # keep open+scan+render < ~80 ms
```

## Git hooks
Run `git config core.hooksPath .githooks` once per clone. `pre-commit` runs the tests when code changes; `pre-push` also checks versions, the CHANGELOG entry, tag/version agreement and a warning-free wasm build.

## Release
Bump versions, update CHANGELOG, push, then push a `vX.Y.Z` tag: `.github/workflows/release.yml` builds, signs and publishes the `.oiplugin`.
Then list it in the registry: `scripts/registry-pr.sh [X.Y.Z]` (after the Release workflow succeeds) adds the version (URL + SHA-256 of the released package) to `plugins/hwajin.rainbow-things.toml` in [l0ng-ai/openidea-plugins](https://github.com/l0ng-ai/openidea-plugins) through the `hwajin-me` fork, opens the PR and watches its `registry` check.
A release is done only when that check is green and the PR is merged (the marketplace updates within the hour). If the check fails on another plugin's entry, re-run it after upstream `main` is fixed; on our entry, fix the SHA/URL and re-run the script.
