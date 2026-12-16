// Lexer regressions: literals and comments that used to swallow or leak
// brackets.

/// (bracket char, depth, has a partner) for every bracket found.
fn lexed_brackets(path: &str, text: &str) -> Vec<(char, usize, bool)> {
    let s = crate::scanner::scan(text, &Lang::for_path(path), Skip::default());
    crate::scanner::scan_brackets_range(&s, Kinds::default(), 0, text.len(), 0, &[], true)
        .brackets
        .iter()
        .filter(|b| b.ch != crate::scanner::NOT_A_BRACKET)
        .map(|b| (b.ch, b.depth as usize, b.partner.is_some()))
        .collect()
}

fn chars(path: &str, text: &str) -> String {
    lexed_brackets(path, text).iter().map(|b| b.0).collect()
}

fn all_paired(path: &str, text: &str) -> bool {
    lexed_brackets(path, text).iter().all(|b| b.2)
}

#[test]
fn shell_dollar_hash_is_not_a_comment() {
    let text = "if [ $# -eq 0 ]; then\n echo ${#a[@]} # note (x\nfi\n";
    assert_eq!(chars("a.sh", text), "[]{[]}");
    assert!(all_paired("a.sh", text));
}

#[test]
fn javascript_regex_literals_are_skipped() {
    let text = "x = /[(]/.test(s); f(a / 2, b);\nreturn /\\)/g;\n";
    assert_eq!(chars("a.js", text), "()()");
    assert!(all_paired("a.js", text));
}

#[test]
fn triple_quotes_close_at_the_end_of_a_quote_run() {
    assert!(all_paired("a.kt", "listOf(\"\"\"\"x\"\"\"\", f(y))\n"));
    assert_eq!(chars("a.kt", "listOf(\"\"\"\"x\"\"\"\", f(y))\n"), "(())");
}

#[test]
fn long_minified_line_lexes_in_linear_time() {
    // `(/` would start a regex; none closes on this 4 MB line.
    let text = "f(/ a, ".repeat(600_000);
    let t = std::time::Instant::now();
    let _ = scanner::scan(&text, &Lang::for_path("a.js"), Skip::default());
    assert!(t.elapsed() < std::time::Duration::from_secs(2), "{:?}", t.elapsed());
}

#[test]
fn jsx_tags_are_not_regex_literals() {
    let text = "function A({ c }: P) { return <Root className={cn(\"x\", c)} {...p} />; }\nfunction B() { return <p>{a}</p>; }\n";
    assert!(all_paired("a.tsx", text));
    assert!(all_paired("a.jsx", "const x = <div>{f(y)}</div>;\nconst z = a / b;\n"));
    assert!(all_paired("a.tsx", "const d = <p>({a.length}/{MAX} samples)</p>;\n"));
    assert_eq!(chars("a.js", "i++ / 2; f(a / b);\nj-- / 3; g(c);\n"), "()()");
    assert_eq!(chars("a.js", "v.replace(/</g, \"(\").replace(/>/g, \")\");\n"), "()()");
}

#[test]
fn rust_raw_strings_and_nested_comments() {
    assert_eq!(chars("a.rs", "let s = r#\"a \" ( b\"#; f(x);"), "()");
    assert_eq!(chars("a.rs", "let s = br\"(\"; g(y);"), "()");
    assert_eq!(chars("a.rs", "/* a /* b */ ( c */ f(x);"), "()");
    assert_eq!(chars("a.kt", "/* a /* b */ ( c */ f(x)"), "()");
}

#[test]
fn triple_quoted_strings_span_lines() {
    let py = "def f():\n    \"\"\"Summary.\n\n    x (int): the [value\n    \"\"\"\n    return f(1)\n";
    assert_eq!(chars("a.py", py), "()()");
    let kt = "val s = \"\"\"\n  ( [\n\"\"\"\nf(x)\n";
    assert_eq!(chars("a.kt", kt), "()");
}

