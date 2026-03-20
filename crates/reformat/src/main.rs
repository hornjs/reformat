use anyhow::{Result, anyhow};
use clap::Parser as ClapParser;
use globset::{Glob, GlobSet};
use ignore::WalkBuilder;
mod cli_config;
use reformat::config;
use std::collections::HashSet;
use std::io::{self, Read};
use std::path::PathBuf;

use reformat_core::formatter::{
    FormatConfig, Formatter, Language, LineEnding,
};
use reformat_lang_css::CssFormatter;
use reformat_lang_html::HtmlFormatter;
use reformat_lang_ini::IniFormatter;
use reformat_lang_javascript::JavaScriptFormatter;
use reformat_lang_json::{Json5Formatter, JsonFormatter, JsoncFormatter};
use reformat_lang_less::LessFormatter;
use reformat_lang_python::PythonFormatter;
use reformat_lang_scss::ScssFormatter;
use reformat_lang_toml::TomlFormatter;
use reformat_lang_typescript::TypeScriptFormatter;
use reformat_lang_vue::VueFormatter;
use reformat_lang_xml::XmlFormatter;
use reformat_lang_yaml::YamlFormatter;

#[derive(ClapParser)]
#[command(name = "reformat")]
#[command(about = "A tree-sitter based code formatter")]
struct Cli {
    /// Files, directories, or globs to format
    #[arg(required_unless_present = "stdin", num_args = 1..)]
    paths: Vec<String>,

    /// Read input from stdin
    #[arg(long)]
    stdin: bool,

    /// File path used to determine language/config when reading from stdin
    #[arg(long)]
    stdin_filepath: Option<String>,

    /// File extension used when reading from stdin (e.g. js, ts)
    #[arg(long)]
    ext: Option<String>,

    /// Write output to file instead of stdout
    #[arg(short, long)]
    write: bool,

    /// Indent style: space or tab
    #[arg(long, value_parser = ["space", "tab"])]
    indent_style: Option<String>,

    /// Number of spaces per indent level
    #[arg(long)]
    indent_size: Option<usize>,

    /// Line ending: lf or crlf
    #[arg(long, value_parser = ["lf", "crlf"])]
    line_ending: Option<String>,

    /// Trim trailing whitespace
    #[arg(long)]
    trim_trailing_whitespace: bool,

    /// Do not trim trailing whitespace
    #[arg(long, conflicts_with = "trim_trailing_whitespace")]
    no_trim_trailing_whitespace: bool,

    /// Insert final newline
    #[arg(long)]
    insert_final_newline: bool,

    /// Do not insert final newline
    #[arg(long, conflicts_with = "insert_final_newline")]
    no_insert_final_newline: bool,

    /// Add semicolons to statements
    #[arg(long)]
    semicolons: bool,

    /// Do not add semicolons to statements
    #[arg(long, conflicts_with = "semicolons")]
    no_semicolons: bool,

    /// Quote style: single or double
    #[arg(long, value_parser = ["single", "double"])]
    quote_style: Option<String>,

    /// Add trailing commas in multi-line contexts
    #[arg(long)]
    trailing_comma: bool,

    /// Do not add trailing commas
    #[arg(long, conflicts_with = "trailing_comma")]
    no_trailing_comma: bool,

    /// Always use parentheses for arrow function parameters
    #[arg(long)]
    arrow_parens: bool,

    /// Do not use parentheses for single arrow function parameters
    #[arg(long, conflicts_with = "arrow_parens")]
    no_arrow_parens: bool,

    /// Tab display width (number of spaces)
    #[arg(long)]
    tab_width: Option<usize>,

    /// Maximum line length (number, or "off")
    #[arg(long)]
    max_line_length: Option<String>,

    /// Place JSX closing bracket on same line as last attribute
    #[arg(long)]
    jsx_bracket_same_line: bool,

    /// Do not place JSX closing bracket on same line
    #[arg(long, conflicts_with = "jsx_bracket_same_line")]
    no_jsx_bracket_same_line: bool,

    /// CSS property sort order: alphabetical or none
    #[arg(long, value_parser = ["alphabetical", "none"])]
    property_sort: Option<String>,

    /// Selector combinator spacing: always or never
    #[arg(long, value_parser = ["always", "never"])]
    selector_combinator_spacing: Option<String>,

    /// Hex color case: lower or upper
    #[arg(long, value_parser = ["lower", "upper"])]
    color_case: Option<String>,

    /// Shorten hex colors (e.g. #aabbcc -> #abc)
    #[arg(long)]
    hex_short: bool,

    /// Do not shorten hex colors
    #[arg(long, conflicts_with = "hex_short")]
    no_hex_short: bool,

