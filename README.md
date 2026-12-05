# OpenIDEA Rainbow things

> Just rainbow things..

This plugin was inspired by the following plugins used in JetBrains IntelliJ IDEA:
- https://plugins.jetbrains.com/plugin/13308-indent-rainbow
- https://plugins.jetbrains.com/plugin/10080-rainbow-brackets/
- https://plugins.jetbrains.com/plugin/17748-rainbow-variable

## Features

| Feature | What it does | Setting |
|---|---|---|
| Rainbow indent | Tints each indent level of leading whitespace (tab = one level, `indentWidth` spaces = one level) | `indents` |
| Rainbow brackets | Colors `()`, `[]`, `{}` and generic `<>` by nesting depth; skips strings and comments, ignores `<`/`>` in comparisons, `->`, `=>`, shifts | `brackets` |
| Rainbow variables | Gives every identifier a stable color hashed from its name, so the same name has the same color everywhere | `variables` |

Other settings: `palette` (`classic` / `pastel`), `colors` (1–12), `indentWidth` (1–16).
Command: **Rainbow Things: Refresh Current File**.

## Build

Requires the rustup toolchain (Homebrew `rustc` has no wasm std):

```sh
rustup target add wasm32-wasip2
cargo test
cargo build --release --target wasm32-wasip2
mkdir -p dist && cp target/wasm32-wasip2/release/openidea_plugin_hwajin_rainbow_things.wasm dist/plugin.wasm
```

Then install the folder (with `plugin.toml`, `settings.schema.json`, `dist/plugin.wasm`) in OpenIDEA.

## 0.12

- **Rainbow lambdas and anonymous functions** (`arrows`, `arrowTokens = auto`, `anonymousFunctions`), colored at their nesting depth:
  - JavaScript/TypeScript: `=>`, `function (…)`
  - Kotlin: `{ x -> … }`, `fun (…)`; Java: `x -> …`
  - Rust: closure pipes `|a, b|` and `||`, match-arm `=>`
  - Go: function literals `func (…)` (not top-level declarations)
  - PHP: `fn ($x) =>`, `function ($y)` (array `'k' => v` is left alone)
- **Nearby variables never share a color**: names used within `variablesNeighborLines` lines of each other are colored like a map (graph coloring), in both palette and distinct modes. Turn off with `variablesNeighborDistinct`.
- **Border lines**: with `scopeStyle = border`, up to four enclosing scopes get fainter guide lines (`scopeBorderOuter`, `scopeBorderOuterStrength`).
- **Current indent block**: the caret's indent level is drawn stronger through blank lines (`indentHighlightCurrent`, `indentCurrentOpacity`).

- **Settings preview**: Settings › Rainbow Things › Preview › *Open Preview* (or the command *Rainbow Things: Open Preview*) writes a sample in the chosen language (`previewLanguage`: TypeScript, Kotlin, Java, Rust, Go, PHP, Python, HTML) to `.openidea/rainbow-preview/` and opens it; pending settings are applied first and every later change recolors it at once. Needs the optional `project.write` permission.

