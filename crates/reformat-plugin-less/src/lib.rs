use anyhow::{Result, anyhow};
use tree_sitter::{Node, Parser};

use reformat_api::ExecutionMode;
use reformat_api::formatter::{FormatConfig, Formatter};

#[cfg(feature = "export-plugin")]
use reformat_api::formatter::config_from_options;
#[cfg(feature = "export-plugin")]
use reformat_api::formatter::Language;
#[cfg(feature = "export-plugin")]
use reformat_api::{
    FormatOutput, LanguageDescriptor, PLUGIN_API_VERSION, PluginError, PluginMetadata,
    PluginRequest, PluginResponse,
};
use reformat_plugin_css::{self as css, CssCtx};

pub struct LessFormatter;

impl Formatter for LessFormatter {
    fn format(&self, source: &str, config: &FormatConfig) -> Result<String> {
        format_with_mode(source, config, ExecutionMode::Strict)
    }
}

fn format_with_mode(source: &str, config: &FormatConfig, mode: ExecutionMode) -> Result<String> {
    let mut parser = Parser::new();
    parser.set_language(&tree_sitter_less::language())?;
    let tree = parser
        .parse(source, None)
        .ok_or_else(|| anyhow!("Failed to parse LESS"))?;
    let root = tree.root_node();

    if root.has_error() && mode == ExecutionMode::Strict {
        return Err(anyhow!("LESS contains syntax errors"));
    }

    let ctx = CssCtx::from_config(config, source.as_bytes());

    let mut output = String::with_capacity(source.len());
    format_stylesheet(&root, source.as_bytes(), &ctx, mode, &mut output);
    if !output.ends_with(ctx.nl.as_str()) {
        output.push_str(ctx.nl.as_str());
    }
    Ok(output)
}

fn should_preserve_raw(node: &Node) -> bool {
    node.has_error() || node.is_missing()
}

fn push_raw_node(node: &Node, src: &[u8], out: &mut String) {
    out.push_str(node.utf8_text(src).unwrap());
}

// ---------------------------------------------------------------------------
// Top-level: stylesheet
// ---------------------------------------------------------------------------

fn is_block_level(kind: &str) -> bool {
    matches!(
        kind,
        "rule_set"
            | "media_statement"
            | "keyframes_statement"
            | "supports_statement"
            | "mixin_definition"
            | "each_statement"
    )
}

fn format_stylesheet(node: &Node, src: &[u8], ctx: &CssCtx, mode: ExecutionMode, out: &mut String) {
    let mut cursor = node.walk();
    let children: Vec<Node> = node.named_children(&mut cursor).collect();

    for (i, child) in children.iter().enumerate() {
        if i > 0 {
            let prev = &children[i - 1];
            if is_block_level(child.kind()) || is_block_level(prev.kind()) {
                out.push_str(ctx.nl.as_str());
            }
        }
        format_top_level(&child, src, ctx, mode, out, 0);
        out.push_str(ctx.nl.as_str());
    }
}

// ---------------------------------------------------------------------------
// Top-level dispatcher
// ---------------------------------------------------------------------------

fn format_top_level(
    node: &Node,
    src: &[u8],
    ctx: &CssCtx,
    mode: ExecutionMode,
    out: &mut String,
    depth: usize,
) {
    if mode == ExecutionMode::Editor && should_preserve_raw(node) {
        let ind = css::make_indent(ctx.indent, depth, ctx.tab);
        out.push_str(&ind);
        out.push_str(node.utf8_text(src).unwrap().trim());
        return;
    }

    match node.kind() {
        "rule_set" => format_rule_set(node, src, ctx, mode, out, depth),
        "media_statement" => format_media_statement(node, src, ctx, mode, out, depth),
        "keyframes_statement" => css::format_keyframes_statement(node, src, ctx, mode, out, depth),
        "supports_statement" => css::format_supports_statement(node, src, ctx, mode, out, depth),
        "import_statement" | "charset_statement" | "namespace_statement" => {
            css::format_at_statement(node, src, ctx, out, depth)
        }
        "at_rule" => css::format_at_statement(node, src, ctx, out, depth),
        "comment" => css::format_comment(node, src, ctx, out, depth),
        "declaration" | "last_declaration" => {
            let ind = css::make_indent(ctx.indent, depth, ctx.tab);
            out.push_str(&ind);
            css::format_declaration(node, src, out, ctx);
        }
        // LESS-specific
        "mixin_definition" => format_mixin_definition(node, src, ctx, mode, out, depth),
        "mixin_statement" => format_mixin_call(node, src, ctx, out, depth),
        "extend_statement" => format_extend(node, src, ctx, out, depth),
        "each_statement" => format_each(node, src, ctx, mode, out, depth),
        "postcss_statement" => format_postcss_statement(node, src, ctx, out, depth),
        _ => {
            let ind = css::make_indent(ctx.indent, depth, ctx.tab);
            out.push_str(&ind);
            out.push_str(node.utf8_text(src).unwrap().trim());
        }
    }
}