#[test]
fn go_raw_strings_have_no_escapes() {
    assert_eq!(chars("a.go", "x := `C:\\`\nf(a)\n"), "()");
}

#[test]
fn interpolations_are_code() {
    assert_eq!(chars("a.js", "const s = `a ${fn(x)} b ${ g(`(`) }`; h(1)"), "{()}{()}()");
    assert_eq!(chars("a.kt", "val s = \"a ${fn(x)} ( b\"; g(1)"), "{()}()");
    assert_eq!(chars("a.rb", "s = \"a #{fn(x)} ( b\"; g(1)"), "{()}()");
    assert!(all_paired("a.js", "const s = `a ${fn(x)} b ${ g(`(`) }`; h(1)"));
}

#[test]
fn cpp_digit_separators_and_php_attributes() {
    assert_eq!(chars("a.cpp", "int a = 1'000'000; f(a); g(1'0);\nh(b);"), "()()()");
    assert_eq!(chars("a.cpp", "char c = '('; f(c);"), "()");
    assert_eq!(chars("a.php", "<?php\n#[Attr(1)]\n# comment (\nf($x);"), "[()]()");
}

#[test]
fn comparisons_do_not_shift_later_depths() {
    let depths = |path: &str, text: &str| lexed_brackets(path, text).iter().map(|b| (b.0, b.1)).collect::<Vec<_>>();
    assert_eq!(depths("a.go", "if x<y {\n f(i)\n}\ng(1)"), [('{', 0), ('(', 1), (')', 1), ('}', 0), ('(', 0), (')', 0)]);
    assert_eq!(depths("a.rs", "fn f() {\n  if a<b {\n    g(x);\n  }\n}"), [('(', 0), (')', 0), ('{', 0), ('{', 1), ('(', 2), (')', 2), ('}', 1), ('}', 0)]);
    assert_eq!(depths("a.js", "function f() {\n const r = a<b;\n foo(x);\n}"), [('(', 0), (')', 0), ('{', 0), ('(', 1), (')', 1), ('}', 0)]);
    // Real generics still pair.
    assert!(lexed_brackets("a.ts", "const m: Map<string, Array<{ a: number }>> = new Map();").iter().any(|b| b.0 == '<' && b.2));
    assert!(lexed_brackets("a.rs", "impl<T> Foo<T> { fn f(&self) {} }").iter().filter(|b| b.0 == '<').all(|b| b.2));
}

#[test]
fn bit_ranges_clear_exactly() {
    for (from, to) in [(0, 0), (0, 1), (3, 64), (63, 65), (5, 200), (64, 128), (100, 101), (0, 256)] {
        let mut b = scanner::Bits::ones(256);
        b.clear_for_test(from, to);
        for i in 0..256 {
            assert_eq!(b.get(i), !(from..to).contains(&i), "{from}..{to} at {i}");
        }
    }
}

#[test]
fn word_positions_count_utf16_columns() {
    let text = "let a = 1;\n  é b = \"😀 c\"; d\n😀 e /* 한 */ f\n\n가나 g h\nend";
    let s = scanner::scan(text, &Lang::for_path("a.rs"), Skip::default());
    let words = scanner::scan_words_range(&s, 0, text.len(), 0);
    assert!(!words.is_empty());
    for w in &words {
        let line = text.lines().nth(w.range.start.line as usize).unwrap();
        let byte = text.lines().take(w.range.start.line as usize).map(|l| l.len() + 1).sum::<usize>();
        let at = w.text.as_ptr() as usize - text.as_ptr() as usize - byte;
        let col: u32 = line[..at].chars().map(|c| c.len_utf16() as u32).sum();
        assert_eq!(w.range.start.character, col, "{:?}", w.text);
    }
}

