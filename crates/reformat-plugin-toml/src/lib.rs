use anyhow::{Result, anyhow};
use tree_sitter::{Node, Parser};

use reformat_api::formatter::config_from_options;
use reformat_api::formatter::{FormatConfig, Formatter, IndentStyle, Language, LineEnding};
use reformat_api::{
    ExecutionMode, FormatOutput, LanguageDescriptor, PLUGIN_API_VERSION, PluginError,
    PluginMetadata, PluginRequest, PluginResponse,
};

pub struct TomlFormatter;

// ---------------------------------------------------------------------------
// TomlCtx – bundles resolved config for internal helpers
// ---------------------------------------------------------------------------

struct TomlCtx {
    indent: usize,
    nl: LineEnding,
    tab: bool,
    mode: ExecutionMode,
    trailing_comma: bool,
    sort_keys: bool,
    inline_table_expand: bool,
    array_auto_expand: bool,
    array_auto_collapse: bool,
    compact_arrays: bool,
    blank_lines_between_tables: bool,
}

impl TomlCtx {
    fn from_config(config: &FormatConfig, source: &[u8], mode: ExecutionMode) -> Self {
        TomlCtx {
            indent: config.indent_size.unwrap_or(2),
            nl: config
                .line_ending
                .or_else(|| detect_line_ending(source))
                .unwrap_or(LineEnding::Lf),
            tab: config.indent_style == Some(IndentStyle::Tab),
            mode,
            trailing_comma: parse_bool_option(config, "toml_trailing_comma").unwrap_or(true),
            sort_keys: parse_bool_option(config, "toml_sort_keys").unwrap_or(false),
            inline_table_expand: parse_bool_option(config, "toml_inline_table_expand")
                .unwrap_or(false),
            array_auto_expand: parse_bool_option(config, "toml_array_auto_expand").unwrap_or(true),
            array_auto_collapse: parse_bool_option(config, "toml_array_auto_collapse")
                .unwrap_or(false),
            compact_arrays: parse_bool_option(config, "toml_compact_arrays").unwrap_or(false),
            blank_lines_between_tables: parse_bool_option(
                config,
                "toml_blank_lines_between_tables",
            )
            .unwrap_or(true),
        }
    }
}

fn parse_bool_option(config: &FormatConfig, key: &str) -> Option<bool> {
    match config.language_option(key) {
        Some("true") => Some(true),
        Some("false") => Some(false),
        _ => None,
    }
}

fn detect_line_ending(source: &[u8]) -> Option<LineEnding> {
    for i in 0..source.len() {
        if source[i] == b'\n' {
            if i > 0 && source[i - 1] == b'\r' {
                return Some(LineEnding::CrLf);
            }
            return Some(LineEnding::Lf);
        }
    }
    None
}

impl Formatter for TomlFormatter {
    fn format(&self, source: &str, config: &FormatConfig) -> Result<String> {
        format_with_mode(source, config, ExecutionMode::Strict)
    }
}

fn format_with_mode(source: &str, config: &FormatConfig, mode: ExecutionMode) -> Result<String> {
    let mut parser = Parser::new();
    parser.set_language(&tree_sitter_toml_ng::language())?;
    let tree = parser
        .parse(source, None)
        .ok_or_else(|| anyhow!("Failed to parse TOML"))?;
    let root = tree.root_node();

    if root.has_error() && mode == ExecutionMode::Strict {
        return Err(anyhow!("TOML contains syntax errors"));
    }

    let ctx = TomlCtx::from_config(config, source.as_bytes(), mode);

    let mut output = String::with_capacity(source.len());
    format_document(&root, source.as_bytes(), &ctx, &mut output);
    if !output.ends_with(ctx.nl.as_str()) {
        output.push_str(ctx.nl.as_str());
    }
    Ok(output)
}

fn contains_error_descendant(node: &Node) -> bool {
    if node.has_error() || node.is_missing() {
        return true;
    }

    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if contains_error_descendant(&child) {
            return true;
        }
    }

    false
}

fn should_preserve_raw(node: &Node, ctx: &TomlCtx) -> bool {
    ctx.mode == ExecutionMode::Editor && contains_error_descendant(node)
}

fn push_raw_node(node: &Node, src: &[u8], out: &mut String) {
    out.push_str(node.utf8_text(src).unwrap());
}

fn ind(size: usize, depth: usize, tab: bool) -> String {
    if tab {
        "\t".repeat(depth)
    } else {
        " ".repeat(size * depth)
    }
}

