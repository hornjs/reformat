fn main() {
    let src_dir = std::path::Path::new("vendor/tree-sitter-vue/src");

    let mut config = cc::Build::new();
    config.std("c11").include(src_dir);
    config.flag_if_supported("-Wno-unused-parameter");
    config.flag_if_supported("-Wno-unused-but-set-variable");
    config.flag_if_supported("-Wno-sign-compare");

    #[cfg(target_env = "msvc")]
    config.flag("-utf-8");

    for path in &[src_dir.join("parser.c"), src_dir.join("scanner.c")] {
        config.file(path);
        println!("cargo:rerun-if-changed={}", path.display());
    }

    println!("cargo:rerun-if-changed={}", src_dir.join("tag.h").display());
    println!(
        "cargo:rerun-if-changed={}",
        src_dir.join("tree_sitter/parser.h").display()
    );

    config.compile("tree-sitter-vue");
}