// ---------------------------------------------------------------------------
// Block child dispatcher (inside { })
// ---------------------------------------------------------------------------

fn format_block_child(
    node: &Node,
    src: &[u8],
    ctx: &CssCtx,
    mode: ExecutionMode,
    out: &mut String,
    depth: usize,
) {
    format_top_level(node, src, ctx, mode, out, depth);
}

// ---------------------------------------------------------------------------
// Rule set (with LESS dispatch for nested blocks)
// ---------------------------------------------------------------------------

fn format_rule_set(
    node: &Node,
    src: &[u8],
    ctx: &CssCtx,
    mode: ExecutionMode,
    out: &mut String,
    depth: usize,
) {
    if mode == ExecutionMode::Editor && should_preserve_raw(node) {
        push_raw_node(node, src, out);
        return;
    }

    let ind = css::make_indent(ctx.indent, depth, ctx.tab);
    out.push_str(&ind);

    let mut cursor = node.walk();
    let mut selectors_node = None;
    let mut block_node = None;

    for child in node.named_children(&mut cursor) {
        match child.kind() {
            "selectors" => selectors_node = Some(child),
            "block" => block_node = Some(child),
            _ => {}
        }
    }

    if let Some(sel) = selectors_node {
        css::format_selectors(&sel, src, ctx, out, depth);
    }

    out.push_str(" {");

    if let Some(block) = block_node {
        format_block(block, src, ctx, mode, out, depth);
    } else {
        out.push('}');
    }
}

// ---------------------------------------------------------------------------
// Block: { children } with LESS dispatch
// ---------------------------------------------------------------------------

fn format_block(
    node: Node,
    src: &[u8],
    ctx: &CssCtx,
    mode: ExecutionMode,
    out: &mut String,
    depth: usize,
) {
    if mode == ExecutionMode::Editor && should_preserve_raw(&node) {
        push_raw_node(&node, src, out);
        return;
    }

    let ind = css::make_indent(ctx.indent, depth, ctx.tab);
    let mut block_cursor = node.walk();
    let mut children: Vec<Node> = node.named_children(&mut block_cursor).collect();

    if children.is_empty() {
        out.push('}');
    } else {
        if ctx.property_sort == Some(reformat_api::formatter::PropertySort::Alphabetical)
            && children
                .iter()
                .all(|n| matches!(n.kind(), "declaration" | "last_declaration" | "comment"))
        {
            children.sort_by_key(|n| {
                css::declaration_name(n, src)
                    .unwrap_or_default()
                    .to_lowercase()
            });
        }
        out.push_str(ctx.nl.as_str());
        for child in &children {
            format_block_child(child, src, ctx, mode, out, depth + 1);
            out.push_str(ctx.nl.as_str());
        }
        out.push_str(&ind);
        out.push('}');
    }
}

// ---------------------------------------------------------------------------
// Media statement (with LESS dispatch for nested blocks)
// ---------------------------------------------------------------------------

fn format_media_statement(
    node: &Node,
    src: &[u8],
    ctx: &CssCtx,
    mode: ExecutionMode,
    out: &mut String,
    depth: usize,
) {
    if mode == ExecutionMode::Editor && should_preserve_raw(node) {
        push_raw_node(node, src, out);
        return;
    }

    let ind = css::make_indent(ctx.indent, depth, ctx.tab);
    out.push_str(&ind);

    let mut cursor = node.walk();
    let mut query_parts: Vec<String> = Vec::new();
    let mut block_node = None;

    for child in node.children(&mut cursor) {
        match child.kind() {
            "block" => block_node = Some(child),
            "@media" => query_parts.push("@media".to_string()),
            "{" | "}" => {}
            _ => {
                let mut part = String::new();
                css::format_query(&child, src, &mut part);
                let part = part.trim().to_string();
                if !part.is_empty() {
                    query_parts.push(part);
                }
            }
        }
    }

    out.push_str(&query_parts.join(" "));
    out.push_str(" {");

    if let Some(block) = block_node {
        let mut block_cursor = block.walk();
        let children: Vec<Node> = block.named_children(&mut block_cursor).collect();

        if children.is_empty() {
            out.push('}');
        } else {
            out.push_str(ctx.nl.as_str());
            for (i, child) in children.iter().enumerate() {
                if i > 0 && is_block_level(child.kind()) {
                    out.push_str(ctx.nl.as_str());
                }
                format_block_child(&child, src, ctx, mode, out, depth + 1);
                out.push_str(ctx.nl.as_str());
            }
            out.push_str(&ind);
            out.push('}');
        }
    } else {
        out.push('}');
    }
}

