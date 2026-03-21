use anyhow::{Result, anyhow};
use tree_sitter::{Node, Parser};

use reformat_api::formatter::config_from_options;
use reformat_api::formatter::{FormatConfig, Formatter, IndentStyle, Language, LineEnding};
use reformat_api::{
    ExecutionMode, FormatOutput, LanguageDescriptor, PLUGIN_API_VERSION, PluginError,
    PluginMetadata, PluginRequest, PluginResponse,
};

pub struct JsonFormatter;
pub struct Json5Formatter;
pub struct JsoncFormatter;

mod json5_language {
    use tree_sitter::Language;

    unsafe extern "C" {
        fn tree_sitter_json5() -> Language;
    }

    pub fn language() -> Language {
        unsafe { tree_sitter_json5() }
    }
}

/// Extra JSON-specific options extracted from FormatConfig.
#[derive(Clone, Copy)]
struct JsonOpts {
    trailing_comma: bool,
    sort_keys: bool,
    single_line_threshold: usize, // 0 = off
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

fn resolve_indent(config: &FormatConfig) -> usize {
    config.indent_size.unwrap_or(2)
}

fn resolve_line_ending(config: &FormatConfig, source: &[u8]) -> LineEnding {
    config
        .line_ending
        .or_else(|| detect_line_ending(source))
        .unwrap_or(LineEnding::Lf)
}

fn parse_bool_option(config: &FormatConfig, key: &str) -> Option<bool> {
    match config.language_option(key) {
        Some("true") => Some(true),
        Some("false") => Some(false),
        _ => None,
    }
}

fn parse_usize_option(config: &FormatConfig, key: &str) -> Option<usize> {
    config
        .language_option(key)
        .and_then(|value| value.parse().ok())
}

impl Formatter for JsonFormatter {
    fn format(&self, source: &str, config: &FormatConfig) -> Result<String> {
        format_with_language(source, config, JsonSyntax::Json, ExecutionMode::Strict)
    }
}

impl Formatter for Json5Formatter {
    fn format(&self, source: &str, config: &FormatConfig) -> Result<String> {
        format_with_language(source, config, JsonSyntax::Json5, ExecutionMode::Strict)
    }
}

impl Formatter for JsoncFormatter {
    fn format(&self, source: &str, config: &FormatConfig) -> Result<String> {
        format_with_language(source, config, JsonSyntax::Jsonc, ExecutionMode::Strict)
    }
}

#[derive(Clone, Copy)]
enum JsonSyntax {
    Json,
    Json5,
    Jsonc,
}

fn format_with_language(
    source: &str,
    config: &FormatConfig,
    syntax: JsonSyntax,
    mode: ExecutionMode,
) -> Result<String> {
    let mut parser = Parser::new();
    match syntax {
        JsonSyntax::Json => parser.set_language(&tree_sitter_json::LANGUAGE.into())?,
        JsonSyntax::Json5 | JsonSyntax::Jsonc => parser.set_language(&json5_language::language())?,
    }

    let tree = parser
        .parse(source, None)
        .ok_or_else(|| anyhow!("Failed to parse {}", syntax_name(syntax)))?;
    let root = tree.root_node();

    if root.has_error() && mode == ExecutionMode::Strict {
        return Err(anyhow!("{} contains syntax errors", syntax_name(syntax)));
    }

    if matches!(syntax, JsonSyntax::Jsonc) && (mode == ExecutionMode::Strict || !root.has_error()) {
        validate_jsonc(&root, source.as_bytes())?;
    }

    let indent = resolve_indent(config);
    let nl = resolve_line_ending(config, source.as_bytes());
    let tab = config.indent_style == Some(IndentStyle::Tab);

    let opts = JsonOpts {
        trailing_comma: parse_bool_option(config, "json_trailing_comma").unwrap_or(false),
        sort_keys: parse_bool_option(config, "json_sort_keys").unwrap_or(false),
        single_line_threshold: parse_usize_option(config, "json_single_line_threshold")
            .unwrap_or(0),
    };

    let mut output = String::with_capacity(source.len());
    format_document(
        &root,
        source.as_bytes(),
        indent,
        nl,
        tab,
        mode,
        &opts,
        &mut output,
    );
    if !output.ends_with(nl.as_str()) {
        output.push_str(nl.as_str());
    }
    Ok(output)
}

fn syntax_name(syntax: JsonSyntax) -> &'static str {
    match syntax {
        JsonSyntax::Json => "JSON",
        JsonSyntax::Json5 => "JSON5",
        JsonSyntax::Jsonc => "JSONC",
    }
}

