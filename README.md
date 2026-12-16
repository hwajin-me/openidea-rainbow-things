# Rainbow Things

Rainbow brackets, indents, variables, lambdas, and scope highlight for OpenIDEA.

Inspired by [Rainbow Brackets](https://plugins.jetbrains.com/plugin/10080-rainbow-brackets/), [Indent Rainbow](https://plugins.jetbrains.com/plugin/13308-indent-rainbow), and [Rainbow Variable](https://plugins.jetbrains.com/plugin/17748-rainbow-variable).

## Features

- **Brackets & Lambdas**: `()`, `[]`, `{}`, generic `<>`, arrows (`=>`, `->`), closure pipes (`|x|`), and anonymous function keywords colored by depth. Optional backgrounds (none / caret pair / all); Python gets bracket tints automatically.
- **Indents**: Rainbow blocks or 1-column guides, current indent guide, wrong-indent highlight, ignore-line prefixes.
- **Variables**: Stable per-name colors with neighbor separation, doc-comment parameter matching, optional selected/all background tints.
- **Scope & Blocks** — Highlight, frame or dim around the current block, bracket pair or paired tag. Enable **Frame current scope** under **Caret & scope**. The frame uses row tints and end labels, so tabs and inlay hints can affect alignment.
- **Random colors** — Choose `generated` for a palette and `random` for its hue. Change **Random palette seed** to reshuffle colors. They stay stable across edits and restarts.
- **Tags**: Optional HTML/XML/JSX tag name coloring.
- **Presets**: `reference` (default), `comfort`, `comfort-light`, `night`, `minimal`, `focus`, `intellij`, `ocean`, `forest`, `nord`, `dracula`, `catppuccin`, `gruvbox`, `solarized-light`, `colorblind`, `vivid`.
- **Large files**: Windowed incremental indexing for files over 4 MB.

## Settings & Commands

Configure in **Settings › Rainbow Things** (includes **Reset to Defaults** on Overview and **Preview**, which uses optional `project.write` to write a sample under `.openidea/`).

Commands: *Refresh Current File*, *Refresh All Editors*, *Open Preview*, *Highlight Current Scope*, *Dim Outside Current Scope*, *Clear Scope Highlight*, *List Palettes*, *Reset to Defaults*.

## Build

```sh
rustup target add wasm32-wasip2
git config core.hooksPath .githooks   # test hooks (pre-commit, pre-push)
cargo test --profile checked
cargo build --release --target wasm32-wasip2
cp target/wasm32-wasip2/release/openidea_plugin_hwajin_rainbow_things.wasm dist/plugin.wasm
```

[Release notes](CHANGELOG.md) · [MIT license](LICENSE) · [OpenIDEA SDK notice and Apache 2.0 license](NOTICE)