// ---------------------------------------------------------------------------
// Mixin definition: .name(@param) { block }
// ---------------------------------------------------------------------------

fn format_mixin_definition(
    node: &Node,
    src: &[u8],
    ctx: &CssCtx,
    mode: ExecutionMode,
    out: &mut String,
    depth: usize,
) {
    let ind = css::make_indent(ctx.indent, depth, ctx.tab);
    out.push_str(&ind);

    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        match child.kind() {
            "class_name" => {
                out.push('.');
                out.push_str(child.utf8_text(src).unwrap().trim());
            }
            "parameters" => {
                format_parameters(&child, src, out);
            }
            "when_condition" => {
                out.push_str(" when ");
                format_when_condition(&child, src, out);
            }
            "block" => {
                out.push_str(" {");
                format_block(child, src, ctx, mode, out, depth);
                return;
            }
            _ => {}
        }
    }
    out.push_str(" {}");
}

// ---------------------------------------------------------------------------
// Mixin call: .name(args);
// ---------------------------------------------------------------------------

fn format_mixin_call(node: &Node, src: &[u8], ctx: &CssCtx, out: &mut String, depth: usize) {
    let ind = css::make_indent(ctx.indent, depth, ctx.tab);
    out.push_str(&ind);

    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        match child.kind() {
            "function_name" => {
                out.push('.');
                let mut inner = child.walk();
                for c in child.named_children(&mut inner) {
                    out.push_str(c.utf8_text(src).unwrap().trim());
                }
            }
            "arguments" => {
                out.push('(');
                let mut arg_cursor = child.walk();
                let args: Vec<Node> = child.named_children(&mut arg_cursor).collect();
                for (i, arg) in args.iter().enumerate() {
                    if i > 0 {
                        out.push_str(", ");
                    }
                    out.push_str(arg.utf8_text(src).unwrap().trim());
                }
                out.push(')');
            }
            _ => {}
        }
    }
    out.push(';');
}

// ---------------------------------------------------------------------------
// Parameters: (@param1, @param2: default)
// ---------------------------------------------------------------------------

fn format_parameters(node: &Node, src: &[u8], out: &mut String) {
    out.push('(');
    let mut cursor = node.walk();
    let params: Vec<Node> = node.named_children(&mut cursor).collect();
    for (i, param) in params.iter().enumerate() {
        if i > 0 {
            out.push_str(", ");
        }
        out.push_str(param.utf8_text(src).unwrap().trim());
    }
    out.push(')');
}

// ---------------------------------------------------------------------------
// When condition: when (@a > 0)
// ---------------------------------------------------------------------------

fn format_when_condition(node: &Node, src: &[u8], out: &mut String) {
    out.push('(');
    let mut cursor = node.walk();
    let children: Vec<Node> = node.named_children(&mut cursor).collect();
    for (i, child) in children.iter().enumerate() {
        if i > 0 {
            out.push(' ');
        }
        out.push_str(child.utf8_text(src).unwrap().trim());
    }
    out.push(')');
}

// ---------------------------------------------------------------------------
// &:extend(.selector);
// ---------------------------------------------------------------------------

fn format_extend(node: &Node, src: &[u8], ctx: &CssCtx, out: &mut String, depth: usize) {
    let ind = css::make_indent(ctx.indent, depth, ctx.tab);
    out.push_str(&ind);
    out.push_str("&:extend(");

    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        if child.kind() == "arguments" {
            let mut arg_cursor = child.walk();
            let args: Vec<Node> = child.named_children(&mut arg_cursor).collect();
            for (i, arg) in args.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                out.push_str(arg.utf8_text(src).unwrap().trim());
            }
        }
    }

    out.push_str(");");
}

// ---------------------------------------------------------------------------
// each(list, { block })
// ---------------------------------------------------------------------------