    /// Add blank line between CSS rules
    #[arg(long)]
    newline_between_rules: bool,

    /// Do not add blank line between CSS rules
    #[arg(long, conflicts_with = "newline_between_rules")]
    no_newline_between_rules: bool,

    /// HTML attribute wrapping: auto, always, or never
    #[arg(long, value_parser = ["auto", "always", "never"])]
    html_attribute_wrap: Option<String>,

    /// Minimum attributes to trigger wrapping
    #[arg(long)]
    html_attribute_wrap_threshold: Option<usize>,

    // -- ECMA (JS/TS) --

    /// Add spaces inside object braces: { a } vs {a}
    #[arg(long)]
    bracket_spacing: bool,

    /// Do not add spaces inside object braces
    #[arg(long, conflicts_with = "bracket_spacing")]
    no_bracket_spacing: bool,

    /// Expand objects to multi-line
    #[arg(long)]
    object_curly_newline: bool,

    /// Keep objects on single line
    #[arg(long, conflicts_with = "object_curly_newline")]
    no_object_curly_newline: bool,

    /// Expand arrays to multi-line
    #[arg(long)]
    array_bracket_newline: bool,

    /// Keep arrays on single line
    #[arg(long, conflicts_with = "array_bracket_newline")]
    no_array_bracket_newline: bool,

    /// Object property quoting: as-needed, consistent, preserve
    #[arg(long, value_parser = ["as-needed", "consistent", "preserve"])]
    quote_props: Option<String>,

    /// JSX: one attribute per line
    #[arg(long)]
    single_attribute_per_line: bool,

    /// JSX: allow multiple attributes per line
    #[arg(long, conflicts_with = "single_attribute_per_line")]
    no_single_attribute_per_line: bool,

    /// Operator position on line break: before or after
    #[arg(long, value_parser = ["before", "after"])]
    operator_linebreak: Option<String>,

    /// Brace style: same-line (1tbs), next-line (allman), stroustrup
    #[arg(long, value_parser = ["same-line", "1tbs", "next-line", "allman", "stroustrup"])]
    brace_style: Option<String>,

    // -- TypeScript --

    /// Add space after colon in type annotations
    #[arg(long)]
    type_annotation_spacing: bool,

    /// No space after colon in type annotations
    #[arg(long, conflicts_with = "type_annotation_spacing")]
    no_type_annotation_spacing: bool,

    // -- CSS family --

    /// Add space after colon in CSS declarations
    #[arg(long)]
    declaration_colon_space: bool,

    /// No space after colon in CSS declarations
    #[arg(long, conflicts_with = "declaration_colon_space")]
    no_declaration_colon_space: bool,

    /// Allow single-property rules on one line
    #[arg(long)]
    single_line_rule: bool,

    /// Do not collapse single-property rules
    #[arg(long, conflicts_with = "single_line_rule")]
    no_single_line_rule: bool,

    /// Newline after comma in selector lists
    #[arg(long)]
    selector_list_newline: bool,

    /// No newline after comma in selector lists
    #[arg(long, conflicts_with = "selector_list_newline")]
    no_selector_list_newline: bool,

    /// Newline in long value lists
    #[arg(long)]
    value_list_newline: bool,

    /// No newline in value lists
    #[arg(long, conflicts_with = "value_list_newline")]
    no_value_list_newline: bool,

    /// Space inside CSS function parentheses
    #[arg(long)]
    function_parentheses_space: bool,

    /// No space inside CSS function parentheses
    #[arg(long, conflicts_with = "function_parentheses_space")]
    no_function_parentheses_space: bool,

    /// CSS quote style: single or double
    #[arg(long, value_parser = ["single", "double"])]
    css_quote_style: Option<String>,

    /// Omit last semicolon in CSS rule
    #[arg(long)]
    no_eol_semicolon: bool,

    /// Keep last semicolon in CSS rule
    #[arg(long, conflicts_with = "no_eol_semicolon")]
    eol_semicolon: bool,

    /// CSS color function notation: modern or legacy
    #[arg(long, value_parser = ["modern", "legacy"])]
    color_function_notation: Option<String>,

    /// Merge CSS properties into shorthand
    #[arg(long)]
    shorthand_property: bool,

    /// Do not merge CSS properties into shorthand
    #[arg(long, conflicts_with = "shorthand_property")]
    no_shorthand_property: bool,

    // -- JSON --

    /// Add trailing comma in JSON (JSONC)
    #[arg(long)]
    json_trailing_comma: bool,

    /// No trailing comma in JSON
    #[arg(long, conflicts_with = "json_trailing_comma")]
    no_json_trailing_comma: bool,

    /// Sort JSON object keys alphabetically
    #[arg(long)]
    json_sort_keys: bool,

