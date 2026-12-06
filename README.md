# Rainbow Things for OpenIDEA

Rainbow brackets, indents and variables for OpenIDEA, in one WASM plugin.
Inspired by the IntelliJ plugins [Rainbow Brackets](https://plugins.jetbrains.com/plugin/10080-rainbow-brackets/), [Indent Rainbow](https://plugins.jetbrains.com/plugin/13308-indent-rainbow) and [Rainbow Variable](https://plugins.jetbrains.com/plugin/17748-rainbow-variable).

## Features

| Area | What you get |
|---|---|
| Brackets | `()` `[]` `{}` and generic `<>` colored by depth (5 distinct levels by default as in Rainbow Brackets, up to 32); strings, comments and `a<b` comparisons skipped; unmatched brackets flagged; per-kind palettes; skip first level |
| Lambdas | `=>` / `->`, Rust `\|a\|` closures, Ruby blocks `\|x\|` and `->(x)`, `fn` / `fun` / `func` / `function` literals colored at their depth (auto per language: JS/TS, Kotlin, Java, Rust, Go, PHP, Ruby; C/C++ `->` left alone) |
| Indents | Rainbow blocks or one-column guides, wrong-indent highlight, current indent guide, ignore-line prefixes |
| Variables | Stable per-name colors; names used close together never share a color; doc-comment parameters match their variable (JSDoc, Javadoc, KDoc, PHPDoc, YARD, Doxygen, Rust `` * `name` ``); never keyword / function / string hues; optional background tints on every variable or only on the one under the caret |
| Caret | Matching pair, current scope highlight / border lines / dim-outside (for both brackets and paired HTML/XML/JSX tags), independent per-file scope toggle commands, optional clear-on-edit (`scopeClearOnEdit`) |
| Blocks | `{}` block fill and border lines in the depth color, for the block around the caret or every block |
| Tags | HTML / XML / JSX tag names colored by depth |
| Presets | `reference` (default: matches Rainbow Brackets + Indent Rainbow + Rainbow Variable defaults), `comfort`, `comfort-light`, `night`, `minimal`, `focus`, `intellij`, `ocean`, `forest`, `nord`, `dracula`, `catppuccin`, `gruvbox`, `solarized-light`, `colorblind`, `vivid` |
| Huge files | 2,000,000 lines (33 MB) open in about 55 ms; indexing runs in budgeted pieces |

Every option is in **Settings › Rainbow Things** (including **Reset to Defaults** on the **Overview** page). The **Preview** page opens a sample file in the chosen language that recolors as you change settings (needs the optional `project.write` permission).

### Block and variable background settings

| Setting | Values (default) | What it does |
|---|---|---|
| `variablesBackgroundMode` | `none` \| `selected` \| `all` (`none`) | `selected`: text colors stay, and every occurrence of the variable under the caret gets a background tint (follows the caret; at most 2,000 occurrences nearest the caret). `all`: every variable gets a background tint instead of a text color. The old `variablesBackground` switch still means `all` while this is `none`. |
| `blockFill` | `none` \| `current` \| `all` (`none`) | Tints the inside of `{}` blocks in the block's depth color. `current`: the innermost `{}` block around the caret. `all`: every block paints only its own region (its inside minus nested blocks), so nested fills never stack into an opaque color. Fills are drawn line by line from each line's text start to its end: indentation keeps only its indent tint, blank lines stay plain, and fills go around other backgrounds (variable, tag and bracket tints, the selected variable for `current`), so text never sits under two tints. The scope highlight is drawn the same way and wins over the `current` block fill. With `all`, the fill is static, so the selected variable's tint (`variablesBackgroundMode: selected`), the scope highlight and the current indent guide still sit on top of it. |
| `blockFillOpacity` | 1-20 (6) | Opacity of block fills. |
| `blockBorder` | `none` \| `current` \| `all` (`none`) | Border lines on `{}` blocks in the depth color, drawn like the scope border: a bar down the block's column on its inner lines. `current` also underlines the braces; `all` draws bars only. A bar cell replaces the indent tint under it, so indent levels get no darker strip. |
| `blockBorderOpacity` | 5-100 (35) | Opacity of block border lines. |
- `blockSkipTopLevel`: skip fill and border on top-level blocks (leftmost column keeps indent colors).

Block regions are computed once per scan. `current` modes live in the caret decoration set, so a caret move never republishes the static set. In long files the `all` modes follow the same window around the caret as other backgrounds, within the host's 10,000-item limit. In a huge file only blocks with a brace inside the scanned window are drawn.

Commands: *Refresh Current File*, *Refresh All Editors*, *Open Preview*, *Highlight Current Scope*, *Dim Outside Current Scope*, *Clear Scope Highlight*, *List Palettes*, *Reset to Defaults*.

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