#[test]
fn backslash_crlf_continues_a_string() {
    // The escape covers `\r\n` together, so the string runs on.
    assert_eq!(chars("a.js", "s = 'a\\\r\n(b';\r\nf(x);\r\n"), "()");
    assert_eq!(chars("a.c", "s = \"a\\\r\n(b\";\r\nf(x);\r\n"), "()");
}

#[test]
fn line_comments_end_at_a_lone_carriage_return() {
    assert_eq!(chars("a.js", "// note (\rf(x);\r"), "()");
}

#[test]
fn shebang_lines_are_comments() {
    assert_eq!(chars("a.ts", "#!/usr/bin/env node (\nf(x);\n"), "()");
    assert_eq!(chars("a.rs", "#![allow(x)]\nfn f() {}\n"), "[()](){}");
}

#[test]
fn long_regex_literals_and_jsx_text_slashes() {
    // Generated tables have regexes far longer than a few hundred bytes.
    let text = format!("d=/^(({})|on[A-Z].*)$/,f(x);\n", "abc|".repeat(400));
    assert_eq!(chars("a.js", &text), "()");
    assert_eq!(chars("a.js", "u=()=>/[(]/g;\n"), "()");
    // `>/` in JSX text divides nothing and starts no regex.
    assert!(all_paired("a.tsx", "const a = <p>/{n} (x)</p>;\nconst b = f(1);\n"));
}

#[test]
fn ruby_regex_percent_literals_and_heredocs() {
    assert_eq!(chars("a.rb", "x = s.match?(/[(]/) && t =~ /\\)/\nf(1)\n"), "()()");
    assert_eq!(chars("a.rb", "when /(a/, /b)/ then f(1)\n"), "()");
    assert_eq!(chars("a.rb", "assert_match /x(/, f(1)\n"), "()");
    assert_eq!(chars("a.rb", "y = a / b / c; f(1)\n"), "()");
    assert_eq!(chars("a.rb", "w = %w[a ( b] + %r{c{(}d} + %i(x [ y)\nf(1)\n"), "()");
    assert_eq!(chars("a.rb", "r = n % (m); f(1)\n"), "()()");
    let heredoc = "sql = <<~SQL.squish\n  SELECT (a\n  SQL\nf(1)\nx = <<-'EOS'\n )\n    EOS\ny << Z\ng(2)\n";
    assert_eq!(chars("a.rb", heredoc), "()()");
    assert_eq!(chars("a.rb", "q = \"a (\n b\"; f(1)\n"), "()");
    assert_eq!(chars("a.sh", "cat <<EOF\n( [\nEOF\nf() { :; }\ncat <<< \"(\"\n"), "(){}");
    // Shifts are not heredocs.
    assert_eq!(chars("a.sh", "x=$((a << b))\nf() { :; }\nb\n"), "(())(){}");
}