fn validate_jsonc(node: &Node, source: &[u8]) -> Result<()> {
    match node.kind() {
        "member" => {
            let key = pair_key(node).ok_or_else(|| anyhow!("JSONC object key is missing"))?;
            if key.kind() != "string" || !is_double_quoted(key.utf8_text(source).unwrap()) {
                return Err(anyhow!("JSONC requires double-quoted object keys"));
            }
        }
        "string" => {
            if !is_double_quoted(node.utf8_text(source).unwrap()) {
                return Err(anyhow!("JSONC requires double-quoted strings"));
            }
        }
        "number" => {
            if !is_valid_json_number(node.utf8_text(source).unwrap()) {
                return Err(anyhow!("JSONC requires standard JSON number syntax"));
            }
        }
        "identifier" => {
            return Err(anyhow!("JSONC does not allow unquoted identifiers"));
        }
        _ => {}
    }

    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        validate_jsonc(&child, source)?;
    }

    Ok(())
}

fn is_double_quoted(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.len() >= 2 && bytes.first() == Some(&b'"') && bytes.last() == Some(&b'"')
}

fn is_valid_json_number(text: &str) -> bool {
    let bytes = text.as_bytes();
    if bytes.is_empty() {
        return false;
    }

    let mut index = 0;
    if bytes[index] == b'-' {
        index += 1;
    }

    if index >= bytes.len() {
        return false;
    }

    match bytes[index] {
        b'0' => index += 1,
        b'1'..=b'9' => {
            index += 1;
            while index < bytes.len() && bytes[index].is_ascii_digit() {
                index += 1;
            }
        }
        _ => return false,
    }

    if index < bytes.len() && bytes[index] == b'.' {
        index += 1;
        let frac_start = index;
        while index < bytes.len() && bytes[index].is_ascii_digit() {
            index += 1;
        }
        if frac_start == index {
            return false;
        }
    }

    if index < bytes.len() && matches!(bytes[index], b'e' | b'E') {
        index += 1;
        if index < bytes.len() && matches!(bytes[index], b'+' | b'-') {
            index += 1;
        }
        let exp_start = index;
        while index < bytes.len() && bytes[index].is_ascii_digit() {
            index += 1;
        }
        if exp_start == index {
            return false;
        }
    }

    index == bytes.len()
}

fn format_document(
    node: &Node,
    source: &[u8],
    indent: usize,
    nl: LineEnding,
    tab: bool,
    mode: ExecutionMode,
    opts: &JsonOpts,
    out: &mut String,
) {
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        format_value(&child, source, indent, nl, tab, mode, opts, out, 0);
    }
}

fn format_value(
    node: &Node,
    source: &[u8],
    indent: usize,
    nl: LineEnding,
    tab: bool,
    mode: ExecutionMode,
    opts: &JsonOpts,
    out: &mut String,
    depth: usize,
) {
    if mode == ExecutionMode::Editor && should_preserve_raw(node) {
        out.push_str(raw_text(node, source));
        return;
    }

    match node.kind() {
        "object" => format_object(node, source, indent, nl, tab, mode, opts, out, depth),
        "array" => format_array(node, source, indent, nl, tab, mode, opts, out, depth),
        "string" | "number" | "true" | "false" | "null" => {
            out.push_str(raw_text(node, source));
        }
        _ => {
            out.push_str(raw_text(node, source));
        }
    }
}

