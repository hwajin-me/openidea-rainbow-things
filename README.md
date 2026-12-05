# Rainbow Things for OpenIDEA

Rainbow brackets, indents and variables for OpenIDEA, in one WASM plugin.
Inspired by the IntelliJ plugins [Rainbow Brackets](https://plugins.jetbrains.com/plugin/10080-rainbow-brackets/), [Indent Rainbow](https://plugins.jetbrains.com/plugin/13308-indent-rainbow) and [Rainbow Variable](https://plugins.jetbrains.com/plugin/17748-rainbow-variable).

## Features

| Area | What you get |
|---|---|
| Brackets | `()` `[]` `{}` and generic `<>` colored by depth (15 distinct levels, up to 32); strings, comments and `a<b` comparisons skipped; unmatched brackets flagged; per-kind palettes; skip first level |
| Lambdas | `=>` / `->`, Rust `\|a\|` closures, Ruby blocks `\|x\|` and `->(x)`, `fn` / `fun` / `func` / `function` literals colored at their depth (auto per language: JS/TS, Kotlin, Java, Rust, Go, PHP, Ruby; C/C++ `->` left alone) |
| Indents | Rainbow blocks or one-column guides, wrong-indent highlight, current indent guide, ignore-line prefixes |
| Variables | Stable per-name colors; names used close together never share a color; doc-comment parameters match their variable (JSDoc, Javadoc, KDoc, PHPDoc, YARD, Doxygen, Rust `` * `name` ``); never keyword / function / string hues |
| Caret | Matching pair, current scope highlight / border lines / dim-outside, scope toggle commands |
| Tags | HTML / XML / JSX tag names colored by depth |
| Presets | `comfort` (default), `comfort-light`, `night`, `minimal`, `focus`, `intellij`, `ocean`, `forest`, `nord`, `dracula`, `catppuccin`, `gruvbox`, `solarized-light`, `colorblind`, `vivid` |
| Huge files | 2,000,000 lines (33 MB) open in about 55 ms; indexing runs in budgeted pieces |

Every option is in **Settings › Rainbow Things**. The **Preview** page opens a sample file in the chosen language that recolors as you change settings (needs the optional `project.write` permission).

Commands: *Refresh Current File*, *Refresh All Editors*, *Open Preview*, *Highlight Current Scope*, *Dim Outside Current Scope*, *Clear Scope Highlight*, *List Palettes*.

## Build

Needs the rustup toolchain (Homebrew `rustc` has no wasm std):

```sh
rustup target add wasm32-wasip2
cargo test --release
cargo build --release --target wasm32-wasip2
cp target/wasm32-wasip2/release/openidea_plugin_hwajin_rainbow_things.wasm dist/plugin.wasm
```

Install `plugin.toml`, `settings*.schema.json`, `README.md` and `dist/plugin.wasm` as one plugin folder, or use the archive from [Releases](https://github.com/hwajin-me/openidea-rainbow-things/releases). Pushing a `v*` tag builds and publishes a release.

## Known host limits

- Semantic highlighting (rust-analyzer, TypeScript) paints over plugin text colors, so brackets, arrows and variables also get a faint tint (`bracketTintOpacity`), and *Dim Outside Current Scope* has no visible effect there.
- Backgrounds cover only the text height of a line, so stacked tints show thin gaps.
- After a restart or idle reclaim, a huge file deep below the top colors on the first caret move.
- No mouse events reach plugins: bind the scope commands to keys instead of ⌘/⌥-click.

See [CHANGELOG.md](CHANGELOG.md) for history.