/// Differential check against tree-sitter. `TSDIFF_DUMP` names a JSON-lines
/// dump of `{"path", "hidden": [[s, e]..], "code": [[s, e]..]}` (comment and
/// literal ranges minus interpolations) made by an external harness; every
/// disagreeing run is written to `TSDIFF_REPORT` and counted per extension.
/// Runs of at most three bytes next to a range edge (prefixes such as `r#`,
/// `f`, `${`) and whitespace are not counted.
#[test]
#[ignore]
fn tree_sitter_differential() {
    let (Ok(dump), Ok(report)) = (std::env::var("TSDIFF_DUMP"), std::env::var("TSDIFF_REPORT")) else { return };
    let mut out = String::new();
    let mut totals: std::collections::BTreeMap<String, (usize, usize, usize, usize)> = Default::default();
    for line in std::fs::read_to_string(dump).unwrap().lines() {
        let v: serde_json::Value = serde_json::from_str(line).unwrap();
        let path = v["path"].as_str().unwrap();
        let Ok(text) = std::fs::read_to_string(path) else { continue };
        let bytes = text.as_bytes();
        // Ranges in tree pre-order (inner ones last): 0 hidden, 1 code,
        // 2 unknown (C preprocessor arguments tree-sitter leaves unparsed).
        let mut state = vec![1u8; text.len()];
        let mut edges = std::collections::HashSet::new();
        for op in v["ops"].as_array().unwrap() {
            let [s, e, k] = [0, 1, 2].map(|j| op[j].as_u64().unwrap() as usize);
            state[s..e].fill(k as u8);
            edges.extend([s, e]);
        }
        let want: Vec<bool> = state.iter().map(|&k| k == 1).collect();
        let got = scanner::scan(&text, &Lang::for_path(path), Skip::default());
        let differs = |i: usize| state[i] != 2 && want[i] != got.code.get(i);
        let ext = path.rsplit('.').next().unwrap().to_string();
        let t = totals.entry(ext.clone()).or_default();
        t.0 += 1;
        t.3 += text.len();
        let (mut bad, mut i) = (0, 0);
        while i < text.len() {
            if !differs(i) {
                i += 1;
                continue;
            }
            let start = i;
            while i < text.len() && differs(i) && want[i] == want[start] {
                i += 1;
            }
            let (mut s, mut e) = (start, i);
            while s < e && bytes[s].is_ascii_whitespace() {
                s += 1;
            }
            while e > s && bytes[e - 1].is_ascii_whitespace() {
                e -= 1;
            }
            let near = |p: usize| (p.saturating_sub(3)..=p + 3).any(|q| edges.contains(&q));
            let raw_prefix = bytes[s..e].iter().skip_while(|b| matches!(b, b'b' | b'c' | b'r')).all(|&b| b == b'#');
            if s == e || ((e - s <= 3 || raw_prefix) && (near(s) || near(e))) {
                continue;
            }
            bad += e - s;
            let line_no = text[..s].matches('\n').count() + 1;
            let ls = text[..s].rfind('\n').map_or(0, |n| n + 1);
            let le = text[s..].find('\n').map_or(text.len(), |n| s + n);
            let snippet: String = text[ls..le].chars().take(140).collect();
            let kind = if want[s] { "WE_HIDE" } else { "WE_CODE" };
            out += &format!("{ext}\t{kind}\t{path}:{line_no}@{s}\t{}\t{}\n", e - s, snippet.trim());
        }
        if bad > 0 {
            t.1 += 1;
            t.2 += bad;
        }
    }
    for (ext, (files, diff_files, diff_bytes, total)) in &totals {
        eprintln!("{ext:>5}: {files:>6} files, {diff_files:>5} disagree, {diff_bytes:>8} of {total:>10} bytes");
    }
    std::fs::write(report, out).unwrap();
}

#[test]
fn review_lexer_regressions() {
    let code = |path: &str, src: &str, needle: &str| {
        let s = crate::scanner::scan(src, &crate::scanner::Lang::for_path(path), crate::scanner::Skip::default());
        let at = src.find(needle).unwrap();
        s.code.get(at)
    };
    assert!(code("a.rb", "=begin\nit's (a\n=end\nf(1)\nx = 'y'\ng(2)\n", "f(1)"), "stray Ruby apostrophe");
    assert!(code("a.sh", "echo $(( x << N ))\nf(6)\n", "f(6)"), "shell shift is not a heredoc");
    assert!(code("a.js", "x = a_of / 2 / 3; f(5)\n", "2 /"), "a_of is not a keyword");
    assert!(!code("a.sh", "cat <<EOF\nf(7)\nEOF\n", "f(7)"), "real heredoc still hidden");
}

/// Whether the first byte of `needle` in `src` is code.
fn code_at(path: &str, src: &str, needle: &str) -> bool {
    let s = scanner::scan(src, &Lang::for_path(path), Skip::default());
    s.code.get(src.find(needle).unwrap_or_else(|| panic!("{needle:?} not in {src:?}")))
}