// ---------------------------------------------------------------------------
// Document
// ---------------------------------------------------------------------------

fn format_document(node: &Node, src: &[u8], ctx: &TomlCtx, out: &mut String) {
    let mut cursor = node.walk();
    let children: Vec<Node> = node.named_children(&mut cursor).collect();

    for (i, child) in children.iter().enumerate() {
        if should_preserve_raw(child, ctx) {
            out.push_str(child.utf8_text(src).unwrap());
            if !out.ends_with(ctx.nl.as_str()) {
                out.push_str(ctx.nl.as_str());
            }
            continue;
        }

        if i > 0 {
            let prev = &children[i - 1];
            let needs_blank = is_section(child) || is_section(prev);
            if needs_blank && ctx.blank_lines_between_tables {
                out.push_str(ctx.nl.as_str());
            }
        }
        match child.kind() {
            "table" => format_table(child, src, ctx, out),
            "table_array_element" => format_table_array(child, src, ctx, out),
            "pair" => {
                format_pair(child, src, ctx, out, 0);
                out.push_str(ctx.nl.as_str());
            }
            "comment" => {
                out.push_str(child.utf8_text(src).unwrap().trim());
                out.push_str(ctx.nl.as_str());
            }
            _ => {
                out.push_str(child.utf8_text(src).unwrap().trim());
                out.push_str(ctx.nl.as_str());
            }
        }
    }
}

fn is_section(node: &Node) -> bool {
    matches!(node.kind(), "table" | "table_array_element")
}

// ---------------------------------------------------------------------------
// Table [key]
// ---------------------------------------------------------------------------