    /// Do not sort JSON keys
    #[arg(long, conflicts_with = "json_sort_keys")]
    no_json_sort_keys: bool,

    /// JSON single-line threshold (character count)
    #[arg(long)]
    json_single_line_threshold: Option<usize>,

    // -- HTML --

    /// HTML void element style: self-closing or no-close
    #[arg(long, value_parser = ["self-closing", "no-close"])]
    html_void_style: Option<String>,

    /// HTML attribute quote style: single or double
    #[arg(long, value_parser = ["single", "double"])]
    html_quote_style: Option<String>,

    /// Indent head/body inner content
    #[arg(long)]
    html_indent_inner: bool,

    /// Do not indent head/body inner content
    #[arg(long, conflicts_with = "html_indent_inner")]
    no_html_indent_inner: bool,

    /// Indent script/style block content
    #[arg(long)]
    html_indent_script_style: bool,

    /// Do not indent script/style block content
    #[arg(long, conflicts_with = "html_indent_script_style")]
    no_html_indent_script_style: bool,

    /// Keep short elements on single line
    #[arg(long)]
    html_single_line_element: bool,

    /// Do not keep short elements on single line
    #[arg(long, conflicts_with = "html_single_line_element")]
    no_html_single_line_element: bool,

    /// Sort HTML attributes alphabetically
    #[arg(long)]
    html_sort_attributes: bool,

    /// Do not sort HTML attributes
    #[arg(long, conflicts_with = "html_sort_attributes")]
    no_html_sort_attributes: bool,

    /// Use self-closing tags for non-void elements
    #[arg(long)]
    html_self_closing_tag: bool,

    /// Do not use self-closing tags for non-void elements
    #[arg(long, conflicts_with = "html_self_closing_tag")]
    no_html_self_closing_tag: bool,

    /// Blank line between HTML block-level elements
    #[arg(long)]
    html_blank_line_between_blocks: bool,

    /// No blank line between HTML block-level elements
    #[arg(long, conflicts_with = "html_blank_line_between_blocks")]
    no_html_blank_line_between_blocks: bool,

    /// Max attributes per line in HTML
    #[arg(long)]
    html_max_attributes_per_line: Option<usize>,

    // -- YAML --

    /// YAML string quote style: preserve, single, double, plain
    #[arg(long, value_parser = ["preserve", "single", "double", "plain"])]
    yaml_quote_style: Option<String>,

    /// Spaces inside YAML flow brackets
    #[arg(long)]
    yaml_bracket_spacing: bool,

    /// No spaces inside YAML flow brackets
    #[arg(long, conflicts_with = "yaml_bracket_spacing")]
    no_yaml_bracket_spacing: bool,

    /// Trailing comma in YAML flow collections
    #[arg(long)]
    yaml_trailing_comma: bool,

    /// No trailing comma in YAML flow collections
    #[arg(long, conflicts_with = "yaml_trailing_comma")]
    no_yaml_trailing_comma: bool,

    /// Sort YAML keys alphabetically
    #[arg(long)]
    yaml_sort_keys: bool,

    /// Do not sort YAML keys
    #[arg(long, conflicts_with = "yaml_sort_keys")]
    no_yaml_sort_keys: bool,

    /// Use flow style for short sequences
    #[arg(long)]
    yaml_flow_sequence: bool,

    /// Do not use flow style for sequences
    #[arg(long, conflicts_with = "yaml_flow_sequence")]
    no_yaml_flow_sequence: bool,

    /// Use flow style for short mappings
    #[arg(long)]
    yaml_flow_mapping: bool,

    /// Do not use flow style for mappings
    #[arg(long, conflicts_with = "yaml_flow_mapping")]
    no_yaml_flow_mapping: bool,

    /// Force document start marker (---)
    #[arg(long)]
    yaml_document_start: bool,

    /// Do not force document start marker
    #[arg(long, conflicts_with = "yaml_document_start")]
    no_yaml_document_start: bool,

    /// Force document end marker (...)
    #[arg(long)]
    yaml_document_end: bool,

    /// Do not force document end marker
    #[arg(long, conflicts_with = "yaml_document_end")]
    no_yaml_document_end: bool,

    // -- TOML --

    /// Add trailing comma in TOML arrays
    #[arg(long)]
    toml_trailing_comma: bool,

    /// No trailing comma in TOML arrays
    #[arg(long, conflicts_with = "toml_trailing_comma")]
    no_toml_trailing_comma: bool,

    /// Sort TOML keys alphabetically
    #[arg(long)]
    toml_sort_keys: bool,

    /// Do not sort TOML keys
    #[arg(long, conflicts_with = "toml_sort_keys")]
    no_toml_sort_keys: bool,