fn format_each(
    node: &Node,
    src: &[u8],
    ctx: &CssCtx,
    mode: ExecutionMode,
    out: &mut String,
    depth: usize,
) {
    let ind = css::make_indent(ctx.indent, depth, ctx.tab);
    out.push_str(&ind);
    out.push_str("each(");

    let mut cursor = node.walk();
    let mut saw_block = false;

    for child in node.named_children(&mut cursor) {
        if child.kind() == "block" {
            saw_block = true;
            out.push_str(", {");
            format_block(child, src, ctx, mode, out, depth);
            break;
        } else {
            out.push_str(child.utf8_text(src).unwrap().trim());
        }
    }

    if !saw_block {
        out.push(')');
        out.push(';');
    } else {
        out.push_str(");");
    }
}

// ---------------------------------------------------------------------------
// PostCSS statement (e.g. @rules();)
// ---------------------------------------------------------------------------

fn format_postcss_statement(node: &Node, src: &[u8], ctx: &CssCtx, out: &mut String, depth: usize) {
    let ind = css::make_indent(ctx.indent, depth, ctx.tab);
    out.push_str(&ind);
    out.push_str(node.utf8_text(src).unwrap().trim());
    if !node.utf8_text(src).unwrap().trim().ends_with(';') {
        out.push(';');
    }
}

// ===========================================================================
// Tests
// ===========================================================================

#[cfg(test)]
mod tests {
    use super::*;
    use reformat_api::formatter::{FormatConfig, Formatter};

    fn fmt(input: &str) -> String {
        let f = LessFormatter;
        let config = FormatConfig::default();
        f.format(input, &config).unwrap()
    }

    #[test]
    fn test_variable_declaration() {
        assert_eq!(fmt("@primary:#333;"), "@primary: #333;\n");
    }

    #[test]
    fn test_variable_reference() {
        assert_eq!(
            fmt("body{color:@primary;}"),
            "body {\n  color: @primary;\n}\n"
        );
    }

    #[test]
    fn test_nesting() {
        assert_eq!(
            fmt(".nav{ul{margin:0;}li{display:inline;}}"),
            ".nav {\n  ul {\n    margin: 0;\n  }\n  li {\n    display: inline;\n  }\n}\n"
        );
    }

    #[test]
    fn test_parent_selector() {
        assert_eq!(
            fmt(".btn{&:hover{color:blue;}&-primary{background:blue;}}"),
            ".btn {\n  &:hover {\n    color: blue;\n  }\n  &-primary {\n    background: blue;\n  }\n}\n"
        );
    }

    #[test]
    fn test_mixin_definition() {
        assert_eq!(
            fmt(".flex(@dir){display:flex;flex-direction:@dir;}"),
            ".flex(@dir) {\n  display: flex;\n  flex-direction: @dir;\n}\n"
        );
    }

    #[test]
    fn test_mixin_call() {
        assert_eq!(fmt(".row{.flex(row);}"), ".row {\n  .flex(row);\n}\n");
    }

    #[test]
    fn test_extend() {
        assert_eq!(
            fmt(".error{color:red;}.serious{&:extend(.error);font-weight:bold;}"),
            ".error {\n  color: red;\n}\n\n.serious {\n  &:extend(.error);\n  font-weight: bold;\n}\n"
        );
    }

    #[test]
    fn test_mixin_with_guard() {
        assert_eq!(
            fmt(".mixin(@a) when (@a > 0){width:@a;}"),
            ".mixin(@a) when (@a > 0) {\n  width: @a;\n}\n"
        );
    }

    #[test]
    fn test_import() {
        assert_eq!(fmt("@import 'colors.less';"), "@import 'colors.less';\n");
    }

    #[test]
    fn test_media() {
        assert_eq!(
            fmt("@media(max-width:600px){.container{padding:10px;}}"),
            "@media (max-width: 600px) {\n  .container {\n    padding: 10px;\n  }\n}\n"
        );
    }

    #[test]
    fn test_interpolation() {
        assert_eq!(
            fmt("@name:foo;.@{name}{color:red;}"),
            "@name: foo;\n\n.@{name} {\n  color: red;\n}\n"
        );
    }

    #[test]
    fn test_operations() {
        assert_eq!(
            fmt(".box{width:100% / 3;margin:@base * 2;}"),
            ".box {\n  width: 100% / 3;\n  margin: @base * 2;\n}\n"
        );
    }

    #[test]
    fn test_idempotent() {
        let input = ".nav {\n  ul {\n    margin: 0;\n  }\n  a {\n    color: red;\n    &:hover {\n      color: blue;\n    }\n  }\n}\n";
        assert_eq!(fmt(input), input);
    }

