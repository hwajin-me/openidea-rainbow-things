use super::*;

#[test]
fn every_byte_boundary_preserves_lexical_state() {
    for path in ["a.rs", "a.ts", "a.tsx", "a.lua", "a.py", "a.go", "a.kt", "a.rb", "a.sh", "a.cpp", "a.php"] {
        let lang = Lang::for_path(path);
        let text = concat!(
            "{ /* a /* n */ ( */ \"x\\\"é\n{}\" // []\n'ß' 'a `x\\`[]` --[[{}]] #()\n r#\"q \" (\"# \"\"\"t\n(\"\"\" x = /[(]/ ; `a ${f(`b`)} c` \"k ${g(1)} #{h(2)}\" 1'000 #[A(1)] $# ${#a[@]}\n}\nx = <<~SQL.f(1)\n  ( [\n  SQL\ny = %w[a ( b] =~ /x(/ \r\n'\\\r\n(' // c\r(\n",
            "y = <<~E\n #{a(\n1)} (\nE\nz = %W[#{b(2)} (] =~ /c#{d}(/\nX = /\n(a\n/x\n",
            "v = (<p a=\"(\" // c\n b={<i>it's</i>}>x's {q(1)} <br/><>y</></p>);\n",
        );
        for comments in [false, true] {
            for strings in [false, true] {
                let skip = Skip { comments, strings };
                let full = scan(text, &lang, skip);
                for size in 1..12 {
                    let mut code = Bits::ones(text.len());
                    let mut lexer = Lexer::default();
                    for from in (0..text.len()).step_by(size) {
                        lexer.advance(text, &lang, skip, &mut code, from, (from + size).min(text.len()));
                    }
                    for i in 0..text.len() {
                        assert_eq!(code.get(i), full.code.get(i), "{path}, size {size}, byte {i}");
                    }
                }
            }
        }
    }
}