    /// Expand inline tables to multi-line
    #[arg(long)]
    toml_inline_table_expand: bool,

    /// Keep inline tables on single line
    #[arg(long, conflicts_with = "toml_inline_table_expand")]
    no_toml_inline_table_expand: bool,

    /// Auto-expand long TOML arrays
    #[arg(long)]
    toml_array_auto_expand: bool,

    /// Do not auto-expand TOML arrays
    #[arg(long, conflicts_with = "toml_array_auto_expand")]
    no_toml_array_auto_expand: bool,

    /// Auto-collapse short TOML arrays
    #[arg(long)]
    toml_array_auto_collapse: bool,

    /// Do not auto-collapse TOML arrays
    #[arg(long, conflicts_with = "toml_array_auto_collapse")]
    no_toml_array_auto_collapse: bool,

    /// Use compact TOML array formatting
    #[arg(long)]
    toml_compact_arrays: bool,

    /// Do not use compact TOML array formatting
    #[arg(long, conflicts_with = "toml_compact_arrays")]
    no_toml_compact_arrays: bool,

    /// Blank line between TOML tables
    #[arg(long)]
    toml_blank_lines_between_tables: bool,

    /// No blank line between TOML tables
    #[arg(long, conflicts_with = "toml_blank_lines_between_tables")]
    no_toml_blank_lines_between_tables: bool,

    // -- Python --

    /// Python string quote style: single or double
    #[arg(long, value_parser = ["single", "double"])]
    python_quote_style: Option<String>,

    /// Python trailing comma in multi-line
    #[arg(long)]
    python_trailing_comma: bool,

    /// No Python trailing comma
    #[arg(long, conflicts_with = "python_trailing_comma")]
    no_python_trailing_comma: bool,

    /// Respect magic trailing comma (prevent collapsing)
    #[arg(long)]
    python_magic_trailing_comma: bool,

    /// Do not respect magic trailing comma
    #[arg(long, conflicts_with = "python_magic_trailing_comma")]
    no_python_magic_trailing_comma: bool,

    /// Blank lines after Python imports
    #[arg(long)]
    python_blank_lines_after_imports: Option<usize>,

    /// Blank lines between Python class methods
    #[arg(long)]
    python_blank_lines_between_methods: Option<usize>,

    /// Blank lines between Python top-level definitions
    #[arg(long)]
    python_blank_lines_between_top_level: Option<usize>,

    // -- INI --

    /// Space around equals sign in INI
    #[arg(long)]
    ini_space_around_equals: bool,

    /// No space around equals sign in INI
    #[arg(long, conflicts_with = "ini_space_around_equals")]
    no_ini_space_around_equals: bool,

    /// Sort INI sections alphabetically
    #[arg(long)]
    ini_sort_sections: bool,

    /// Do not sort INI sections
    #[arg(long, conflicts_with = "ini_sort_sections")]
    no_ini_sort_sections: bool,

    /// Sort INI keys within sections
    #[arg(long)]
    ini_sort_keys: bool,

    /// Do not sort INI keys
    #[arg(long, conflicts_with = "ini_sort_keys")]
    no_ini_sort_keys: bool,

    /// Blank lines between INI sections
    #[arg(long)]
    ini_blank_lines_between_sections: Option<usize>,

    /// INI comment style: semicolon or hash
    #[arg(long, value_parser = ["semicolon", "hash"])]
    ini_comment_style: Option<String>,

    // -- Vue --

    /// Indent Vue script/style block content
    #[arg(long)]
    vue_indent_script_and_style: bool,

    /// Do not indent Vue script/style block content
    #[arg(long, conflicts_with = "vue_indent_script_and_style")]
    no_vue_indent_script_and_style: bool,

    /// Vue SFC block order: template-first or script-first
    #[arg(long, value_parser = ["template-first", "script-first"])]
    vue_component_order: Option<String>,

    /// Blank line between Vue SFC blocks
    #[arg(long)]
    vue_block_spacing: bool,

    /// No blank line between Vue SFC blocks
    #[arg(long, conflicts_with = "vue_block_spacing")]
    no_vue_block_spacing: bool,
}