fn format_object(
    node: &Node,
    source: &[u8],
    indent: usize,
    nl: LineEnding,
    tab: bool,
    mode: ExecutionMode,
    opts: &JsonOpts,
    out: &mut String,
    depth: usize,
) {
    let items: Vec<Node> = {
        let mut cursor = node.walk();
        node.named_children(&mut cursor).collect()
    };

    if items.is_empty() {
        out.push_str("{}");
        return;
    }

    if mode == ExecutionMode::Editor
        && items
            .iter()
            .any(|item| !is_comment(item) && !is_object_pair(item))
    {
        out.push_str(raw_text(node, source));
        return;
    }

    let pairs: Vec<Node> = items.iter().copied().filter(is_object_pair).collect();

    // If sort_keys is enabled, collect (key_text, pair_node_index) and sort by key.
    let ordered_indices: Vec<usize> = if opts.sort_keys && !items.iter().any(is_comment) {
        let mut indices_with_keys: Vec<(String, usize)> = pairs
            .iter()
            .enumerate()
            .map(|(i, pair)| {
                let key = pair_key(pair).unwrap();
                let key_text = key.utf8_text(source).unwrap().to_string();
                (key_text, i)
            })
            .collect();
        indices_with_keys.sort_by(|a, b| a.0.cmp(&b.0));
        indices_with_keys.into_iter().map(|(_, i)| i).collect()
    } else {
        (0..pairs.len()).collect()
    };

    // Try single-line if threshold is set.
    if opts.single_line_threshold > 0 && !items.iter().any(is_comment) {
        let single = format_object_single_line(
            &pairs,
            &ordered_indices,
            source,
            indent,
            nl,
            tab,
            mode,
            opts,
            depth,
        );
        if single.len() <= opts.single_line_threshold {
            out.push_str(&single);
            return;
        }
    }

    out.push('{');
    out.push_str(nl.as_str());
    let inner_indent = make_indent(indent, depth + 1, tab);
    let outer_indent = make_indent(indent, depth, tab);

    if items.iter().any(is_comment) {
        for (index, item) in items.iter().enumerate() {
            if is_comment(item) {
                format_comment(item, source, &inner_indent, nl, out);
            } else {
                out.push_str(&inner_indent);
                format_pair(item, source, indent, nl, tab, mode, opts, out, depth + 1);
                if has_next_object_pair(&items, index) {
                    out.push(',');
                } else if opts.trailing_comma {
                    out.push(',');
                }
            }
            out.push_str(nl.as_str());
        }
    } else {
        for (pos, &idx) in ordered_indices.iter().enumerate() {
            let pair = &pairs[idx];
            out.push_str(&inner_indent);
            format_pair(pair, source, indent, nl, tab, mode, opts, out, depth + 1);
            if pos < ordered_indices.len() - 1 {
                out.push(',');
            } else if opts.trailing_comma {
                out.push(',');
            }
            out.push_str(nl.as_str());
        }
    }

    out.push_str(&outer_indent);
    out.push('}');
}

/// Produce a single-line representation of an object: `{ "a": 1, "b": 2 }`
fn format_object_single_line(
    pairs: &[Node],
    ordered_indices: &[usize],
    source: &[u8],
    indent: usize,
    nl: LineEnding,
    tab: bool,
    mode: ExecutionMode,
    opts: &JsonOpts,
    depth: usize,
) -> String {
    let mut buf = String::new();
    buf.push_str("{ ");
    for (pos, &idx) in ordered_indices.iter().enumerate() {
        let pair = &pairs[idx];
        format_pair(
            pair,
            source,
            indent,
            nl,
            tab,
            mode,
            opts,
            &mut buf,
            depth + 1,
        );
        if pos < ordered_indices.len() - 1 {
            buf.push_str(", ");
        } else if opts.trailing_comma {
            buf.push(',');
        }
    }
    buf.push_str(" }");
    buf
}

fn format_pair(
    node: &Node,
    source: &[u8],
    indent: usize,
    nl: LineEnding,
    tab: bool,
    mode: ExecutionMode,
    opts: &JsonOpts,
    out: &mut String,
    depth: usize,
) {
    let key = pair_key(node).unwrap();
    let value = node.child_by_field_name("value").unwrap();

    out.push_str(raw_text(&key, source));
    out.push_str(": ");
    format_value(&value, source, indent, nl, tab, mode, opts, out, depth);
}

fn pair_key<'a>(node: &'a Node<'a>) -> Option<Node<'a>> {
    node.child_by_field_name("key")
        .or_else(|| node.child_by_field_name("name"))
}

