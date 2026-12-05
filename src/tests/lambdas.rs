#[test]
fn arrows_take_the_depth_color() {
    let s = scanner::scan("const f = (a) => [b => b, c >= d, e == f];", &Lang::C_LIKE, Skip::default());
    let run = scanner::scan_brackets_range(&s, Kinds::default(), 0, s.text.len(), 0, &[], true);
    let cols: Vec<_> = run.arrows.iter().map(|(r, d)| (r.start.character, r.end.character, *d)).collect();
    assert_eq!(cols, vec![(14, 16, 0), (20, 22, 1)]);
    let thin = Kinds { arrow_fat: false, arrow_thin: true, ..Kinds::default() };
    let s = scanner::scan("fn f() -> u8 { a => b }", &Lang::C_LIKE, Skip::default());
    let run = scanner::scan_brackets_range(&s, thin, 0, s.text.len(), 0, &[], true);
    assert_eq!(run.arrows.len(), 1);
    assert_eq!(run.arrows[0].0.start.character, 7);
}

#[test]
fn lambdas_per_language() {
    let (mock, mut plugin) = install_and_activate();
    let _ = &mock;
    let s = plugin.settings();
    let arrows = |path: &str, code: &str| -> Vec<String> {
        let lang = Lang::for_path(path);
        let sc = scanner::scan(code, &lang, Skip::default());
        let run = scanner::scan_brackets_range(&sc, s.kinds_for(path), 0, code.len(), 0, &[], true);
        let lines: Vec<&str> = code.split('\n').collect();
        run.arrows
            .iter()
            .map(|(r, _)| lines[r.start.line as usize].chars().skip(r.start.character as usize).take((r.end.character - r.start.character) as usize).collect())
            .collect()
    };
    assert_eq!(arrows("a.kt", "list.map { x -> x * 2 }.filter(fun(y) = y > 0)"), ["->", "fun"]);
    assert_eq!(arrows("A.java", "list.forEach(x -> print(x)); a = b >= c;"), ["->"]);
    assert_eq!(arrows("a.rs", "let f = |a, b| a + b; let g = move || 1; match x { A | B => 1 }; if a || b {}"), ["|", "|", "||", "=>"]);
    assert_eq!(arrows("a.rs", "let f = |\n    a: i32,\n    b: i32,\n| a + b;"), ["|", "|"]);
    assert_eq!(arrows("a.go", "func main() {\n\tgo func() { x() }()\n\tf := func(a int) int { return a }\n}"), ["func", "func"]);
    assert_eq!(arrows("a.php", "$f = fn($x) => $x * 2; $a = ['k' => 1]; $g = function($y) { return $y; };"), ["fn", "=>", "function"]);
    assert_eq!(arrows("a.php", "$h = fn($x): int => $x; $m = [foo() => 1];"), ["fn", "=>"]);
    assert_eq!(arrows("a.ts", "const f = function (a) { return (b) => b; }; function named() {}"), ["function", "=>"]);
}

#[test]
fn kotlin_file_publishes_arrows() {
    let (mock, mut plugin) = install_and_activate();
    mock.set_setting("preset", "\"comfort\"");
    mock.set_setting("bracketBackgroundExtensions", "\"*\"");
    plugin.settings = None;
    let text = "fun main() {\n    val xs = listOf(1).map { x -> x * 2 }.filter(fun(y: Int): Boolean { return y > 2 })\n}\n";
    let path = open(&mock, &mut plugin, "demo.kt", text);
    let s = all_styled(&mock, &path);
    let has = |line: u32, col: u32| s.iter().any(|i| i.range.start.line == line && i.range.start.character == col);
    assert!(has(1, 31), "-> missing: {s:?}");
    assert!(has(1, 49), "fun missing: {s:?}");
}


fn arrows_and_brackets(path: &str, src: &str) -> (Vec<(u32, u32)>, usize) {
    let (_mock, mut plugin) = install_and_activate();
    plugin.settings = None;
    let s = plugin.settings();
    let sc = crate::scanner::scan(src, &crate::scanner::Lang::for_path(path), s.skip);
    let run = crate::scanner::scan_brackets_range(&sc, s.kinds_for(path), 0, src.len(), 0, &[], true);
    (run.arrows.iter().map(|(r, _)| (r.start.line, r.start.character)).collect(), run.brackets.len())
}

#[test]
fn ruby_blocks_and_stabby_lambdas() {
    let (arrows, _) = arrows_and_brackets("a.rb", "h = { a: 1, \"b\" => 2 }\nsq = ->(x) { x * x }\nlist.each { |item| p item }\nlist.each do |row|\n  p row\nend\n");
    assert!(arrows.contains(&(1, 5)), "stabby lambda: {arrows:?}");
    assert!(!arrows.iter().any(|(l, _)| *l == 0), "hash rocket is not an arrow: {arrows:?}");
    assert!(arrows.contains(&(2, 12)) && arrows.contains(&(3, 13)), "block pipes: {arrows:?}");
}

#[test]
fn c_and_cpp_member_arrows_are_not_lambdas() {
    for path in ["a.c", "a.cpp", "a.h"] {
        let (arrows, brackets) = arrows_and_brackets(path, "int f(struct s *p) { return p->x[0] + g([](int y) { return y; }); }\n");
        assert!(arrows.is_empty(), "{path}: {arrows:?}");
        assert!(brackets >= 12, "{path}");
    }
}

#[test]
fn javascript_gets_arrows_and_anonymous_functions() {
    let (arrows, _) = arrows_and_brackets("a.js", "const f = (a) => a + 1;\nsetTimeout(function () { f(1); }, 0);\n");
    assert_eq!(arrows.len(), 2, "{arrows:?}");
}

#[test]
fn pipe_inside_a_comment_does_not_close_a_closure() {
    let (arrows, _) = arrows_and_brackets("a.rs", "let f = |x // c |\n 1;\nlet g = |a| a;\n");
    assert!(arrows.contains(&(2, 8)) && arrows.contains(&(2, 10)), "later closure still colored: {arrows:?}");
}