fn formatter_for_ext(ext: &str) -> Result<Box<dyn Formatter>> {
    match ext {
        "json" => Ok(Box::new(JsonFormatter)),
        "json5" => Ok(Box::new(Json5Formatter)),
        "jsonc" => Ok(Box::new(JsoncFormatter)),
        "css" => Ok(Box::new(CssFormatter)),
        "js" | "mjs" | "cjs" | "jsx" => Ok(Box::new(JavaScriptFormatter)),
        "ts" | "tsx" | "flow" => Ok(Box::new(TypeScriptFormatter)),
        "toml" => Ok(Box::new(TomlFormatter)),
        "yaml" | "yml" => Ok(Box::new(YamlFormatter)),
        "ini" => Ok(Box::new(IniFormatter)),
        "py" => Ok(Box::new(PythonFormatter)),
        "scss" => Ok(Box::new(ScssFormatter)),
        "less" => Ok(Box::new(LessFormatter)),
        "html" | "htm" => Ok(Box::new(HtmlFormatter)),
        "xml" => Ok(Box::new(XmlFormatter)),
        "vue" => Ok(Box::new(VueFormatter)),
        _ => Err(anyhow!("No formatter available for extension: {}", ext)),
    }
}

fn is_supported_ext(ext: &str) -> bool {
    matches!(
        ext,
        "json"
            | "json5"
            | "jsonc"
            | "css"
            | "js"
            | "mjs"
            | "cjs"
            | "jsx"
            | "ts"
            | "tsx"
            | "flow"
            | "toml"
            | "yaml"
            | "yml"
            | "ini"
            | "py"
            | "scss"
            | "less"
            | "html"
            | "htm"
            | "xml"
            | "vue"
    )
}

fn post_process(mut output: String, config: &FormatConfig, nl: &str) -> String {
    // Trim trailing whitespace (default: true)
    if config.trim_trailing_whitespace.unwrap_or(true) {
        output = output
            .split(nl)
            .map(|line| line.trim_end())
            .collect::<Vec<_>>()
            .join(nl);
    }

    // Insert final newline (default: true)
    let insert = config.insert_final_newline.unwrap_or(true);
    if insert && !output.is_empty() && !output.ends_with(nl) {
        output.push_str(nl);
    } else if !insert {
        while output.ends_with(nl) {
            output.truncate(output.len() - nl.len());
        }
    }

    output
}

fn normalize_ext(ext: &str) -> String {
    ext.trim_start_matches('.').to_string()
}

fn has_glob_pattern(path: &str) -> bool {
    path.chars()
        .any(|c| matches!(c, '*' | '?' | '[' | ']' | '{' | '}'))
}

fn build_globset(patterns: &[String]) -> Result<Option<GlobSet>> {
    if patterns.is_empty() {
        return Ok(None);
    }
    let mut builder = globset::GlobSetBuilder::new();
    for pattern in patterns {
        builder.add(Glob::new(pattern)?);
    }
    Ok(Some(builder.build()?))
}