fn format_table(node: &Node, src: &[u8], ctx: &TomlCtx, out: &mut String) {
    if should_preserve_raw(node, ctx) {
        push_raw_node(node, src, out);
        return;
    }

    // Output header: [key]
    out.push('[');
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        match child.kind() {
            "bare_key" | "quoted_key" | "dotted_key" => {
                format_key(&child, src, out);
                break;
            }
            _ => {}
        }
    }
    out.push(']');
    out.push_str(ctx.nl.as_str());

    // Collect pairs and comments
    let mut cursor2 = node.walk();
    let entries: Vec<Node> = node
        .named_children(&mut cursor2)
        .filter(|n| n.kind() == "pair" || n.kind() == "comment")
        .collect();

    if ctx.sort_keys {
        // Separate pairs and comments; sort pairs by key text, then output
        let mut pairs: Vec<Node> = entries
            .iter()
            .filter(|n| n.kind() == "pair")
            .copied()
            .collect();
        let comments: Vec<Node> = entries
            .iter()
            .filter(|n| n.kind() == "comment")
            .copied()
            .collect();

        pairs.sort_by(|a, b| {
            let ka = a
                .child(0)
                .map(|k| k.utf8_text(src).unwrap_or(""))
                .unwrap_or("");
            let kb = b
                .child(0)
                .map(|k| k.utf8_text(src).unwrap_or(""))
                .unwrap_or("");
            ka.cmp(kb)
        });

        // Output comments first (they were before the pairs), then sorted pairs
        for c in &comments {
            out.push_str(c.utf8_text(src).unwrap().trim());
            out.push_str(ctx.nl.as_str());
        }
        for pair in &pairs {
            format_pair(pair, src, ctx, out, 0);
            out.push_str(ctx.nl.as_str());
        }
    } else {
        for child in &entries {
            match child.kind() {
                "pair" => {
                    if should_preserve_raw(child, ctx) {
                        out.push_str(child.utf8_text(src).unwrap());
                        if !out.ends_with(ctx.nl.as_str()) {
                            out.push_str(ctx.nl.as_str());
                        }
                        continue;
                    }
                    format_pair(child, src, ctx, out, 0);
                    out.push_str(ctx.nl.as_str());
                }
                "comment" => {
                    out.push_str(child.utf8_text(src).unwrap().trim());
                    out.push_str(ctx.nl.as_str());
                }
                _ => {}
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Table array [[key]]
// ---------------------------------------------------------------------------

fn format_table_array(node: &Node, src: &[u8], ctx: &TomlCtx, out: &mut String) {
    if should_preserve_raw(node, ctx) {
        push_raw_node(node, src, out);
        return;
    }

    // Output header: [[key]]
    out.push_str("[[");
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        match child.kind() {
            "bare_key" | "quoted_key" | "dotted_key" => {
                format_key(&child, src, out);
                break;
            }
            _ => {}
        }
    }
    out.push_str("]]");
    out.push_str(ctx.nl.as_str());

    // Collect pairs and comments
    let mut cursor2 = node.walk();
    let entries: Vec<Node> = node
        .named_children(&mut cursor2)
        .filter(|n| n.kind() == "pair" || n.kind() == "comment")
        .collect();

    if ctx.sort_keys {
        let mut pairs: Vec<Node> = entries
            .iter()
            .filter(|n| n.kind() == "pair")
            .copied()
            .collect();
        let comments: Vec<Node> = entries
            .iter()
            .filter(|n| n.kind() == "comment")
            .copied()
            .collect();

        pairs.sort_by(|a, b| {
            let ka = a
                .child(0)
                .map(|k| k.utf8_text(src).unwrap_or(""))
                .unwrap_or("");
            let kb = b
                .child(0)
                .map(|k| k.utf8_text(src).unwrap_or(""))
                .unwrap_or("");
            ka.cmp(kb)
        });

        for c in &comments {
            out.push_str(c.utf8_text(src).unwrap().trim());
            out.push_str(ctx.nl.as_str());
        }
        for pair in &pairs {
            format_pair(pair, src, ctx, out, 0);
            out.push_str(ctx.nl.as_str());
        }
    } else {
        for child in &entries {
            match child.kind() {
                "pair" => {
                    if should_preserve_raw(child, ctx) {
                        out.push_str(child.utf8_text(src).unwrap());
                        if !out.ends_with(ctx.nl.as_str()) {
                            out.push_str(ctx.nl.as_str());
                        }
                        continue;
                    }
                    format_pair(child, src, ctx, out, 0);
                    out.push_str(ctx.nl.as_str());
                }
                "comment" => {
                    out.push_str(child.utf8_text(src).unwrap().trim());
                    out.push_str(ctx.nl.as_str());
                }
                _ => {}
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Pair: key = value
// ---------------------------------------------------------------------------

fn format_pair(node: &Node, src: &[u8], ctx: &TomlCtx, out: &mut String, depth: usize) {
    if should_preserve_raw(node, ctx) {
        push_raw_node(node, src, out);
        return;
    }

    // child(0) = key, child(1) = "=", child(2) = value (no field names in toml-ng)
    if let Some(key) = node.child(0) {
        format_key(&key, src, out);
    }
    out.push_str(" = ");
    if let Some(value) = node.child(2) {
        format_value(&value, src, ctx, out, depth);
    }

    // Inline comment (4th child if present)
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        if child.kind() == "comment" {
            out.push_str("  ");
            out.push_str(child.utf8_text(src).unwrap().trim());
        }
    }
}

// ---------------------------------------------------------------------------
// Key
// ---------------------------------------------------------------------------

fn format_key(node: &Node, src: &[u8], out: &mut String) {
    // bare_key, quoted_key, dotted_key — preserve as-is
    out.push_str(node.utf8_text(src).unwrap().trim());
}

// ---------------------------------------------------------------------------
// Value dispatcher
// ---------------------------------------------------------------------------

fn format_value(node: &Node, src: &[u8], ctx: &TomlCtx, out: &mut String, depth: usize) {
    match node.kind() {
        "array" => format_array(node, src, ctx, out, depth),
        "inline_table" => format_inline_table(node, src, ctx, out, depth),
        // All other values (string, integer, float, boolean, dates, etc.) — preserve as-is
        _ => out.push_str(node.utf8_text(src).unwrap()),
    }
}

// ---------------------------------------------------------------------------
// Array
// ---------------------------------------------------------------------------

fn format_array(node: &Node, src: &[u8], ctx: &TomlCtx, out: &mut String, depth: usize) {
    let mut cursor = node.walk();
    let elements: Vec<Node> = node
        .named_children(&mut cursor)
        .filter(|n| n.kind() != "comment")
        .collect();

    if elements.is_empty() {
        out.push_str("[]");
        return;
    }

    // Determine whether the source array was multi-line
    let source_is_multiline = {
        let start_row = node.start_position().row;
        let end_row = node.end_position().row;
        end_row > start_row
    };

    // Decide whether to expand
    let should_expand = if ctx.array_auto_collapse && source_is_multiline {
        // When auto_collapse is on, collapse short multi-line arrays to inline
        // Still expand if >3 elements or nested structures
        elements.len() > 3
            || elements
                .iter()
                .any(|e| matches!(e.kind(), "array" | "inline_table"))
    } else if ctx.array_auto_expand {
        elements.len() > 3
            || elements
                .iter()
                .any(|e| matches!(e.kind(), "array" | "inline_table"))
    } else {
        // Without auto_expand, only expand if source was already multi-line
        source_is_multiline
    };

    if should_expand {
        out.push('[');
        out.push_str(ctx.nl.as_str());
        let inner = ind(ctx.indent, depth + 1, ctx.tab);
        let outer = ind(ctx.indent, depth, ctx.tab);

        for (i, elem) in elements.iter().enumerate() {
            out.push_str(&inner);
            format_value(elem, src, ctx, out, depth + 1);
            if i < elements.len() - 1 {
                out.push(',');
            } else if ctx.trailing_comma {
                out.push(',');
            }
            out.push_str(ctx.nl.as_str());
        }

        out.push_str(&outer);
        out.push(']');
    } else {
        out.push('[');
        for (i, elem) in elements.iter().enumerate() {
            if i > 0 {
                if ctx.compact_arrays {
                    out.push(',');
                } else {
                    out.push_str(", ");
                }
            }
            format_value(elem, src, ctx, out, depth);
        }
        out.push(']');
    }
}

// ---------------------------------------------------------------------------
// Inline table
// ---------------------------------------------------------------------------

fn format_inline_table(node: &Node, src: &[u8], ctx: &TomlCtx, out: &mut String, depth: usize) {
    let mut cursor = node.walk();
    let pairs: Vec<Node> = node
        .named_children(&mut cursor)
        .filter(|n| n.kind() == "pair")
        .collect();

    if ctx.inline_table_expand && !pairs.is_empty() {
        // Expand to multi-line key = value pairs (not a [table] header, just
        // indented pairs). This is useful inside arrays of inline tables.
        out.push('{');
        out.push_str(ctx.nl.as_str());
        let inner = ind(ctx.indent, depth + 1, ctx.tab);
        let outer = ind(ctx.indent, depth, ctx.tab);

        for (i, pair) in pairs.iter().enumerate() {
            out.push_str(&inner);
            format_pair(pair, src, ctx, out, depth + 1);
            if i < pairs.len() - 1 {
                out.push(',');
            } else if ctx.trailing_comma {
                out.push(',');
            }
            out.push_str(ctx.nl.as_str());
        }

        out.push_str(&outer);
        out.push('}');
    } else {
        out.push_str("{ ");
        for (i, pair) in pairs.iter().enumerate() {
            if i > 0 {
                out.push_str(", ");
            }
            format_pair(pair, src, ctx, out, depth);
        }
        out.push_str(" }");
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use reformat_api::formatter::FormatConfig;

    fn fmt(input: &str) -> String {
        let f = TomlFormatter;
        let config = FormatConfig::default();
        f.format(input, &config).unwrap()
    }

    // --- Simple key-value pairs ---

    #[test]
    fn test_string_value() {
        assert_eq!(fmt("name=\"reformat\""), "name = \"reformat\"\n");
    }

    #[test]
    fn test_integer_value() {
        assert_eq!(fmt("port=8080"), "port = 8080\n");
    }

    #[test]
    fn test_float_value() {
        assert_eq!(fmt("pi=3.14"), "pi = 3.14\n");
    }

    #[test]
    fn test_boolean_value() {
        assert_eq!(fmt("enabled=true"), "enabled = true\n");
    }

    #[test]
    fn test_date_value() {
        assert_eq!(fmt("date=2024-01-01"), "date = 2024-01-01\n");
    }

    #[test]
    fn test_spacing_around_equals() {
        assert_eq!(fmt("name  =   \"reformat\""), "name = \"reformat\"\n");
    }

    // --- Tables ---

    #[test]
    fn test_table() {
        let input = "[package]\nname=\"reformat\"\nversion=\"0.1.0\"";
        let expected = "[package]\nname = \"reformat\"\nversion = \"0.1.0\"\n";
        assert_eq!(fmt(input), expected);
    }

    #[test]
    fn test_nested_table() {
        let input = "[workspace.dependencies]\ntree-sitter=\"0.22\"";
        let expected = "[workspace.dependencies]\ntree-sitter = \"0.22\"\n";
        assert_eq!(fmt(input), expected);
    }

    #[test]
    fn test_blank_line_between_tables() {
        let input = "[package]\nname=\"foo\"\n[dependencies]\nbar=\"1.0\"";
        let expected = "[package]\nname = \"foo\"\n\n[dependencies]\nbar = \"1.0\"\n";
        assert_eq!(fmt(input), expected);
    }

    // --- Table array ---

    #[test]
    fn test_table_array() {
        let input = "[[bin]]\nname=\"reformat\"\npath=\"src/main.rs\"";
        let expected = "[[bin]]\nname = \"reformat\"\npath = \"src/main.rs\"\n";
        assert_eq!(fmt(input), expected);
    }

    // --- Arrays ---

    #[test]
    fn test_short_array_inline() {
        assert_eq!(
            fmt("members=[\"a\",\"b\",\"c\"]"),
            "members = [\"a\", \"b\", \"c\"]\n"
        );
    }

    #[test]
    fn test_long_array_expanded() {
        assert_eq!(
            fmt("items=[1,2,3,4]"),
            "items = [\n  1,\n  2,\n  3,\n  4,\n]\n"
        );
    }

    #[test]
    fn test_empty_array() {
        assert_eq!(fmt("items=[]"), "items = []\n");
    }

    // --- Inline table ---

    #[test]
    fn test_inline_table() {
        assert_eq!(
            fmt("clap={version=\"4.0\",features=[\"derive\"]}"),
            "clap = { version = \"4.0\", features = [\"derive\"] }\n"
        );
    }

    // --- Dotted keys ---

    #[test]
    fn test_dotted_key() {
        assert_eq!(fmt("a.b.c=1"), "a.b.c = 1\n");
    }

    // --- Comments ---

    #[test]
    fn test_top_level_comment() {
        let input = "# This is a comment\nkey=\"value\"";
        let expected = "# This is a comment\nkey = \"value\"\n";
        assert_eq!(fmt(input), expected);
    }

    #[test]
    fn test_inline_comment() {
        let input = "key=\"value\"  # inline comment";
        let expected = "key = \"value\"  # inline comment\n";
        assert_eq!(fmt(input), expected);
    }

    // --- Multi-line string ---

    #[test]
    fn test_multiline_string() {
        let input = "desc=\"\"\"\nA multi-line\nstring\n\"\"\"";
        let expected = "desc = \"\"\"\nA multi-line\nstring\n\"\"\"\n";
        assert_eq!(fmt(input), expected);
    }

    // --- Whitespace normalization ---

    #[test]
    fn test_normalize_whitespace() {
        let input = "name  =   \"reformat\"\n  version  =  \"0.1.0\"";
        let expected = "name = \"reformat\"\nversion = \"0.1.0\"\n";
        assert_eq!(fmt(input), expected);
    }

    // --- Parse error ---

    #[test]
    fn test_parse_error() {
        let f = TomlFormatter;
        let config = FormatConfig::default();
        assert!(f.format("[[[invalid", &config).is_err());
    }

    // --- Idempotent ---

    #[test]
    fn test_idempotent() {
        let input = "[package]\nname=\"reformat\"\nversion=\"0.1.0\"\n\n[dependencies]\nbar={version=\"1.0\",features=[\"a\",\"b\"]}";
        let first = fmt(input);
        let second = fmt(&first);
        assert_eq!(first, second);
    }

    // --- CRLF ---

    #[test]
    fn test_crlf() {
        let f = TomlFormatter;
        let config = FormatConfig::default();
        let result = f
            .format("name = \"reformat\"\r\nversion = \"0.1.0\"\r\n", &config)
            .unwrap();
        assert!(result.contains("\r\n"));
    }

    // --- Multiple pairs ---

    #[test]
    fn test_multiple_pairs() {
        let input = "a=1\nb=2\nc=3";
        let expected = "a = 1\nb = 2\nc = 3\n";
        assert_eq!(fmt(input), expected);
    }

    // --- Blank line between pair and table ---

    #[test]
    fn test_blank_line_before_table() {
        let input = "name=\"foo\"\n[package]\nversion=\"1.0\"";
        let expected = "name = \"foo\"\n\n[package]\nversion = \"1.0\"\n";
        assert_eq!(fmt(input), expected);
    }

    // --- Config: indent_size ---

    fn fmt_with(config: FormatConfig, input: &str) -> String {
        let f = TomlFormatter;
        f.format(input, &config).unwrap()
    }

    fn toml_config(options: &[(&str, &str)]) -> FormatConfig {
        let mut config = FormatConfig::default();
        for (key, value) in options {
            config.set_language_option(*key, *value);
        }
        config
    }

    #[test]
    fn test_config_indent_size_4_array() {
        let config = FormatConfig {
            indent_size: Some(4),
            ..FormatConfig::default()
        };
        assert_eq!(
            fmt_with(config, "items=[1,2,3,4]"),
            "items = [\n    1,\n    2,\n    3,\n    4,\n]\n"
        );
    }

    #[test]
    fn test_config_indent_size_2_array() {
        let config = FormatConfig {
            indent_size: Some(2),
            ..FormatConfig::default()
        };
        assert_eq!(
            fmt_with(config, "items=[1,2,3,4]"),
            "items = [\n  1,\n  2,\n  3,\n  4,\n]\n"
        );
    }

    // --- Config: indent_style (tab) ---

    #[test]
    fn test_config_indent_tab_array() {
        let config = FormatConfig {
            indent_style: Some(reformat_api::formatter::IndentStyle::Tab),
            ..FormatConfig::default()
        };
        assert_eq!(
            fmt_with(config, "items=[1,2,3,4]"),
            "items = [\n\t1,\n\t2,\n\t3,\n\t4,\n]\n"
        );
    }

    // --- Config: line_ending ---

    #[test]
    fn test_config_line_ending_crlf() {
        let config = FormatConfig {
            line_ending: Some(reformat_api::formatter::LineEnding::CrLf),
            ..FormatConfig::default()
        };
        let result = fmt_with(config, "[package]\nname=\"foo\"");
        assert_eq!(result, "[package]\r\nname = \"foo\"\r\n");
    }

    #[test]
    fn test_config_line_ending_lf_override() {
        let config = FormatConfig {
            line_ending: Some(reformat_api::formatter::LineEnding::Lf),
            ..FormatConfig::default()
        };
        let result = fmt_with(config, "[package]\r\nname=\"foo\"\r\n");
        assert!(!result.contains("\r\n"));
    }

    // --- Config: combined ---

    #[test]
    fn test_config_combined_tab_crlf_array() {
        let config = FormatConfig {
            indent_style: Some(reformat_api::formatter::IndentStyle::Tab),
            line_ending: Some(reformat_api::formatter::LineEnding::CrLf),
            ..FormatConfig::default()
        };
        assert_eq!(
            fmt_with(config, "items=[1,2,3,4]"),
            "items = [\r\n\t1,\r\n\t2,\r\n\t3,\r\n\t4,\r\n]\r\n"
        );
    }

    // -----------------------------------------------------------------------
    // New config tests: trailing_comma, sort_keys, blank_lines_between_tables
    // -----------------------------------------------------------------------

    #[test]
    fn test_toml_no_trailing_comma() {
        let config = toml_config(&[("toml_trailing_comma", "false")]);
        // 4 elements => expanded array, but last element should NOT have trailing comma
        let result = fmt_with(config, "items = [1, 2, 3, 4]");
        assert_eq!(result, "items = [\n  1,\n  2,\n  3,\n  4\n]\n");
        // Verify the last element line does NOT end with a comma
        assert!(!result.contains("4,"));
    }

    #[test]
    fn test_toml_sort_keys() {
        let config = toml_config(&[("toml_sort_keys", "true")]);
        let input = "[package]\nversion = \"0.1.0\"\nname = \"reformat\"\nedition = \"2021\"";
        let result = fmt_with(config, input);
        assert_eq!(
            result,
            "[package]\nedition = \"2021\"\nname = \"reformat\"\nversion = \"0.1.0\"\n"
        );
    }

    #[test]
    fn test_toml_no_blank_between_tables() {
        let config = toml_config(&[("toml_blank_lines_between_tables", "false")]);
        let input = "[package]\nname = \"foo\"\n\n[dependencies]\nbar = \"1.0\"";
        let result = fmt_with(config, input);
        // Should have NO blank line between the two tables
        assert_eq!(
            result,
            "[package]\nname = \"foo\"\n[dependencies]\nbar = \"1.0\"\n"
        );
        assert!(!result.contains("\n\n"));
    }
}

pub fn toml_plugin_metadata() -> PluginMetadata {
    let mut supported_options = reformat_api::formatter::common_option_descriptors();
    supported_options.extend([
        reformat_api::formatter::bool_option("toml_trailing_comma"),
        reformat_api::formatter::bool_option("toml_sort_keys"),
        reformat_api::formatter::bool_option("toml_inline_table_expand"),
        reformat_api::formatter::bool_option("toml_array_auto_expand"),
        reformat_api::formatter::bool_option("toml_array_auto_collapse"),
        reformat_api::formatter::bool_option("toml_compact_arrays"),
        reformat_api::formatter::bool_option("toml_blank_lines_between_tables"),
    ]);

    PluginMetadata {
        name: "reformat-plugin-toml".into(),
        version: env!("CARGO_PKG_VERSION").into(),
        api_version: PLUGIN_API_VERSION,
        languages: vec![LanguageDescriptor {
            name: "toml".into(),
            extensions: vec!["toml".into()],
        }],
        supported_options,
    }
}

pub fn toml_plugin_run(request: PluginRequest) -> PluginResponse {
    let source = match request.task.source_utf8() {
        Ok(source) => source,
        Err(error) => return PluginResponse::Error(error),
    };
    let config = match config_from_options(Language::Toml, &request.task.task.options) {
        Ok(config) => config,
        Err(error) => return PluginResponse::Error(PluginError::new(error)),
    };

    match format_with_mode(source, &config, request.task.task.mode) {
        Ok(code) => PluginResponse::Done(FormatOutput::from(code)),
        Err(error) => PluginResponse::Error(PluginError::new(error.to_string())),
    }
}

reformat_api::export_plugin!(toml_plugin_metadata, toml_plugin_run);

#[cfg(test)]
mod plugin_tests {
    use reformat_api::{ContentRef, FormatTask, PluginResponse, ResolvedTask};

    use super::*;

    #[test]
    fn metadata_declares_toml_language() {
        let metadata = toml_plugin_metadata();

        assert_eq!(metadata.name, "reformat-plugin-toml");
        assert_eq!(metadata.languages[0].name, "toml");
    }

    #[test]
    fn plugin_formats_toml_with_common_and_language_options() {
        let response = toml_plugin_run(reformat_api::PluginRequest {
            task: ResolvedTask {
                task: FormatTask {
                    task_id: 1,
                    parent_task_id: None,
                    slot: None,
                    language: "toml".into(),
                    mode: reformat_api::ExecutionMode::Strict,
                    filepath: Some("test.toml".into()),
                    source_ref: ContentRef {
                        content_id: 1,
                        start: 0,
                        end: 11,
                    },
                    options: serde_json::json!({
                        "indent_size": "4",
                        "toml_sort_keys": "true"
                    }),
                },
                source: "[package]\nversion = \"0.1.0\"\nname = \"reformat\"\nedition = \"2021\""
                    .into(),
            },
            child_results: Vec::new(),
        });

        match response {
            PluginResponse::Done(output) => {
                assert_eq!(
                    output.code_utf8().unwrap(),
                    "[package]\nedition = \"2021\"\nname = \"reformat\"\nversion = \"0.1.0\"\n"
                );
            }
            PluginResponse::Spawn(_) => panic!("toml plugin should not spawn child tasks"),
            PluginResponse::Error(error) => panic!("unexpected plugin error: {}", error.message),
        }
    }

    #[test]
    fn plugin_formats_valid_prefix_and_preserves_invalid_suffix_in_editor_mode() {
        let response = toml_plugin_run(reformat_api::PluginRequest {
            task: ResolvedTask {
                task: FormatTask {
                    task_id: 1,
                    parent_task_id: None,
                    slot: None,
                    language: "toml".into(),
                    mode: reformat_api::ExecutionMode::Editor,
                    filepath: Some("test.toml".into()),
                    source_ref: ContentRef {
                        content_id: 1,
                        start: 0,
                        end: 22,
                    },
                    options: serde_json::Value::Null,
                },
                source: b"name = \"reformat\"\nvalue = [".to_vec(),
            },
            child_results: Vec::new(),
        });

        match response {
            PluginResponse::Done(output) => {
                assert_eq!(
                    output.code_utf8().unwrap(),
                    "name = \"reformat\"\nvalue = [\n"
                );
            }
            PluginResponse::Spawn(_) => panic!("toml plugin should not spawn child tasks"),
            PluginResponse::Error(error) => panic!("unexpected plugin error: {}", error.message),
        }
    }
}
