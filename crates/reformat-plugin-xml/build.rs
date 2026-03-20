fn main() {
    let src_dir = std::path::Path::new("vendor/tree-sitter-xml/xml/src");
    let common_dir = std::path::Path::new("vendor/tree-sitter-xml/common");

    let mut config = cc::Build::new();
    config.std("c11").include(src_dir);
    config.flag_if_supported("-Wno-unused-value");

    #[cfg(target_env = "msvc")]
    config.flag("-utf-8");

    for path in &[src_dir.join("parser.c"), src_dir.join("scanner.c")] {
        config.file(path);
        println!("cargo:rerun-if-changed={}", path.display());
    }

    println!(
        "cargo:rerun-if-changed={}",
        common_dir.join("scanner.h").display()
    );

    config.compile("tree-sitter-xml");
}