fn collect_files(paths: &[String]) -> Result<Vec<PathBuf>> {
    let mut explicit_globs = Vec::new();
    let mut roots = Vec::new();

    for path in paths {
        if has_glob_pattern(path) {
            explicit_globs.push(path.clone());
        } else {
            roots.push(PathBuf::from(path));
        }
    }

    let globset = build_globset(&explicit_globs)?;
    let mut files = HashSet::new();

    for root in roots {
        if root.is_file() {
            files.insert(root);
            continue;
        }
        if root.is_dir() {
            let root = root;
            let mut walker = WalkBuilder::new(&root);
            walker
                .hidden(false)
                .git_ignore(true)
                .git_global(true)
                .git_exclude(true)
                .add_custom_ignore_filename(".reformatignore");
            for entry in walker.build() {
                let entry = entry?;
                if !entry.file_type().map(|t| t.is_file()).unwrap_or(false) {
                    continue;
                }
                let path = entry.into_path();
                if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
                    let ext = normalize_ext(ext);
                    if !is_supported_ext(&ext) {
                        continue;
                    }
                    if let Some(globset) = &globset {
                        if !globset.is_match(&path) {
                            continue;
                        }
                    }
                    files.insert(path);
                }
            }
        } else {
            return Err(anyhow!("Path not found: {}", root.display()));
        }
    }

    if !explicit_globs.is_empty() {
        let globset = build_globset(&explicit_globs)?;
        let mut walker = WalkBuilder::new(".");
        walker
            .hidden(false)
            .git_ignore(true)
            .git_global(true)
            .git_exclude(true)
            .add_custom_ignore_filename(".reformatignore");
        for entry in walker.build() {
            let entry = entry?;
            if !entry.file_type().map(|t| t.is_file()).unwrap_or(false) {
                continue;
            }
            let path = entry.into_path();
            if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
                let ext = normalize_ext(ext);
                if !is_supported_ext(&ext) {
                    continue;
                }
                if let Some(globset) = &globset {
                    if !globset.is_match(&path) {
                        continue;
                    }
                }
                files.insert(path);
            }
        }
    }

    let mut result: Vec<PathBuf> = files.into_iter().collect();
    result.sort();
    Ok(result)
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    let (source, ext, config_path, output_path) = if cli.stdin {
        let mut input = String::new();
        io::stdin().read_to_string(&mut input)?;

        let config_path = cli.stdin_filepath.as_ref().map(PathBuf::from);
        let ext = if let Some(path) = &config_path {
            let ext = path
                .extension()
                .and_then(|e| e.to_str())
                .map(normalize_ext)
                .ok_or_else(|| anyhow!("Cannot determine file extension from --stdin-filepath"))?;
            if ext.is_empty() {
                return Err(anyhow!(
                    "Cannot determine file extension from --stdin-filepath"
                ));
            }
            ext
        } else if let Some(ext) = cli.ext.as_ref() {
            let ext = normalize_ext(ext);
            if ext.is_empty() {
                return Err(anyhow!("--ext cannot be empty"));
            }
            ext
        } else {
            return Err(anyhow!("--stdin requires --stdin-filepath or --ext"));
        };

        let output_path = if cli.write {
            Some(
                config_path
                    .clone()
                    .ok_or_else(|| anyhow!("--write with --stdin requires --stdin-filepath"))?,
            )
        } else {
            None
        };

        (input, ext, config_path, output_path)
    } else {
        let files = collect_files(&cli.paths)?;
        if files.is_empty() {
            return Err(anyhow!("No matching files"));
        }
        let mut errors = Vec::new();
        let mut first_output = true;
        for path in files {
            let ext = path
                .extension()
                .and_then(|e| e.to_str())
                .map(normalize_ext)
                .ok_or_else(|| anyhow!("Cannot determine file extension for {}", path.display()))?;
            if ext.is_empty() {
                errors.push(format!(
                    "Cannot determine file extension for {}",
                    path.display()
                ));
                continue;
            }

            let formatter = match formatter_for_ext(&ext) {
                Ok(f) => f,
                Err(err) => {
                    errors.push(format!("{}: {}", path.display(), err));
                    continue;
                }
            };

            let mut config = Language::from_ext(&ext)
                .map(|l| l.defaults())
                .unwrap_or_default();
            let file_config = config::load_config(&path);
            config.merge(&file_config);
            let cli_config = cli.build_config_overrides();
            config.merge(&cli_config);

            let source = match std::fs::read_to_string(&path) {
                Ok(s) => s,
                Err(err) => {
                    errors.push(format!("{}: {}", path.display(), err));
                    continue;
                }
            };

            let formatted = match formatter.format(&source, &config) {
                Ok(s) => s,
                Err(err) => {
                    errors.push(format!("{}: {}", path.display(), err));
                    continue;
                }
            };

            let nl = config.line_ending.unwrap_or(LineEnding::Lf).as_str();
            let formatted = post_process(formatted, &config, nl);

            if cli.write {
                if let Err(err) = std::fs::write(&path, &formatted) {
                    errors.push(format!("{}: {}", path.display(), err));
                }
            } else {
                if !first_output {
                    // Prettier concatenates outputs; ensure files don't glue together
                    print!("{}", nl);
                }
                first_output = false;
                print!("{}", formatted);
            }
        }

        if !errors.is_empty() {
            return Err(anyhow!(errors.join("\n")));
        }

        return Ok(());
    };

    let formatter = formatter_for_ext(&ext)?;

    // 1. Start with language defaults
    let mut config = Language::from_ext(&ext)
        .map(|l| l.defaults())
        .unwrap_or_default();

    // 2. Merge .reformat file config (overrides language defaults)
    if let Some(path) = config_path.as_ref() {
        let file_config = config::load_config(path);
        config.merge(&file_config);
    }

    // 3. CLI overrides everything
    let cli_config = cli.build_config_overrides();
    config.merge(&cli_config);

    let formatted = formatter.format(&source, &config)?;

    // Determine line ending for post-processing
    let nl = config.line_ending.unwrap_or(LineEnding::Lf).as_str();
    let formatted = post_process(formatted, &config, nl);

    if let Some(path) = output_path {
        std::fs::write(&path, &formatted)?;
        if let Some(path_str) = path.to_str() {
            eprintln!("Formatted {}", path_str);
        }
    } else {
        print!("{}", formatted);
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base_cli() -> Cli {
        Cli {
            paths: vec![],
            stdin: false,
            stdin_filepath: None,
            ext: None,
            write: false,
            indent_style: None,
            indent_size: None,
            line_ending: None,
            trim_trailing_whitespace: false,
            no_trim_trailing_whitespace: false,
            insert_final_newline: false,
            no_insert_final_newline: false,
            semicolons: false,
            no_semicolons: false,
            quote_style: None,
            trailing_comma: false,
            no_trailing_comma: false,
            arrow_parens: false,
            no_arrow_parens: false,
            tab_width: None,
            max_line_length: None,
            jsx_bracket_same_line: false,
            no_jsx_bracket_same_line: false,
            property_sort: None,
            selector_combinator_spacing: None,
            color_case: None,
            hex_short: false,
            no_hex_short: false,
            newline_between_rules: false,
            no_newline_between_rules: false,
            html_attribute_wrap: None,
            html_attribute_wrap_threshold: None,
            bracket_spacing: false,
            no_bracket_spacing: false,
            object_curly_newline: false,
            no_object_curly_newline: false,
            array_bracket_newline: false,
            no_array_bracket_newline: false,
            quote_props: None,
            single_attribute_per_line: false,
            no_single_attribute_per_line: false,
            operator_linebreak: None,
            brace_style: None,
            type_annotation_spacing: false,
            no_type_annotation_spacing: false,
            declaration_colon_space: false,
            no_declaration_colon_space: false,
            single_line_rule: false,
            no_single_line_rule: false,
            selector_list_newline: false,
            no_selector_list_newline: false,
            value_list_newline: false,
            no_value_list_newline: false,
            function_parentheses_space: false,
            no_function_parentheses_space: false,
            css_quote_style: None,
            no_eol_semicolon: false,
            eol_semicolon: false,
            color_function_notation: None,
            shorthand_property: false,
            no_shorthand_property: false,
            json_trailing_comma: false,
            no_json_trailing_comma: false,
            json_sort_keys: false,
            no_json_sort_keys: false,
            json_single_line_threshold: None,
            html_void_style: None,
            html_quote_style: None,
            html_indent_inner: false,
            no_html_indent_inner: false,
            html_indent_script_style: false,
            no_html_indent_script_style: false,
            html_single_line_element: false,
            no_html_single_line_element: false,
            html_sort_attributes: false,
            no_html_sort_attributes: false,
            html_self_closing_tag: false,
            no_html_self_closing_tag: false,
            html_blank_line_between_blocks: false,
            no_html_blank_line_between_blocks: false,
            html_max_attributes_per_line: None,
            yaml_quote_style: None,
            yaml_bracket_spacing: false,
            no_yaml_bracket_spacing: false,
            yaml_trailing_comma: false,
            no_yaml_trailing_comma: false,
            yaml_sort_keys: false,
            no_yaml_sort_keys: false,
            yaml_flow_sequence: false,
            no_yaml_flow_sequence: false,
            yaml_flow_mapping: false,
            no_yaml_flow_mapping: false,
            yaml_document_start: false,
            no_yaml_document_start: false,
            yaml_document_end: false,
            no_yaml_document_end: false,
            toml_trailing_comma: false,
            no_toml_trailing_comma: false,
            toml_sort_keys: false,
            no_toml_sort_keys: false,
            toml_inline_table_expand: false,
            no_toml_inline_table_expand: false,
            toml_array_auto_expand: false,
            no_toml_array_auto_expand: false,
            toml_array_auto_collapse: false,
            no_toml_array_auto_collapse: false,
            toml_compact_arrays: false,
            no_toml_compact_arrays: false,
            toml_blank_lines_between_tables: false,
            no_toml_blank_lines_between_tables: false,
            python_quote_style: None,
            python_trailing_comma: false,
            no_python_trailing_comma: false,
            python_magic_trailing_comma: false,
            no_python_magic_trailing_comma: false,
            python_blank_lines_after_imports: None,
            python_blank_lines_between_methods: None,
            python_blank_lines_between_top_level: None,
            ini_space_around_equals: false,
            no_ini_space_around_equals: false,
            ini_sort_sections: false,
            no_ini_sort_sections: false,
            ini_sort_keys: false,
            no_ini_sort_keys: false,
            ini_blank_lines_between_sections: None,
            ini_comment_style: None,
            vue_indent_script_and_style: false,
            no_vue_indent_script_and_style: false,
            vue_component_order: None,
            vue_block_spacing: false,
            no_vue_block_spacing: false,
        }
    }

    #[test]
    fn test_formatter_dispatch() {
        assert!(formatter_for_ext("json").is_ok());
        assert!(formatter_for_ext("json5").is_ok());
        assert!(formatter_for_ext("jsonc").is_ok());
        assert!(formatter_for_ext("css").is_ok());
        assert!(formatter_for_ext("js").is_ok());
        assert!(formatter_for_ext("mjs").is_ok());
        assert!(formatter_for_ext("cjs").is_ok());
        assert!(formatter_for_ext("ts").is_ok());
        assert!(formatter_for_ext("jsx").is_ok());
        assert!(formatter_for_ext("tsx").is_ok());
        assert!(formatter_for_ext("flow").is_ok());
        assert!(formatter_for_ext("scss").is_ok());
        assert!(formatter_for_ext("less").is_ok());
        assert!(formatter_for_ext("toml").is_ok());
        assert!(formatter_for_ext("yaml").is_ok());
        assert!(formatter_for_ext("yml").is_ok());
        assert!(formatter_for_ext("ini").is_ok());
        assert!(formatter_for_ext("py").is_ok());
        assert!(formatter_for_ext("html").is_ok());
        assert!(formatter_for_ext("xml").is_ok());
        assert!(formatter_for_ext("htm").is_ok());
        assert!(formatter_for_ext("vue").is_ok());
        assert!(formatter_for_ext("unknown").is_err());
    }

    #[test]
    fn test_post_process_trim_trailing_whitespace() {
        let config = FormatConfig {
            trim_trailing_whitespace: Some(true),
            insert_final_newline: Some(true),
            ..FormatConfig::default()
        };
        let input = "hello   \n  world  \n".to_string();
        let result = post_process(input, &config, "\n");
        assert_eq!(result, "hello\n  world\n");
    }

    #[test]
    fn test_post_process_insert_final_newline() {
        let with = FormatConfig {
            insert_final_newline: Some(true),
            ..FormatConfig::default()
        };
        let without = FormatConfig {
            insert_final_newline: Some(false),
            ..FormatConfig::default()
        };

        assert_eq!(post_process("hello".to_string(), &with, "\n"), "hello\n");
        assert_eq!(post_process("hello\n".to_string(), &without, "\n"), "hello");
    }

    #[test]
    fn test_post_process_crlf() {
        let config = FormatConfig {
            trim_trailing_whitespace: Some(true),
            insert_final_newline: Some(true),
            ..FormatConfig::default()
        };
        let input = "hello   \r\n  world  \r\n".to_string();
        let result = post_process(input, &config, "\r\n");
        assert_eq!(result, "hello\r\n  world\r\n");
    }

    #[test]
    fn test_cli_build_config_overrides_common_fields() {
        let mut cli = base_cli();
        cli.indent_style = Some("tab".to_string());
        cli.indent_size = Some(4);
        cli.tab_width = Some(8);
        cli.line_ending = Some("crlf".to_string());
        cli.no_trim_trailing_whitespace = true;
        cli.insert_final_newline = true;
        cli.max_line_length = Some("100".to_string());

        let config = cli.build_config_overrides();
        assert_eq!(config.indent_style, Some(reformat_core::formatter::IndentStyle::Tab));
        assert_eq!(config.indent_size, Some(4));
        assert_eq!(config.tab_width, Some(8));
        assert_eq!(config.line_ending, Some(LineEnding::CrLf));
        assert_eq!(config.trim_trailing_whitespace, Some(false));
        assert_eq!(config.insert_final_newline, Some(true));
        assert_eq!(config.max_line_length, Some(100));
    }

    #[test]
    fn test_cli_build_config_overrides_language_options_and_aliases() {
        let mut cli = base_cli();
        cli.no_semicolons = true;
        cli.quote_style = Some("single".to_string());
        cli.brace_style = Some("stroustrup".to_string());
        cli.declaration_colon_space = true;
        cli.no_eol_semicolon = true;
        cli.json_sort_keys = true;

        let config = cli.build_config_overrides();
        assert_eq!(config.language_option("semicolons"), Some("false"));
        assert_eq!(config.language_option("quote_style"), Some("single"));
        assert_eq!(config.language_option("brace_style"), Some("stroustrup"));
        assert_eq!(config.language_option("css_declaration_colon_space"), Some("true"));
        assert_eq!(config.language_option("css_no_eol_semicolon"), Some("true"));
        assert_eq!(config.language_option("json_sort_keys"), Some("true"));
    }

    #[test]
    fn test_cli_build_config_overrides_mixed_language_groups() {
        let mut cli = base_cli();
        cli.html_attribute_wrap = Some("always".to_string());
        cli.html_max_attributes_per_line = Some(2);
        cli.vue_component_order = Some("script-first".to_string());
        cli.no_vue_block_spacing = true;
        cli.ini_comment_style = Some("hash".to_string());
        cli.python_blank_lines_after_imports = Some(2);

        let config = cli.build_config_overrides();
        assert_eq!(config.language_option("html_attribute_wrap"), Some("always"));
        assert_eq!(config.language_option("html_max_attributes_per_line"), Some("2"));
        assert_eq!(config.language_option("vue_component_order"), Some("script-first"));
        assert_eq!(config.language_option("vue_block_spacing"), Some("false"));
        assert_eq!(config.language_option("ini_comment_style"), Some("hash"));
        assert_eq!(config.language_option("python_blank_lines_after_imports"), Some("2"));
    }
}
