//! Per-language file extensions.

/// A language name in an exclusion list stands for its extensions
/// (Rainbow Brackets accepts names or extensions); anything else is an
/// extension already.
pub(super) fn language_extensions(name: String) -> Vec<String> {
    let exts: &[&str] = match name.as_str() {
        "kotlin" => &["kt", "kts"],
        "rust" => &["rs"],
        "python" => &["py", "pyi", "pyw"],
        "javascript" => &["js", "jsx", "mjs", "cjs"],
        "typescript" => &["ts", "tsx", "mts", "cts"],
        "csharp" | "c#" => &["cs"],
        "cpp" | "c++" => &["cpp", "cc", "cxx", "hpp", "hh", "hxx"],
        "c" => &["c", "h"],
        "ruby" => &["rb"],
        "yaml" => &["yml", "yaml"],
        "markdown" => &["md", "markdown", "mdx"],
        "html" => &["html", "htm"],
        "shell" | "bash" => &["sh", "bash", "zsh"],
        "scala" => &["scala", "sc"],
        "golang" => &["go"],
        _ => return vec![name],
    };
    exts.iter().map(|e| e.to_string()).collect()
}