    #[test]
    fn test_crlf() {
        let f = LessFormatter;
        let config = FormatConfig::default();
        let result = f.format(".btn {\r\n  color: red;\r\n}", &config).unwrap();
        assert!(result.contains("\r\n"));
    }

    #[test]
    fn test_parse_error() {
        let f = LessFormatter;
        let config = FormatConfig::default();
        assert!(f.format("{{{invalid", &config).is_err());
    }

    // --- Config: indent_size ---

    fn fmt_with(config: FormatConfig, input: &str) -> String {
        let f = LessFormatter;
        f.format(input, &config).unwrap()
    }

    fn css_config(options: &[(&str, &str)]) -> FormatConfig {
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
            fmt_with(config, "body{color:red;}"),
            "body {\n    color: red;\n}\n"
        );
    }

    #[test]
    fn test_config_indent_size_4_nested() {
        let config = FormatConfig {
            indent_size: Some(4),
            ..FormatConfig::default()
        };
        assert_eq!(
            fmt_with(config, ".nav{ul{margin:0;}}"),
            ".nav {\n    ul {\n        margin: 0;\n    }\n}\n"
        );
    }

    // --- Config: indent_style (tab) ---

    #[test]
    fn test_config_indent_tab() {
        let config = FormatConfig {
            indent_style: Some(reformat_api::formatter::IndentStyle::Tab),
            ..FormatConfig::default()
        };
        assert_eq!(
            fmt_with(config, "body{color:red;}"),
            "body {\n\tcolor: red;\n}\n"
        );
    }

    #[test]
    fn test_config_indent_tab_nested() {
        let config = FormatConfig {
            indent_style: Some(reformat_api::formatter::IndentStyle::Tab),
            ..FormatConfig::default()
        };
        assert_eq!(
            fmt_with(config, ".nav{ul{margin:0;}}"),
            ".nav {\n\tul {\n\t\tmargin: 0;\n\t}\n}\n"
        );
    }

    // --- Config: property_sort ---

    #[test]
    fn test_config_property_sort_alphabetical() {
        let config = css_config(&[("property_sort", "alphabetical")]);
        assert_eq!(
            fmt_with(config, "body{z-index:1;color:red;background:blue;}"),
            "body {\n  background: blue;\n  color: red;\n  z-index: 1;\n}\n"
        );
    }

    // --- Config: color_case ---

    #[test]
    fn test_config_color_case_lower() {
        let config = css_config(&[("color_case", "lower")]);
        assert_eq!(
            fmt_with(config, "@primary:#AABBCC;"),
            "@primary: #aabbcc;\n"
        );
    }

    #[test]
    fn test_config_color_case_upper() {
        let config = css_config(&[("color_case", "upper")]);
        assert_eq!(
            fmt_with(config, "@primary:#aabbcc;"),
            "@primary: #AABBCC;\n"
        );
    }

    // --- Config: hex_short ---

    #[test]
    fn test_config_hex_short() {
        let config = css_config(&[("hex_short", "true")]);
        assert_eq!(fmt_with(config, "@primary:#aabbcc;"), "@primary: #abc;\n");
    }

    // --- Config: line_ending ---

    #[test]
    fn test_config_line_ending_crlf() {
        let config = FormatConfig {
            line_ending: Some(reformat_api::formatter::LineEnding::CrLf),
            ..FormatConfig::default()
        };
        let result = fmt_with(config, "body{color:red;}");
        assert!(result.contains("\r\n"));
    }

    // --- Config: combined ---

    #[test]
    fn test_config_combined_tab_sort() {
        let mut config = css_config(&[("property_sort", "alphabetical")]);
        config.indent_style = Some(reformat_api::formatter::IndentStyle::Tab);
        assert_eq!(
            fmt_with(config, "body{z-index:1;color:red;}"),
            "body {\n\tcolor: red;\n\tz-index: 1;\n}\n"
        );
    }
}