#[test]
fn ruby_interpolation_in_heredocs_regexes_and_percent_literals() {
    let heredoc = "sql = <<~SQL\n  AND (#{f(1)}) x\n  #{g(\n 2)} (y\n  SQL\nh(3)\n";
    assert!(code_at("a.rb", heredoc, "f(1)") && code_at("a.rb", heredoc, "g(") && code_at("a.rb", heredoc, " 2)"));
    assert!(!code_at("a.rb", heredoc, "AND (") && !code_at("a.rb", heredoc, ") x") && !code_at("a.rb", heredoc, "(y"));
    assert!(code_at("a.rb", heredoc, "h(3)"));
    // Single-quoted heredocs do not interpolate.
    let raw = "s = <<~'EOS'\n  #{f(1)}\n  EOS\ng(2)\n";
    assert!(!code_at("a.rb", raw, "f(1)") && code_at("a.rb", raw, "g(2)"));
    let regex = "r = /a(#{f(1)})b[^\\d#{g(2)}\\-]/i; h(3)\n";
    assert!(code_at("a.rb", regex, "f(1)") && code_at("a.rb", regex, "g(2)") && code_at("a.rb", regex, "h(3)"));
    assert!(!code_at("a.rb", regex, "a(") && !code_at("a.rb", regex, ")b"));
    for (src, embedded) in [
        ("w = %W[a #{f(1)} (]; z(0)\n", true),
        ("w = %r{x#{f(1)}}; z(0)\n", true),
        ("w = %(x #{f(1)} [); z(0)\n", true),
        ("w = %Q<#{f(1)} [>; z(0)\n", true),
        ("w = %w[#{f(1)} (]; z(0)\n", false),
        ("w = %q(#{f(1)}); z(0)\n", false),
    ] {
        assert_eq!(code_at("a.rb", src, "f(1)"), embedded, "{src}");
        assert!(code_at("a.rb", src, "z(0)"), "{src}");
    }
    // A regex opened at the end of its line spans lines (`/x`); a division
    // at the end of a line does not open one.
    let multi = "X = /\n  (a|b\n  [/]\n/x.freeze\nf(1)\n";
    assert!(!code_at("a.rb", multi, "(a") && code_at("a.rb", multi, "f(1)"));
    assert!(code_at("a.rb", "y = a /\n  b; f(1)\n", "f(1)"));
    assert!(code_at("a.rb", "y = (a /\n  b)\nf(1) / 2\n", "f(1)"));
}

#[test]
fn jsx_text_quotes_are_not_strings() {
    let text = "const a = <p>user's \"{name}\" it's (x)</p>;\nconst s = '(';\nf(1);\n";
    assert!(code_at("a.tsx", text, "name") && code_at("a.tsx", text, "(x)") && !code_at("a.tsx", text, "(';") && code_at("a.tsx", text, "f(1)"));
    assert_eq!(chars("a.tsx", text), "{}()()");
    // Nested elements, braces with nested JSX, fragments, self-closing tags.
    let nested = "return (\n  <ul className=\"a(\" data-x='[' {...p}>\n    {xs.map((x) => <li key={x}>don't {x}<br/></li>)}\n    <>it's</>\n  </ul>\n);\nconst t = \"(\";\ng(2);\n";
    assert!(all_paired("a.jsx", nested));
    assert!(!code_at("a.jsx", nested, "a(\"") && !code_at("a.jsx", nested, "[' ") && code_at("a.jsx", nested, "don't") && !code_at("a.jsx", nested, "(\";"));
    assert!(code_at("a.jsx", nested, "g(2)"));
    // `//` in text is text; comments between attributes are comments.
    let slashes = "const l = <a href=\"x\">https://x.y (z)</a>;\nconst m = <A\n  // it's (\n  /* ( */ b={1}\n/>;\nh(3);\n";
    assert!(code_at("a.tsx", slashes, "(z)") && !code_at("a.tsx", slashes, "it's") && !code_at("a.tsx", slashes, "( */") && code_at("a.tsx", slashes, "h(3)"));
    let js = "x = cond && <b>it's</b>; y = '(';\nf(1);\n";
    assert!(code_at("a.js", js, "f(1)") && !code_at("a.js", js, "(';"));
}

