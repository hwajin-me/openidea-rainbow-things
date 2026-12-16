# Changelog

## 0.15.0

- Packaging revision 1 includes the MIT license and the OpenIDEA SDK attribution and Apache 2.0 license in both archives.
- Add an optional frame around the current scope and a seed for repeatable random colors. Fix monochrome brightness and indent palette depth.
- Reduce flicker on first open by skipping redundant decoration updates.
- Fix missing colors during horizontal scrolling and incorrect line counts after vertical tabs. Limit scanning on very long lines and skip line indexing for disabled files.

## 0.14.9

- Release: the `.oiplugin` package is signed in the release workflow and attached to the GitHub release.

## 0.14.8

- Files are colored the moment they open: the first lines in view get bracket, arrow and variable colors before the editor asks for them.
- Fix: opening a file (notably XML) no longer blinks.
- Small and mid-sized files are decorated whole at once; only large files follow the caret.
- Fix: all decoration sets together stay within the host's 10,000 items per file.

## 0.14.7

- Republish of the 0.14.6 review fixes under a new version, so installed 0.14.6 copies update. No code changes from the final 0.14.6 package.

## 0.14.6

- Fix: the static and caret sets together could pass the host's 10,000 items per file and be refused; the caret set now has up to 2,000 and the static set the rest. Current-indent guides reach 500 lines from the caret.
- Fix: a caret move before a file's open event (reactivated plugin) left the file unscanned.
- Fix: after *Reset to Defaults*, a setting could not go back to its pre-reset value.
- Fix: `project-closed` is subscribed, so closing a project drops its files' state.
- Fix: the stale-state guard no longer drops every open file when the host's editor list fails.
- Fix: *Refresh* re-reads settings and republishes even when nothing changed.
- Fix: scope commands rescan the file, so they skip comments in already-open files and find tag scopes in huge files.
- Fix: dense 601–1,200-line files now decorate lines past the first window as the caret moves.
- Fix: doc-comment parameters are no longer cut out of scope/block fills when their tint is off.
- Fix: Windows paths for file close, project close and extensions.
- Fix: huge files pair `}` below a window with the right `{` above it when a guessed `<` was dropped, and color those blocks at their real depth.
- Fix: huge-file mark requests with several ranges rebuild the window for all of them.
- `on-schedule:60` activation, so huge files keep indexing while the editor is idle.
- Fuzz test through the public entry points (`fuzz_public_entry`, ignored).
- Fix: *Highlight Current Scope* (and scope highlight) panicked or asked for a ~4 GiB padding string when a line in the scope was longer than 400 UTF-16 columns; such lines now get no padding. Regression tests for long ASCII and non-BMP lines.
- Tests run with integer overflow checks (`cargo test --profile checked`), locally and in CI.
- Git hooks in `.githooks` (`git config core.hooksPath .githooks`): tests before commits; versions, CHANGELOG, tag and a warning-free wasm build before pushes.

- Plugin icon (`assets/icon.svg`): nested rainbow `{ ( [ ] ) }` brackets, shown in the marketplace and plugin list.
- Release packages include `assets/`.

## 0.14.5

- Memory: an open file's state takes ~40% less (about 5.8 MB instead of 9.5 MB per 1 MB of source): brackets are 40 bytes instead of 56, vectors kept between scans give back spare capacity, the line table is sized from the real line count, and the selected-variable index no longer copies every word's color.
- Memory leak guard: a missed or ambiguous `file-closed` event no longer keeps a closed file's state for the session; past 8 extra states, opening a file drops every state the host has no editor for.
- README lists the current scope, background and Python behavior.

## 0.14.4

- Removed **Block border** (`blockBorder`, `blockBorderOpacity`): it drew one-column bars, not border lines, which the editor cannot draw.
- Python (`.py`, `.pyi`, `.pyw`) brackets and arrows get a background tint automatically (`bracketTintOpacity`): Python's highlighting paints over plugin text colors, so with no background they showed no rainbow at all. Variables there keep no background unless chosen.
- Removed dead code left by the 0.14.0 background options (fallback tints for unmarked files and per-extension tint lists); descriptions of `indentCurrentStyle` and `variablesDocTint` now say when they apply.

## 0.14.3

- Removed the scope **Border** option (`scopeBorder`, `scopeBorderStrength`) and the 0.14.2 test setting `scopeBorderStyle`: editor decorations have no border or outline style (the style tried in the editor painted only a background over the text), so a 1px border cannot be drawn. Highlight, Indent and Restrain remain.

