# Agent instructions

Rust WASM plugin (`wasm32-wasip2`) for OpenIDEA: rainbow brackets, indents, variables, lambdas.

## Layout
- `src/lib.rs`: plugin entry, events, scanning, marks, commands.
- `src/settings.rs`: `Settings::load`, setting helpers (`s_bool`/`s_num`/`s_str`), per-language `kinds_for`.
- `src/scanner.rs`: lexer, bracket/arrow/lambda scan (`scan_brackets_range`), indents, words.
- `src/render.rs`: styled decorations (static items, caret/scope/indent items).
- `src/words.rs`: variable coloring (neighbor graph coloring), arrow colors.
- `src/huge.rs`: windowed index for files over 4 MB; per-call budget.
- `src/palette.rs`, `src/presets.rs`, `src/preview.rs`: palettes, presets, preview samples.
- `src/tests.rs`: tests, including the ignored `bench_two_million_lines`.
- `settings.schema.json` (main page) and `settings-preview.schema.json` (Preview page), declared as pages in `plugin.toml`.

## Rules
- Every setting read in code must exist in `settings.schema.json` with the same default.
- Host limits: 5e9 fuel per call, 256 MiB memory, `on-schedule` minimum 60 s. Never do whole-file work per event for huge files; respect `INDEX_BUDGET`.
- `contributes.settings` takes either `schema` or `pages`, never both: a bad manifest stops the plugin from loading.
- Do not call the tasks API from event handlers (it hangs the plugin).
- Keep `plugin.toml` and `Cargo.toml` versions equal; add a CHANGELOG entry.

## Checks
```sh
export PATH="$HOME/.cargo/bin:$PATH"   # rustup toolchain, not Homebrew
cargo test --release
cargo build --release --target wasm32-wasip2   # no warnings
cargo test --release bench_two_million_lines -- --ignored --nocapture   # keep open+scan+render < ~80 ms
```

## Release
Bump versions, update CHANGELOG, push, then push a `vX.Y.Z` tag: `.github/workflows/release.yml` builds and publishes the archive.