fn format_array(
    node: &Node,
    source: &[u8],
    indent: usize,
    nl: LineEnding,
    tab: bool,
    mode: ExecutionMode,
    opts: &JsonOpts,
    out: &mut String,
    depth: usize,
) {
    let elements: Vec<Node> = {
        let mut cursor = node.walk();
        node.named_children(&mut cursor).collect()
    };

    if elements.is_empty() {
        out.push_str("[]");
        return;
    }

    if mode == ExecutionMode::Editor
        && elements
            .iter()
            .any(|node| !is_comment(node) && !is_json_value(node))
    {
        out.push_str(raw_text(node, source));
        return;
    }

    let has_comments = elements.iter().any(is_comment);
    let value_nodes: Vec<Node> = elements
        .iter()
        .copied()
        .filter(|node| !is_comment(node))
        .collect();

    let should_expand = value_nodes.len() > 1
        || elements
            .iter()
            .any(|e| matches!(e.kind(), "object" | "array" | "comment"));

    if should_expand {
        // Try single-line if threshold is set.
        if opts.single_line_threshold > 0 && !has_comments {
            let single =
                format_array_single_line(&value_nodes, source, indent, nl, tab, mode, opts, depth);
            if single.len() <= opts.single_line_threshold {
                out.push_str(&single);
                return;
            }
        }

        out.push('[');
        out.push_str(nl.as_str());
        let inner_indent = make_indent(indent, depth + 1, tab);
        let outer_indent = make_indent(indent, depth, tab);

        for (i, elem) in elements.iter().enumerate() {
            if is_comment(elem) {
                format_comment(elem, source, &inner_indent, nl, out);
            } else {
                out.push_str(&inner_indent);
                format_value(elem, source, indent, nl, tab, mode, opts, out, depth + 1);
                if has_next_array_value(&elements, i) {
                    out.push(',');
                } else if opts.trailing_comma {
                    out.push(',');
                }
            }
            out.push_str(nl.as_str());
        }

        out.push_str(&outer_indent);
        out.push(']');
    } else {
        out.push('[');
        format_value(
            &value_nodes[0],
            source,
            indent,
            nl,
            tab,
            mode,
            opts,
            out,
            depth,
        );
        out.push(']');
    }
}

fn is_comment(node: &Node) -> bool {
    node.kind() == "comment"
}

fn is_object_pair(node: &Node) -> bool {
    pair_key(node).is_some() && node.child_by_field_name("value").is_some()
}

fn is_json_value(node: &Node) -> bool {
    matches!(
        node.kind(),
        "object" | "array" | "string" | "number" | "true" | "false" | "null"
    )
}

fn should_preserve_raw(node: &Node) -> bool {
    node.is_error() || node.is_missing() || node.kind() == "ERROR"
}

fn raw_text<'a>(node: &Node<'a>, source: &'a [u8]) -> &'a str {
    node.utf8_text(source).unwrap()
}

fn has_next_object_pair(items: &[Node], current_index: usize) -> bool {
    items.iter().skip(current_index + 1).any(is_object_pair)
}

fn has_next_array_value(items: &[Node], current_index: usize) -> bool {
    items
        .iter()
        .skip(current_index + 1)
        .any(|node| !is_comment(node))
}

fn format_comment(node: &Node, source: &[u8], indent: &str, nl: LineEnding, out: &mut String) {
    let text = node.utf8_text(source).unwrap().replace("\r\n", "\n");
    let mut lines = text.split('\n').peekable();
    while let Some(line) = lines.next() {
        out.push_str(indent);
        out.push_str(line.trim_end());
        if lines.peek().is_some() {
            out.push_str(nl.as_str());
        }
    }
}

/// Produce a single-line representation of an array: `[1, 2, 3]`
fn format_array_single_line(
    elements: &[Node],
    source: &[u8],
    indent: usize,
    nl: LineEnding,
    tab: bool,
    mode: ExecutionMode,
    opts: &JsonOpts,
    depth: usize,
) -> String {
    let mut buf = String::new();
    buf.push('[');
    for (i, elem) in elements.iter().enumerate() {
        format_value(
            elem,
            source,
            indent,
            nl,
            tab,
            mode,
            opts,
            &mut buf,
            depth + 1,
        );
        if i < elements.len() - 1 {
            buf.push_str(", ");
        } else if opts.trailing_comma {
            buf.push(',');
        }
    }
    buf.push(']');
    buf
}

fn make_indent(indent_size: usize, depth: usize, tab: bool) -> String {
    if tab {
        "\t".repeat(depth)
    } else {
        " ".repeat(indent_size * depth)
    }
}