#[cfg(feature = "export-plugin")]
pub fn less_plugin_metadata() -> PluginMetadata {
    let mut supported_options = reformat_api::formatter::common_option_descriptors();
    supported_options.extend([
        reformat_api::formatter::enum_option("property_sort", &["alphabetical"]),
        reformat_api::formatter::enum_option("selector_combinator_spacing", &["always", "never"]),
        reformat_api::formatter::enum_option("color_case", &["lower", "upper"]),
        reformat_api::formatter::bool_option("hex_short"),
        reformat_api::formatter::bool_option("newline_between_rules"),
        reformat_api::formatter::bool_option("css_declaration_colon_space"),
        reformat_api::formatter::bool_option("css_single_line_rule"),
        reformat_api::formatter::bool_option("css_selector_list_newline"),
        reformat_api::formatter::bool_option("css_value_list_newline"),
        reformat_api::formatter::bool_option("css_function_paren_space"),
        reformat_api::formatter::enum_option("css_quote_style", &["single", "double"]),
        reformat_api::formatter::bool_option("css_no_eol_semicolon"),
        reformat_api::formatter::enum_option("css_color_function_notation", &["modern", "legacy"]),
        reformat_api::formatter::bool_option("css_shorthand_property"),
    ]);

    PluginMetadata {
        name: "reformat-plugin-less".into(),
        version: env!("CARGO_PKG_VERSION").into(),
        api_version: PLUGIN_API_VERSION,
        languages: vec![LanguageDescriptor {
            name: "less".into(),
            extensions: vec!["less".into()],
        }],
        supported_options,
    }
}

#[cfg(feature = "export-plugin")]
pub fn less_plugin_run(request: PluginRequest) -> PluginResponse {
    let source = match request.task.source_utf8() {
        Ok(source) => source,
        Err(error) => return PluginResponse::Error(error),
    };
    let config = match config_from_options(Language::Less, &request.task.task.options) {
        Ok(config) => config,
        Err(error) => return PluginResponse::Error(PluginError::new(error)),
    };

    match format_with_mode(source, &config, request.task.task.mode) {
        Ok(code) => PluginResponse::Done(FormatOutput::from(code)),
        Err(error) => PluginResponse::Error(PluginError::new(error.to_string())),
    }
}

#[cfg(feature = "export-plugin")]
reformat_api::export_plugin!(less_plugin_metadata, less_plugin_run);

#[cfg(test)]
mod plugin_tests {
    use reformat_api::{ContentRef, FormatTask, PluginResponse, ResolvedTask};

    use super::*;

    #[test]
    fn metadata_declares_less_language() {
        let metadata = less_plugin_metadata();
        assert_eq!(metadata.name, "reformat-plugin-less");
        assert_eq!(metadata.languages[0].name, "less");
    }

    #[test]
    fn plugin_formats_less() {
        let response = less_plugin_run(reformat_api::PluginRequest {
            task: ResolvedTask {
                task: FormatTask {
                    task_id: 1,
                    parent_task_id: None,
                    slot: None,
                    language: "less".into(),
                    mode: reformat_api::ExecutionMode::Strict,
                    filepath: Some("test.less".into()),
                    source_ref: ContentRef {
                        content_id: 1,
                        start: 0,
                        end: 27,
                    },
                    options: serde_json::Value::Null,
                },
                source: "@c: red;\na { color: @c; }".into(),
            },
            child_results: Vec::new(),
        });

        match response {
            PluginResponse::Done(output) => {
                let output = output.code_utf8().unwrap();
                assert!(output.contains("@c: red;"));
                assert!(output.contains("color: @c;"));
            }
            PluginResponse::Spawn(_) => panic!("less plugin should not spawn child tasks"),
            PluginResponse::Error(error) => panic!("unexpected plugin error: {}", error.message),
        }
    }

    #[test]
    fn plugin_formats_valid_prefix_and_preserves_invalid_suffix_in_editor_mode() {
        let response = less_plugin_run(reformat_api::PluginRequest {
            task: ResolvedTask {
                task: FormatTask {
                    task_id: 1,
                    parent_task_id: None,
                    slot: None,
                    language: "less".into(),
                    mode: reformat_api::ExecutionMode::Editor,
                    filepath: Some("test.less".into()),
                    source_ref: ContentRef {
                        content_id: 1,
                        start: 0,
                        end: 39,
                    },
                    options: serde_json::Value::Null,
                },
                source: b"@x: 1;\na { color: red; }\n.mixin(".to_vec(),
            },
            child_results: Vec::new(),
        });

        match response {
            PluginResponse::Done(output) => {
                assert_eq!(
                    output.code_utf8().unwrap(),
                    "@x: 1;\n\na {\n  color: red;\n}\n\n.mixin(\n"
                );
            }
            PluginResponse::Spawn(_) => panic!("less plugin should not spawn child tasks"),
            PluginResponse::Error(error) => panic!("unexpected plugin error: {}", error.message),
        }
    }
}