#[test]
fn jsx_detection_leaves_generics_and_comparisons_alone() {
    // Each line ends with a string holding `(`: it must stay hidden.
    for src in [
        "const f = <T,>(x: T) => x; s = \"(\";\n",
        "const g = <T extends U>(x: T) => x; s = \"(\";\n",
        "const h = async <T,>(x: T) => x; s = \"(\";\n",
        "foo<Bar>(1); s = \"(\";\n",
        "if (a < b && c > d) { s = \"(\"; }\n",
        "for (let i = 0; i<n; i++) { s = \"(\"; }\n",
        "x = y <z ? 1 : 2; s = \"(\";\n",
        "x = 1 << 2; y = a <= b; s = \"(\";\n",
        "let m: Map<string, Array<number>> = new Map(); s = \"(\";\n",
        "const k = (a: number): Promise<void> => f(a); s = \"(\";\n",
        "type F = <T>(x: T) => T; s = \"(\";\n",
        "let id: <T>(x: T) => T = f; s = \"(\";\n",
    ] {
        for path in ["a.tsx", "a.ts", "a.js"] {
            assert!(!code_at(path, src, "(\";"), "{path}: {src}");
        }
    }
    // No JSX in plain TypeScript: `<T>x` is a type assertion.
    assert!(!Lang::for_path("a.ts").has(scanner::JSX) && Lang::for_path("a.tsx").has(scanner::JSX));
    assert!(!code_at("a.ts", "const v = <Foo>bar; s = \"(\";\n", "(\";"));
}

#[test]
fn generic_defaults_and_lowercase_type_params_are_not_jsx() {
    for src in ["const f = <T = unknown>(x: T) => x;\nconst s = \"(\";\n", "type F = <t>(x: t) => t;\nconst s = \"(\";\n"] {
        let s = crate::scanner::scan(src, &crate::scanner::Lang::for_path("a.tsx"), crate::scanner::Skip::default());
        assert!(!s.code.get(src.find("\"(").unwrap() + 1), "string stays hidden: {src}");
    }
    let src = "const a = <div>it's</div>;\nconst b = <p title=\"x\">y</p>;\n";
    let s = crate::scanner::scan(src, &crate::scanner::Lang::for_path("a.tsx"), crate::scanner::Skip::default());
    assert!(s.code.get(src.find("const b").unwrap()), "JSX still detected");
}

#[test]
fn tag_positions_count_utf16_columns() {
    let t = crate::scanner::scan_tags("한글😀<div>é<p/></div>\n<!-- <a> --><span>");
    let cols: Vec<_> = t.iter().map(|x| (x.range.start.line, x.range.start.character, x.range.end.character, x.depth)).collect();
    assert_eq!(cols, vec![(0, 5, 8, 0), (0, 11, 12, 1), (0, 16, 19, 0), (1, 13, 17, 0)]);
}

#[test]
fn csharp_verbatim_strings_keep_backslashes_and_doubled_quotes() {
    // A verbatim string ending in a backslash used to swallow code up to
    // the next quote, inverting strings and code for the rest of the file.
    let text = "var p = @\"C:\\dir\\\"; f(a);\nvar q = $@\"say \"\"(hi\"\" {x}\"; g[1];\nvar r = @\"line (\nmore )\"; h{};\n";
    assert_eq!(chars("a.cs", text), "()[]{}");
    assert!(all_paired("a.cs", text));
    // Ordinary strings still end at their line.
    assert_eq!(chars("a.cs", "var s = \"a\\\"(\"; f(b);\n"), "()");
}