pub fn json_plugin_metadata() -> PluginMetadata {
    let mut supported_options = reformat_api::formatter::common_option_descriptors();
    supported_options.extend([
        reformat_api::formatter::bool_option("json_trailing_comma"),
        reformat_api::formatter::bool_option("json_sort_keys"),
        reformat_api::formatter::int_option("json_single_line_threshold"),
    ]);

    PluginMetadata {
        name: "reformat-plugin-json".into(),
        version: env!("CARGO_PKG_VERSION").into(),
        api_version: PLUGIN_API_VERSION,
        languages: vec![
            LanguageDescriptor {
                name: "json".into(),
                extensions: vec!["json".into()],
            },
            LanguageDescriptor {
                name: "json5".into(),
                extensions: vec!["json5".into()],
            },
            LanguageDescriptor {
                name: "jsonc".into(),
                extensions: vec!["jsonc".into()],
            },
        ],
        supported_options,
    }
}

pub fn json_plugin_run(request: PluginRequest) -> PluginResponse {
    let source = match request.task.source_utf8() {
        Ok(source) => source,
        Err(error) => return PluginResponse::Error(error),
    };
    match format_json(
        source,
        &request.task.task.language,
        &request.task.task.options,
        request.task.task.mode,
    ) {
        Ok(code) => PluginResponse::Done(FormatOutput::from(code)),
        Err(error) => PluginResponse::Error(PluginError::new(error)),
    }
}

fn format_json(
    source: &str,
    language: &str,
    options: &serde_json::Value,
    mode: ExecutionMode,
) -> Result<String, String> {
    let config = config_from_options(
        match language {
            "json" | "json5" | "jsonc" => Language::Json,
            other => return Err(format!("unsupported JSON wasm language `{other}`")),
        },
        options,
    )?;

    let result = match language {
        "json" => format_with_language(source, &config, JsonSyntax::Json, mode),
        "json5" => format_with_language(source, &config, JsonSyntax::Json5, mode),
        "jsonc" => format_with_language(source, &config, JsonSyntax::Jsonc, mode),
        _ => unreachable!("language already validated"),
    };

    result.map_err(|error| error.to_string())
}

reformat_api::export_plugin!(json_plugin_metadata, json_plugin_run);

#[cfg(test)]
mod tests {
    use super::*;
    use reformat_api::formatter::{FormatConfig, Formatter};
    use reformat_api::{ContentRef, FormatTask, PluginResponse, ResolvedTask};

    fn fmt(input: &str) -> String {
        let f = JsonFormatter;
        f.format(input, &FormatConfig::default()).unwrap()
    }

    #[test]
    fn test_empty_object() {
        assert_eq!(fmt("{}"), "{}\n");
    }

    #[test]
    fn test_empty_array() {
        assert_eq!(fmt("[]"), "[]\n");
    }

    #[test]
    fn test_null() {
        assert_eq!(fmt("null"), "null\n");
    }

    #[test]
    fn test_true() {
        assert_eq!(fmt("true"), "true\n");
    }

    #[test]
    fn test_false() {
        assert_eq!(fmt("false"), "false\n");
    }

    #[test]
    fn test_number() {
        assert_eq!(fmt("42"), "42\n");
        assert_eq!(fmt("3.14"), "3.14\n");
        assert_eq!(fmt("-1"), "-1\n");
    }

    #[test]
    fn test_string() {
        assert_eq!(fmt("\"hello\""), "\"hello\"\n");
    }