- **Scope highlight commands** (Rainbow Brackets' ⌘-click / ⌥-click): *Highlight Current Scope* and *Dim Outside Current Scope* toggle over the configured `scopeStyle` (run again or *Clear Scope Highlight* to stop). OpenIDEA gives plugins no mouse events, so bind them to keys in Keymap instead.

- **Cross-checked with Rainbow Brackets' source**: `rainbow-brackets` / `rainbow-brackets-light` palettes (its Darcula and default schemes, ten levels; the light theme gets the matching light color), used by the `intellij` preset with 10 colors; more `colors` than a palette has are filled by the color generator instead of repeating; `<` comparisons (`i<n`, `a<b`) are no longer colored or flagged as unmatched; Kotlin `{ x -> }` and match arms color the arrow like their `{`; `disabledExtensions` accepts language names (kotlin, rust, …).

## Known host limits

- OpenIDEA's semantic highlighting (e.g. rust-analyzer) paints over plugin bracket text colors, so brackets also get a faint tint (`bracketTintOpacity`, 14–16% in the comfort presets). IntelliJ's Rainbow Brackets has no tint.
- After OpenIDEA starts or reclaims an idle plugin, the plugin learns the caret only from the next editor event (activation has no caret), so a huge file deep below the top is colored on the first caret move.
- *Dim Outside Current Scope* / `scopeStyle = restrain` dims text through a text color, which languages with the editor's own semantic highlighting (TypeScript, Rust, …) paint over, so it shows only where plugin text colors win; *Highlight Current Scope* works everywhere.
- Backgrounds cover each line's text height only, so stacked indent tints show thin gaps between lines.

## 0.10

- **Presets** (`preset`, default `comfort`): `comfort`, `comfort-light` and `night` are low-strain (muted palettes `soft`, `soft-variables`, `soft-light`, `night`; faint tints). Also `minimal`, `focus` (dims code outside the caret's block), `intellij` (Rainbow Brackets / Indent Rainbow / Rainbow Variable look), `vivid`, `none`. A setting changed by hand always wins over the preset.
- **Huge files** (millions of lines): files over 4 MB are lexed and indexed in pieces (stack checkpoints every 256 lines), and brackets, indents and variables are built only for the lines around the caret. A 2,000,000-line file opens in about 60 ms (native measurement) and stays under the host's 256 MiB memory and per-call CPU limits. `maxFileSize` now defaults to 50,000,000 characters. Each host call indexes at most 15 MB, so a jump (or a restored caret) near the end of a huge file never exceeds the per-call CPU budget: indents show at once, brackets and variables within a couple of caret moves. Measured in OpenIDEA: open to first paint of a 33.5 MB / 2,000,000-line file in 55 ms.
- IntelliJ parity: per-kind bracket palettes (`roundBracketsPalette`, `squareBracketsPalette`, `curlyBracketsPalette`, `angleBracketsPalette`), `bracketsSkipFirstLevel`, a color generator (`palette = "generated"`, `generatorHue`, `generatorLuminosity`), Indent Rainbow's `indentIgnoreLinesStartingWith` (default `*`), `bracketTintOpacity`.
- Eye-comfort tuning from screenshot reviews (ChatGPT and a design-review agent): `soft` palette `#c9b77e #b5a0cf #8cb6c9 #9cbd9c #cf9d87 #c69bad`, `indent-soft` indent tints, bracket tints lowered to 14–16% (the editor's semantic highlighting overrides bracket text colors, so a faint tint stays), `night` raised to >=4.5:1 contrast.
- The scanner works on bytes (one bit per byte for code/comment state) instead of per-char vectors.

## 0.5.0

- Bracket and identifier text colors come from a `syntax-decorations` provider (API 1.20, every language). Light themes get darker shades (`lightThemeDarken`).
- Indents and the caret's bracket pair use styled backgrounds. The pair is tinted by default (`caretMatchStyle = "tint"`, `caretMatchOpacity`); `inverse` is also available.
- Languages without syntax-mark requests get tinted bracket backgrounds (`fallbackBackgroundOpacity`).
- Python: the editor's semantic highlighting overrides bracket text colors, so `.py` brackets get rainbow backgrounds (`bracketBackgroundExtensions`).
- Caret pair: turn off the editor's own brace highlight (Settings → Editor → Code Editing → Highlight on Caret Movement → Matched brace), whose grey background is drawn over the plugin's tint.
- Indent width is detected per file (`indentWidthAuto`), so 2-space files are not flagged as indent errors.
- Variable text colors lose to the editor's semantic highlighting where it colors identifiers; use `variablesBackground` there.
- Scope background (`scopeBackground`, `scopeOpacity`): the block around the caret is tinted with its bracket pair's color.
- Variables use their own `variables` palette and skip type positions (`variablesSkipTypes`), so they never share a bracket or type color.
- Unchanged text is not rescanned and identical decorations are not republished, which removes repaint flicker while typing or moving the caret.
- `disabledExtensions` turns everything off for chosen file types.
- HTML/XML (and Vue, Svelte, JSX, XAML…) tag names are colored by nesting depth (`tagNames`, `tagNameExtensions`); the editor overrides their text color, so the depth color is shown as a tint (`tagNameBackgroundOpacity`).
- Indent levels are filled by default (`indentStyle = "block"`); `"line"` draws a one-column guide per level instead.
- No background is painted on open and removed a moment later (`fallbackBackgroundOpacity` now defaults to 0), which was the flicker when a file first loads.
- Requires OpenIDEA plugin API ^1.20.
