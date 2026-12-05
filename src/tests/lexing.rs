// Lexer regressions: literals and comments that used to swallow or leak
// brackets.

/// (bracket char, depth, has a partner) for every bracket found.
fn lexed_brackets(path: &str, text: &str) -> Vec<(char, usize, bool)> {
    let s = crate::scanner::scan(text, &Lang::for_path(path), Skip::default());
    crate::scanner::scan_brackets_range(&s, Kinds::default(), 0, text.len(), 0, &[], true)
        .brackets
        .iter()
        .filter(|b| b.ch != crate::scanner::NOT_A_BRACKET)
        .map(|b| (b.ch, b.depth, b.partner.is_some()))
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