    #[test]
    fn test_string_with_escapes() {
        assert_eq!(fmt(r#""a\"b\\c""#), "\"a\\\"b\\\\c\"\n");
    }

    #[test]
    fn test_flat_object() {
        assert_eq!(fmt(r#"{"a":1,"b":2}"#), "{\n  \"a\": 1,\n  \"b\": 2\n}\n");
    }

    #[test]
    fn test_single_pair_object() {
        assert_eq!(fmt(r#"{"a": 1}"#), "{\n  \"a\": 1\n}\n");
    }

    #[test]
    fn test_nested_object() {
        let input = r#"{"a":{"b":1}}"#;
        let expected = "{\n  \"a\": {\n    \"b\": 1\n  }\n}\n";
        assert_eq!(fmt(input), expected);
    }

    #[test]
    fn test_array_multiple() {
        assert_eq!(fmt("[1,2,3]"), "[\n  1,\n  2,\n  3\n]\n");
    }

    #[test]
    fn test_array_single_primitive() {
        assert_eq!(fmt("[42]"), "[42]\n");
    }

    #[test]
    fn test_array_single_object() {
        let input = r#"[{"a":1}]"#;
        let expected = "[\n  {\n    \"a\": 1\n  }\n]\n";
        assert_eq!(fmt(input), expected);
    }

    #[test]
    fn test_array_of_objects() {
        let input = r#"[{"a":1},{"b":2}]"#;
        let expected = "[\n  {\n    \"a\": 1\n  },\n  {\n    \"b\": 2\n  }\n]\n";
        assert_eq!(fmt(input), expected);
    }

    #[test]
    fn test_deeply_nested() {
        let input = r#"{"a":{"b":{"c":1}}}"#;
        let expected = "{\n  \"a\": {\n    \"b\": {\n      \"c\": 1\n    }\n  }\n}\n";
        assert_eq!(fmt(input), expected);
    }

    #[test]
    fn test_idempotent() {
        let input = r#"{"a":1,"b":[2,3],"c":{"d":true}}"#;
        let first = fmt(input);
        let second = fmt(&first);
        assert_eq!(first, second);
    }

    #[test]
    fn test_messy_whitespace() {
        let input = r#"{  "a" :  1  ,  "b" : 2  }"#;
        assert_eq!(fmt(input), "{\n  \"a\": 1,\n  \"b\": 2\n}\n");
    }

    #[test]
    fn test_parse_error() {
        let f = JsonFormatter;
        assert!(f.format("{invalid", &FormatConfig::default()).is_err());
    }

    #[test]
    fn test_auto_detect_crlf() {
        let f = JsonFormatter;
        let result = f
            .format("{\r\n  \"a\": 1\r\n}", &FormatConfig::default())
            .unwrap();
        assert!(result.contains("\r\n"));
    }

    #[test]
    fn test_auto_detect_lf() {
        let f = JsonFormatter;
        let result = f
            .format("{\n  \"a\": 1\n}", &FormatConfig::default())
            .unwrap();
        assert!(result.contains('\n'));
        assert!(!result.contains("\r\n"));
    }

    // --- Config: indent_size ---

    fn fmt_with(config: FormatConfig, input: &str) -> String {
        let f = JsonFormatter;
        f.format(input, &config).unwrap()
    }

    fn fmt_json5(input: &str) -> String {
        let f = Json5Formatter;
        f.format(input, &FormatConfig::default()).unwrap()
    }

    fn fmt_jsonc(input: &str) -> String {
        let f = JsoncFormatter;
        f.format(input, &FormatConfig::default()).unwrap()
    }

    fn json_config(options: &[(&str, &str)]) -> FormatConfig {
        let mut config = FormatConfig::default();
        for (key, value) in options {
            config.set_language_option(*key, *value);
        }
        config
    }

    #[test]
    fn test_config_indent_size_4() {
        let config = FormatConfig {
            indent_size: Some(4),
            ..FormatConfig::default()
        };
        assert_eq!(
            fmt_with(config, r#"{"a":1,"b":2}"#),
            "{\n    \"a\": 1,\n    \"b\": 2\n}\n"
        );
    }

    #[test]
    fn test_config_indent_size_4_nested() {
        let config = FormatConfig {
            indent_size: Some(4),
            ..FormatConfig::default()
        };
        assert_eq!(
            fmt_with(config, r#"{"a":{"b":1}}"#),
            "{\n    \"a\": {\n        \"b\": 1\n    }\n}\n"
        );
    }

    #[test]
    fn test_config_indent_size_4_array() {
        let config = FormatConfig {
            indent_size: Some(4),
            ..FormatConfig::default()
        };
        assert_eq!(fmt_with(config, "[1,2,3]"), "[\n    1,\n    2,\n    3\n]\n");
    }

    // --- Config: indent_style (tab) ---

    #[test]
    fn test_config_indent_tab_object() {
        let config = FormatConfig {
            indent_style: Some(reformat_api::formatter::IndentStyle::Tab),
            ..FormatConfig::default()
        };
        assert_eq!(
            fmt_with(config, r#"{"a":1,"b":2}"#),
            "{\n\t\"a\": 1,\n\t\"b\": 2\n}\n"
        );
    }

    #[test]
    fn test_config_indent_tab_nested() {
        let config = FormatConfig {
            indent_style: Some(reformat_api::formatter::IndentStyle::Tab),
            ..FormatConfig::default()
        };
        assert_eq!(
            fmt_with(config, r#"{"a":{"b":1}}"#),
            "{\n\t\"a\": {\n\t\t\"b\": 1\n\t}\n}\n"
        );
    }

    #[test]
    fn test_config_indent_tab_array() {
        let config = FormatConfig {
            indent_style: Some(reformat_api::formatter::IndentStyle::Tab),
            ..FormatConfig::default()
        };
        assert_eq!(fmt_with(config, "[1,2,3]"), "[\n\t1,\n\t2,\n\t3\n]\n");
    }

    // --- Config: line_ending ---

    #[test]
    fn test_config_line_ending_crlf() {
        let config = FormatConfig {
            line_ending: Some(reformat_api::formatter::LineEnding::CrLf),
            ..FormatConfig::default()
        };
        let result = fmt_with(config, r#"{"a":1}"#);
        assert_eq!(result, "{\r\n  \"a\": 1\r\n}\r\n");
    }

    #[test]
    fn test_config_line_ending_lf() {
        let config = FormatConfig {
            line_ending: Some(reformat_api::formatter::LineEnding::Lf),
            ..FormatConfig::default()
        };
        let result = fmt_with(config, "{\r\n  \"a\": 1\r\n}");
        assert_eq!(result, "{\n  \"a\": 1\n}\n");
    }

    // --- Config: combined ---

    #[test]
    fn test_config_combined_tab_crlf() {
        let config = FormatConfig {
            indent_style: Some(reformat_api::formatter::IndentStyle::Tab),
            line_ending: Some(reformat_api::formatter::LineEnding::CrLf),
            ..FormatConfig::default()
        };
        assert_eq!(
            fmt_with(config, r#"{"a":1,"b":2}"#),
            "{\r\n\t\"a\": 1,\r\n\t\"b\": 2\r\n}\r\n"
        );
    }

    // --- Config: json_trailing_comma ---

    #[test]
    fn test_json_trailing_comma() {
        let config = json_config(&[("json_trailing_comma", "true")]);
        let result = fmt_with(config, r#"{"a": 1}"#);
        // Should have a trailing comma after the last (only) pair
        assert_eq!(result, "{\n  \"a\": 1,\n}\n");
    }

    // --- Config: json_sort_keys ---

    #[test]
    fn test_json_sort_keys() {
        let config = json_config(&[("json_sort_keys", "true")]);
        let result = fmt_with(config, r#"{"b": 2, "a": 1}"#);
        // Keys should be sorted alphabetically: "a" before "b"
        assert_eq!(result, "{\n  \"a\": 1,\n  \"b\": 2\n}\n");
    }

    // --- Config: json_single_line_threshold ---

    #[test]
    fn test_json_single_line_threshold() {
        let config = json_config(&[("json_single_line_threshold", "80")]);
        // A short array that would normally expand to multi-line
        let result = fmt_with(config, "[1, 2, 3]");
        // Should stay on one line since total is well under 80 chars
        assert_eq!(result, "[1, 2, 3]\n");
    }

    #[test]
    fn test_json5_unquoted_keys_and_single_quotes() {
        let result = fmt_json5("{foo:'bar',nested:{answer:42}}");
        assert_eq!(
            result,
            "{\n  foo: 'bar',\n  nested: {\n    answer: 42\n  }\n}\n"
        );
    }

    #[test]
    fn test_json5_trailing_comma_input() {
        let result = fmt_json5("{foo: 1, bar: [1, 2,],}");
        assert_eq!(result, "{\n  foo: 1,\n  bar: [\n    1,\n    2\n  ]\n}\n");
    }

    #[test]
    fn test_json5_preserves_line_comment_in_object() {
        let result = fmt_json5("{foo: 1, // note\n bar: 2}");
        assert_eq!(result, "{\n  foo: 1,\n  // note\n  bar: 2\n}\n");
    }

    #[test]
    fn test_json5_preserves_comment_in_array() {
        let result = fmt_json5("[1, // note\n 2]");
        assert_eq!(result, "[\n  1,\n  // note\n  2\n]\n");
    }

    #[test]
    fn test_json5_comments_disable_sorting() {
        let config = json_config(&[("json_sort_keys", "true")]);
        let f = Json5Formatter;
        let result = f.format("{b: 2, // note\n a: 1}", &config).unwrap();
        assert_eq!(result, "{\n  b: 2,\n  // note\n  a: 1\n}\n");
    }

    #[test]
    fn test_jsonc_preserves_comments() {
        let result = fmt_jsonc("{\"b\": 2, // note\n \"a\": 1,}");
        assert_eq!(result, "{\n  \"b\": 2,\n  // note\n  \"a\": 1\n}\n");
    }

    #[test]
    fn test_jsonc_rejects_single_quotes() {
        let f = JsoncFormatter;
        assert!(f.format("{\"a\": 'x'}", &FormatConfig::default()).is_err());
    }

    #[test]
    fn test_jsonc_rejects_unquoted_keys() {
        let f = JsoncFormatter;
        assert!(f.format("{foo: 1}", &FormatConfig::default()).is_err());
    }

    #[test]
    fn test_jsonc_rejects_json5_numbers() {
        let f = JsoncFormatter;
        assert!(
            f.format("{\"x\": Infinity}", &FormatConfig::default())
                .is_err()
        );
        assert!(f.format("{\"x\": 0x10}", &FormatConfig::default()).is_err());
        assert!(f.format("{\"x\": +1}", &FormatConfig::default()).is_err());
    }

    #[test]
    fn metadata_declares_json_language() {
        let metadata = json_plugin_metadata();

        assert_eq!(metadata.name, "reformat-plugin-json");
        assert_eq!(metadata.languages.len(), 3);
        assert_eq!(metadata.languages[0].name, "json");
    }

    #[test]
    fn plugin_formats_json() {
        let response = json_plugin_run(reformat_api::PluginRequest {
            task: ResolvedTask {
                task: FormatTask {
                    task_id: 1,
                    parent_task_id: None,
                    slot: None,
                    language: "json".into(),
                    mode: reformat_api::ExecutionMode::Strict,
                    filepath: Some("test.json".into()),
                    source_ref: ContentRef {
                        content_id: 1,
                        start: 0,
                        end: 13,
                    },
                    options: serde_json::Value::Null,
                },
                source: "{\"b\":2,\"a\":1}".into(),
            },
            child_results: Vec::new(),
        });

        match response {
            PluginResponse::Done(output) => {
                assert_eq!(
                    output.code_utf8().unwrap(),
                    "{\n  \"b\": 2,\n  \"a\": 1\n}\n"
                );
            }
            PluginResponse::Spawn(_) => panic!("json plugin should not spawn child tasks"),
            PluginResponse::Error(error) => panic!("unexpected plugin error: {}", error.message),
        }
    }

    #[test]
    fn plugin_uses_common_and_language_specific_options() {
        let response = json_plugin_run(reformat_api::PluginRequest {
            task: ResolvedTask {
                task: FormatTask {
                    task_id: 1,
                    parent_task_id: None,
                    slot: None,
                    language: "json".into(),
                    mode: reformat_api::ExecutionMode::Strict,
                    filepath: Some("test.json".into()),
                    source_ref: ContentRef {
                        content_id: 1,
                        start: 0,
                        end: 13,
                    },
                    options: serde_json::json!({
                        "indent_size": "4",
                        "json_sort_keys": "true"
                    }),
                },
                source: "{\"b\":2,\"a\":1}".into(),
            },
            child_results: Vec::new(),
        });

        match response {
            PluginResponse::Done(output) => {
                assert_eq!(
                    output.code_utf8().unwrap(),
                    "{\n    \"a\": 1,\n    \"b\": 2\n}\n"
                );
            }
            PluginResponse::Spawn(_) => panic!("json plugin should not spawn child tasks"),
            PluginResponse::Error(error) => panic!("unexpected plugin error: {}", error.message),
        }
    }

    #[test]
    fn plugin_returns_original_source_in_editor_mode_on_parse_error() {
        let response = json_plugin_run(reformat_api::PluginRequest {
            task: ResolvedTask {
                task: FormatTask {
                    task_id: 1,
                    parent_task_id: None,
                    slot: None,
                    language: "json".into(),
                    mode: reformat_api::ExecutionMode::Editor,
                    filepath: Some("test.json".into()),
                    source_ref: ContentRef {
                        content_id: 1,
                        start: 0,
                        end: 8,
                    },
                    options: serde_json::Value::Null,
                },
                source: b"{\"a\": ".to_vec(),
            },
            child_results: Vec::new(),
        });

        match response {
            PluginResponse::Done(output) => {
                assert_eq!(output.code_utf8().unwrap(), "{\"a\":\n");
            }
            PluginResponse::Spawn(_) => panic!("json plugin should not spawn child tasks"),
            PluginResponse::Error(error) => panic!("unexpected plugin error: {}", error.message),
        }
    }
}