## 0.14.2 (local test build)

- Test: `scopeBorderStyle` (Border style) applies an editor decoration style (search, highlight, info, warning, error, added, modified, removed, typo, weak, underline; `-rows` for one per row) over the block instead of the left bar, to find a style the editor draws as a 1px box. `bar` keeps the 0.14.1 left bar.

## 0.14.1

- Scope **Border** is a one-cell bar down column 0 on every row of the block (a `▎` glyph on blank rows) with the `{` `}` pair tinted. The solid `{`/`}` rows, padding and underlines are gone: editor decorations have no box or line style, and text labels shift with inlay hints, so a full frame could not stay straight.

## 0.14.0

- Scope highlight now covers the code block around the caret/selection: new `scopeTarget` select: `block` (default) or `bracket` (innermost pair, the old behaviour).
- Scope highlight is checkboxes instead of the `scopeStyle` select: **Highlight** (every row of the block tinted to one right edge), **Indent** (every row's whole indentation lit), **Restrain** (dim outside). Any combination works; all off by default.
- `scopeTarget: block` only takes a `{ }` block spanning lines: nothing inside a call's `( )` alone, a one-line `{ … }`, or where there is no block.
- No block highlight while the caret (or selection start) is in a comment.
- Performance (CPU): an edit of a 32k-line file re-renders in ~10.5 ms instead of ~16 ms; a 3 MB TSX edit rescan ~53 ms instead of ~105 ms (native). Release builds use `opt-level = 3` instead of `"s"` (wasm 541 → 591 KB); comment spans are found a 64-bit word at a time; the selected-variable index walks the words once and groups them with a counting sort; indent-unit detection no longer reads whole lines and stops after 10,000 lines.
- Removed the redundant `scopeBackground` toggle.
- **No backgrounds by default.** `bracketBackgroundMode` (brackets and arrows) and `variablesBackgroundMode` both offer none (default) / selected (the caret pair or the caret's variable) / all. The caret pair keeps its underline without a background; doc-comment parameter tints show only with variables `all`.
- Removed `bracketBackgroundExtensions`, `fallbackBackgroundOpacity` and the old `variablesBackground` switch: only huge files (no syntax marks) still fall back to bracket tints.
- `indentCurrentStyle` select replaces `indentHighlightCurrent`: off / guide (one-column line, as before) / full (paints the whole indent of each line in the caret's block).

## 0.13.1

- Fixed brackets always drawn as background tints without text colors: `bracketBackgroundExtensions` defaulted to `*`, forcing tint mode in every file. Default is now `py,pyi,pyw`.

## 0.13.0

- **Upstream plugin defaults**: aligned defaults with Rainbow Brackets (`rainbow-brackets` Darcula palette, 5 depth levels, `tagNames: false`, on-demand scope), Indent Rainbow (`indent-rainbow-pastel` palette, `indentsReach: all`, 15% opacity, `#802020` error at 30%, ignore `//, *`), and Rainbow Variable (`variablesColorMode: palette`).
- **Reset to Defaults**: added `Rainbow Things: Reset to Defaults` command and action button on **Settings › Rainbow Things › Overview**.
- **Scope Highlight improvements** (inspired by `openidea-scope-highlight`):
  - Enclosing scope highlight/border/dim now supports paired HTML/XML/JSX tags (`<div> ... </div>`) and picks the innermost bracket or tag pair.
  - Scope toggle commands are now independent per file (split editors stay separate) and require `editorFocus`.
  - `restrain` (dim outside scope) marks the scope's opening and closing delimiters with `highlight`.
  - New `scopeClearOnEdit` setting to auto-clear command-toggled scope on document edits; improved cross-platform `DocumentChanged` path resolution.
- **Less noise on Markdown & ignore files**: `.gitignore` (and `.dockerignore`, `.npmignore`, `.eslintignore`, `.prettierignore`, `.hgignore`) are skipped; Markdown/plain-text files skip rainbow variables, arrows, unmatched-bracket errors, broken-indent errors and forced bracket tints while keeping clean matched brackets and indents.
- **Fixes**: fixed `variablesPalette: "generated"` fallback, fixed duplicate colors when `palette: "generated"` with `colors > 12`, extended per-kind palettes to `colors`, added missing `"okabe-ito"` to bracket palette schema enums, fixed `intellij` preset `variablesColorMode`, enabled tag names in huge-file windows, fixed `caret_holes` with forced tints, and fixed scope commands when `scopeStyle` is `none`.
- **Performance**: SWAR 8-byte newline indexing in `Huge::with_lines`, `const KEEP` specialization + lazy cursor advancement in `scan_brackets_from`, ASCII fast path in `Cursor::at`, single-pass `scan_indents_from` and `line_metrics` (~10–17% faster across 2M-line, huge-file reindex and 3 MB benchmarks).

## 0.12.35

- Settings: descriptions that were cut at the first period are whole again (Skip first-level brackets, Fallback bracket background, Custom colors, Indent style, Variable color mode, Variable backgrounds, Arrow tokens), and settings without a description now have one (tag name extensions, scope and block strengths, generated luminosity). Enum values and units are explained in the text.

## 0.12.34

- Fixed a hang on a long line with a non-ASCII character (a minified file with a `©`): every word's column was counted from the line start again. Columns now count on from the previous word.
- Fixed slow scans of text with many unclosed brackets: a bracket's per-kind depth walked the whole open stack; it is now a counter.
- C#: verbatim strings (`@"C:\dir\"`, `$@"..."`, `""` inside) no longer swallow the code after them; raw `"""` strings span lines, ordinary strings end at their line.
- Tag names: an opening tag without an end tag (`<li>`, `<p>`, or a generic such as `ref<number>(0)` in a Vue or TSX script) no longer pushes every later tag one level deeper.
- Indent guides (`selected`/`related`) are drawn on the lines around the caret, so a caret deep in a block longer than 2,000 lines keeps its guide; enclosing blocks are found without a search back through the brackets.
- Fewer host calls: the caret is asked for only while unknown (not on every event batch), and settings read several times per load are read once.

## 0.12.33

- Settings split into seven pages (Overview, Colors, Brackets, Caret & scope, Indents, Variables, Tags & advanced) with short groups, short titles and one-line descriptions; the main switches are on Overview.

## 0.12.32

- The rainbow no longer appears only around the caret: with `selected`/`related`, every indentation keeps its faint rainbow tint and the caret's blocks are drawn stronger on top. New `indentBaseTint` (on); turn it off for caret-only color.

## 0.12.31

- `indentGuideFade` is off by default: in `related` mode every enclosing block shows at the same strength.

## 0.12.30

- `indentGuideOpacity` default 14 → 20.
- New `indentGuideColor`: `bracket` (the block's bracket color, default) | `indent` (the indent palette's level color).
- New `indentGuideFade` (on): in `related` mode each enclosing block is a quarter fainter, down to half.

## 0.12.29

- `selected`/`related` indents fill the whole indentation level of each block (the host paints cells, not thin lines, so a one-cell guide looked like a half-painted indent); `indentGuideOpacity` default 14.
- No scope border bar on top of those fills (it made a darker cell at the left of each level).

## 0.12.28

- Indents follow the caret by default, like Rainbow Brackets' indent guides: new `indentsReach` = `selected` (one thin guide in the bracket's color down the caret's block, default) | `related` (guides for every enclosing block) | `all` (the former tint on every line); `indentGuideOpacity` (55).
- Bracket colors count depth per bracket kind (`bracketDepthPerKind`, on), as Rainbow Brackets does, so neighboring brackets no longer share near-identical colors.
- Palettes with near-duplicate colors spread out (`ocean`, `forest`, `night`, `soft`, `soft-variables`, `variables`, `monochrome`); `classic` reordered so cyan and blue are not adjacent.
- `reference` preset: no darker strip at the left of each indent (fainter scope border, no outer borders, fainter current-indent guide).

## 0.12.27

- Back to the look of Rainbow Brackets + Indent Rainbow by default:
  - new default preset `reference`: rainbow-brackets / indent-rainbow palettes, faint indent tints (10%), scope shown as a border (no fill behind code), low tag tint;
  - lower defaults: `scopeOpacity` 10 → 6, `tagNameBackgroundOpacity` 30 → 15, `blockFillOpacity` 8 → 6 (max 20);
  - block fill/border and variable backgrounds stay opt-in (`none` by default).
- The former default is still available as preset `comfort`.

## 0.12.26

- Block fills are drawn per line, from each line's text start to its end: no tint over indentation (the leftmost columns no longer take the inner block's color), blank lines skipped, one item per line clipped to the published window and counted toward the item limit.
- One background layer per cell: block fills go around variable/tag/bracket tints and doc parameters; border bars replace the indent tint under them (no darker strip at each indent level); blocks sharing a column (`{{`) draw one bar. In the caret set, the current block fill and the scope highlight go around the selected variable, the caret pair and each other (the scope wins), and the current indent guide and bars share a cell once.
- With `blockFill: all`, the selected variable, scope highlight and current indent guide (caret set) still draw on top of the static fill, so caret moves never republish the static set.

## 0.12.25

- New `blockSkipTopLevel` (default off): no block fill or border for top-level blocks, so the leftmost column keeps the plain indent colors.

## 0.12.24

- New settings:
  - `variablesBackgroundMode`: `none` / `selected` (all occurrences of the variable under the caret) / `all`. The old `variablesBackground: true` still means `all`.
  - `blockFill` (`none` / `current` / `all`, opacity `blockFillOpacity`): tint the inside of `{}` blocks in their depth color; nested blocks never stack (each owns its interior minus its children).
  - `blockBorder` (`none` / `current` / `all`, opacity `blockBorderOpacity`): border bars on `{}` blocks; `current` also underlines the braces.
  - Huge-file windows keep blocks that enclose the whole window, with their real `{` column.
- Variable coloring ~2x faster (one-pass word + doc-parameter scan over 64-byte blocks, name table instead of hashing, fewer neighbor checks); output unchanged (golden test).

## 0.12.23

- With every feature on (backgrounds, all angle brackets, indent tints, tags), a 3 MB TSX rescan uses ~29% less CPU:
  - tag scanning walks bytes with a cursor instead of building a `char` and position array per character;
  - `#rrggbbaa` tints are built without `format!` (once per indent block and background item);
  - indent detection works on bytes; tag-start lookup uses FxHash.
- New ignored benchmark `bench_all_features` (every feature enabled, normal and huge TSX).

## 0.12.22

- Lexer: 0 disagreements with tree-sitter on comments/strings across ~24k files (JS/TS/TSX/Ruby/Rust/C/Go/Java/Python/Kotlin):
  - JSX text: quotes, apostrophes and `//` in element text are plain text; `{...}` is code (`.js/.jsx/.mjs/.cjs/.tsx`, not `.ts`). Generics (`<T,>`, `<T extends U>`, `<T = X>`, `<t>(x)`) and comparisons stay code.
  - Ruby: `#{}` is code in heredocs, regexes and `%W %I %Q %r %()` literals; multi-line `/x` regexes.
- Very long lines (minified files) in windowed mode are colored in a byte span around the caret that follows it, instead of not at all.

## 0.12.21

- Lexer fixes found by a tree-sitter differential run over real repos (JS/TS/TSX/Ruby/Rust/C/Go/Java/Python):
  - `\` line continuation before CRLF; lone `\r` ends `//` comments; shebang lines are comments;
  - regex literals up to 64 KiB (minified JS) with a linear per-call scan; `>` before `/` (JSX text) is not a regex;
  - Ruby regex/percent literals (`%w[]`, `%r{}`), heredocs (`<<~SQL`, `<<-'EOS'`), multi-line `"` strings, backtick commands;
  - regex keywords must be whole words (`a_of / 2` divides); shell `$(( x << N ))` is not a heredoc; Ruby `'` stays single-line.
  - Code mode does one table lookup per byte (lexing ~25% faster).
- One document read per edit instead of two (the scan records the document's version).
- Item-dense files below 4 MB (almost all brackets, tiny words or 1-column indents) use the windowed mode: peak memory 241 MiB → 15 MiB on a 3 MB bracket file.

## 0.12.20

- Fix: a file that grows past `maxFileSize` no longer crashes the plugin through a stale scope.
- Fix: the current-indent guide follows the caret when bracket matching is off.
- Fix: a `|` inside a comment or string no longer leaves a Rust closure open (later closures were uncolored).
- Memory: huge-file reindex after a settings/language change frees the old text first; unmatched brackets (200k) and string-interpolation depth (64) are capped; tag search stops after 4 KB.
- Perf: open editors are fetched once per event batch; bracket background pass skipped at zero opacity.
- Extensions are taken from the file name only (`/a.d/README` has none).

## 0.12.19

- Refactor: publishing and syntax marks moved out of `lib.rs`; brackets, lexer and settings split into focused submodules. No behavior change.

## 0.12.18

- Refactor: event handling moved to `src/events.rs`; `huge` split into `huge/{mod,checkpoints,tests}.rs`. No behavior change.

## 0.12.17

- Indent guides: lines indented only with spaces compute their levels arithmetically (about 2.5x faster indent scan).

## 0.12.16
- Full rescans of normal files use ~13% less CPU:
  - word positions are tracked in the word scan itself (ASCII lines need no column counting);
  - doc-word and tag lookups skip hashing when there are none, and use FxHash otherwise;
  - the bracket scan only stops at `f` when anonymous functions are colored.
- New ignored profiling loop `profile_full_rescan_loop` and `real_file_marks` (`RAINBOW_FILE=<path>`).

## 0.12.15
- Variable coloring uses ~28% less CPU (a 3 MB file: ~60 → ~40 ms per full scan):
  - line/column positions are counted over whole slices instead of byte by byte;
  - name lookups use FxHash instead of SipHash;
  - neighbor pairs are recorded once through a bit matrix (up to 4,096 names), so lists are no longer re-sorted while scanning.
- New ignored profiling loop `profile_variables_loop`.

## 0.12.14
- Faster bracket scanning: bytes that cannot be brackets, arrows or closures are skipped through a lookup table (huge-file indexing ~240 → ~400 MB/s; the 2M-line benchmark uses ~30% less CPU).
- Comments and strings are marked 64 bytes at a time instead of byte by byte.
- New ignored benchmark `bench_index_throughput`.

## 0.12.13
- Huge and large files color 600 lines on each side of the caret (was 300). The host does not ask plugins for colors on files over about 5 MB and reports no scrolling, so this range follows the caret.
- When the range holds more than the host's 10,000 decorations per file, it is narrowed evenly around the caret instead of being cut off below some line.

## 0.12.12
- Huge files use less memory:
  - Line offsets are stored for every 16th line (0.5 MB instead of 8 MB for 2M lines); the lines between are found by a short forward search.
  - Bracket-stack checkpoints are delta-encoded against a key every 16 checkpoints, also when the depth cap drops a stack's bottom; the cap is 128 levels.
  - Lexer snapshots for incremental re-indexing are kept only at key checkpoints.
- A project-relative `file-closed` path that matches open files in several projects no longer drops all of them.

## 0.12.11
- Variables: neighbor lists are compacted as they grow, so a file repeating the same few names hundreds of thousands of times no longer builds a graph past the 256 MiB limit.
- Settings changes keep each file's caret and window: a huge file is not redrawn at the top.
- Huge files: the previous text is freed as soon as an edit's first change is found, instead of two full copies living through the re-index (which is ~9x faster than a fresh index for an edit near the end of a 2M-line file).
- JavaScript: `/` after `i++` / `i--` divides; the regex look-ahead is bounded (1 KiB), so minified one-line files lex in linear time.

## 0.12.10
- JSX/TSX: closing tags `</x>`, `{a}/{b}` text and `} />` no longer start regex literals that swallowed the rest of the line (every bracket after them was mismatched); a regex literal must close on its own line.
- Kotlin/Scala/Python: a triple-quoted string ending in extra quotes (`""""x""""`) closes at the last three.
- New ignored test `corpus_unmatched_brackets` (`RAINBOW_CORPUS=<dir>`) scans a real repository and reports mismatched brackets; tuwunel (1,975 files) now has none.

## 0.12.9
- Settings are read from the host at most every 2 s during scans (dozens of host calls each) instead of on every edit; settings-changed and scope commands still reload at once, and a settings change no longer drops the active scope highlight/restrain mode.
- Huge files: after an edit, line offsets before the first change are reused; only the rest of the text is searched for line breaks.

## 0.12.8
- Huge files: an edit re-indexes from the checkpoint before the first changed byte instead of from the top of the file (lexer state, bracket stacks and unmatched brackets before it are reused).
- Settings are shared instead of cloned on every caret move and syntax-mark request.
- Refactor: one `window_around` helper for the caret window.

## 0.12.7
- Memory: background `document-changed` events no longer create state for unopened files; `file-closed` (absolute or project-relative path) and `project-closed` drop file state and syntax-mark flags; settings changes and deactivation clear the mark set.
- Huge files: unclosed-bracket nesting is capped at 512 levels, so checkpoints no longer grow quadratically on files with many unclosed openers.
- Rescans release the previous text's buffers instead of keeping their capacity.

## 0.12.6
- Lexer: Rust raw strings and nested block comments (Rust, Kotlin, Swift, Scala, Haskell); triple-quoted strings (Python, Kotlin, Java, Swift, Scala, Dart); Go raw strings without escapes; JavaScript/TypeScript regex literals; `${}` / `#{}` interpolations colored as code (JS/TS, Kotlin, Ruby); C++ digit separators `1'000`; PHP `#[Attr]`; shell `$#` / `${#a}` are not comments.
- Comparisons `a<b` no longer shift later bracket depths.
- Variables: `x!!` / `x!.` / `x != y` are not macros; `a < b`, ternaries, slices and map literals no longer hide names as "types"; keywords are per language (Ruby `end`, Go `range`, C++ `auto`, ... ; `data`, `type`, `match` stay names where they are not keywords); `@param price Cost in $` keeps `price`.
- Huge files: lexing and indexing resume at byte limits within the per-call budget; caret lookups use binary search; no window rebuild on every caret move near the end of a file; ~8 MB less retained memory on a 2M-line file.
- Faster rendering with per-render color caches; comment and string runs are skipped in bulk.

## 0.12.5
- Ruby: block parameters `{ |x| }` / `do |x|` and stabby lambdas `->(x) {}` are rainbow; `=>` hash rockets are left alone; YARD `@param name [Type]`.
- C / C++: `->` member access is no longer taken for an arrow; Doxygen `\param`, `@param[in]`, `@tparam`.
- Rust: doc argument lists `` * `name` `` take the parameter's color.
- JavaScript checked on screen (arrows, `function` literals, JSDoc).
- Faster: indents allocate nothing per line (15 → 5 ms on 160k lines), variable coloring builds its neighbor graph without a hash set (53 → 43 ms), backgrounds are binary-searched per window.
- Fix: a far jump in a huge file before indexing caught up scanned indents from the last checkpoint instead of the window.
- Readability: `doc_params` and variable coloring split into small named helpers.

## 0.12.4
- Indent rainbow opacity is always adjustable: `indentOpacity` / `indentCurrentOpacity` 0 = from the preset, any other value wins (setting 25 or 70 used to be overridden by presets). New `indentErrorOpacity`.
- New presets: `ocean`, `forest`, `nord`, `dracula`, `catppuccin`, `gruvbox`, `solarized-light`, `colorblind` (new Okabe–Ito palette).
- Kotlin/Java lambdas: the body after `x ->` is colored (it was taken for a return type).
- Saturated colors get a lighter doc-parameter tint, so the comment text stays readable.

## 0.12.3
- Doc-comment parameters (`@param x`, `@param {T} x`, PHPDoc `Type $x`, KDoc `[x]`) take their variable's color.
- Variable colors keep away from the theme's keyword, function, string and number hues (`variablesAvoidColors`, `variablesAvoidHue`).
- Function names (calls and `fun`/`fn`/`def`/`function`/`func` declarations) are left to the editor by default.
- Doc-comment parameters get a stronger tint (`variablesDocTint`, 45%), since the comment color hides text colors.
- Fixes: `x !== y` / `x != y` no longer read as a macro `x!`; `php` in `<?php` is not a variable.
- Refactor: no source file over ~420 lines (`scanner/`, `tests/`, `commands.rs`, `state.rs`); zero clippy warnings.
- New ignored bench `bench_indents_and_variables`.

## 0.12.2
- Brackets and indents get 15 distinct depth colors by default (`colors` up to 32).
- Levels past the palette are derived from the palette's own tones (`generatorHue = palette`), so calm presets stay calm.
- The preview sample covers every setting: 15-deep nesting, brackets in strings and comments, a misaligned indent, an unmatched bracket, JSX tags.

## 0.12.1
- Shorter README, AGENTS.md, CI and tag-driven release workflows.

## 0.12.0
- Lambdas and anonymous functions per language; arrows take their lambda brace's color.
- Nearby variables never share a color (graph coloring, widest hue gap).
- Enclosing-scope border lines, current indent guide.
- Settings pages with a Preview page; scope highlight / dim / clear commands.
- Rainbow Brackets parity: its dark/light palettes, generator fills colors past the palette, comparisons are not generics, language names in `disabledExtensions`.
- Code split into `settings`, `words`, `huge`, `render`, `tests` modules.

## 0.11.9
- Huge files index at most 15 MB per call; the caret is taken from the focused editor.

## 0.11.8
- Eye-comfort presets, IntelliJ parity options, huge-file mode for 2M-line files.