#[test]
fn per_kind_depths_count_only_their_own_kind() {
    let b = lexed_with("a.rs", "[(<{([])}>)]", Kinds { per_kind: true, angle_all: true, ..Kinds::default() });
    assert_eq!(b, [('[', 0), ('(', 0), ('<', 0), ('{', 0), ('(', 1), ('[', 1), (']', 1), (')', 1), ('}', 0), ('>', 0), (')', 0), (']', 0)]);
    // A comparison guessed as `<` and dropped at `;` no longer counts.
    let b = lexed_with("a.rs", "a<b; Vec<u8>", Kinds { per_kind: true, ..Kinds::default() });
    assert_eq!(b, [('<', 0), ('>', 0)]);
}

fn lexed_with(path: &str, text: &str, kinds: Kinds) -> Vec<(char, usize)> {
    let s = crate::scanner::scan(text, &Lang::for_path(path), Skip::default());
    crate::scanner::scan_brackets_range(&s, kinds, 0, text.len(), 0, &[], true)
        .brackets
        .iter()
        .filter(|b| b.ch != crate::scanner::NOT_A_BRACKET)
        .map(|b| (b.ch, b.depth as usize))
        .collect()
}

/// Many unclosed openers: each bracket's depth is a lookup, not a walk
/// over everything still open (which made this quadratic).
#[test]
fn unclosed_openers_scan_in_linear_time() {
    let text = "(\n".repeat(200_000);
    let started = std::time::Instant::now();
    let b = lexed_with("a.txt", &text, Kinds { per_kind: true, ..Kinds::default() });
    assert_eq!(b.len(), 200_000);
    assert_eq!(b.last().map(|b| b.1), Some(199_999));
    assert!(started.elapsed() < std::time::Duration::from_secs(2), "{:?}", started.elapsed());
}

/// One long non-ASCII line (a minified file with a `©`): columns count on
/// from the previous word instead of from the line start for every word.
#[test]
fn words_on_a_long_non_ascii_line_scan_in_linear_time() {
    let mut text = String::from("/* © */ ");
    for i in 0..150_000 {
        text.push_str(&format!("v{i}=é+w;"));
    }
    let s = crate::scanner::scan(&text, &Lang::for_path("a.js"), Skip::default());
    let started = std::time::Instant::now();
    let words = crate::scanner::words_with_docs(&s, 0, text.len(), 0, false);
    assert!(started.elapsed() < std::time::Duration::from_secs(2), "{:?}", started.elapsed());
    // Columns match a count from the line start.
    for w in words.iter().step_by(9973).chain(words.last()) {
        let at = w.text.as_ptr() as usize - text.as_ptr() as usize;
        assert_eq!(w.range.start.character as usize, text[..at].encode_utf16().count(), "{}", w.text);
    }
    assert_eq!(words.len(), 450_000);
}

#[test]
fn tags_without_an_end_tag_do_not_deepen_what_follows() {
    let depths = |t: &str| crate::scanner::scan_tags(t).iter().map(|t| t.depth).collect::<Vec<_>>();
    // `<li>` / `<p>` with optional end tags.
    assert_eq!(depths("<ul><li>a<li>b<li>c</ul><p>x<p>y<div></div>"), [0, 1, 1, 1, 0, 0, 0, 0, 0]);
    // A generic in a Vue script is no element.
    assert_eq!(depths("<script>const n = ref<number>(0)</script><template><div><b>x</b></div></template>"), [0, 1, 0, 0, 1, 2, 2, 1, 0]);
    // Properly nested same-name tags still nest.
    assert_eq!(depths("<div><div><div></div></div></div>"), [0, 1, 2, 2, 1, 0]);
}

#[test]
fn word_ranges_skip_partial_identifiers_at_both_edges() {
    let text = "first whole last한글";
    let scanned = scanner::scan(text, &Lang::for_path("a.rs"), Skip::default());
    for end in [14, 16, 19] {
        let words = scanner::scan_words_range(&scanned, 2, end, 0);
        assert_eq!(words.iter().map(|w| w.text).collect::<Vec<_>>(), ["whole"]);
    }
}
