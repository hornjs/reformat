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

pub struct ScssFormatter;

impl Formatter for ScssFormatter {
    fn format(&self, source: &str, config: &FormatConfig) -> Result<String> {
        format_with_mode(source, config, ExecutionMode::Strict)
    }
}

fn format_with_mode(source: &str, config: &FormatConfig, mode: ExecutionMode) -> Result<String> {
    let mut parser = Parser::new();
    parser.set_language(&tree_sitter_scss::language())?;
    let tree = parser
        .parse(source, None)
        .ok_or_else(|| anyhow!("Failed to parse SCSS"))?;
    let root = tree.root_node();

    if root.has_error() && mode == ExecutionMode::Strict {
        return Err(anyhow!("SCSS contains syntax errors"));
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
            | "mixin_statement"
            | "function_statement"
            | "if_statement"
            | "each_statement"
            | "for_statement"
            | "while_statement"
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
        // SCSS-specific
        "mixin_statement" => format_mixin(node, src, ctx, mode, out, depth),
        "function_statement" => format_function(node, src, ctx, mode, out, depth),
        "include_statement" => format_include(node, src, ctx, out, depth),
        "extend_statement" => format_extend(node, src, ctx, out, depth),
        "if_statement" => format_if(node, src, ctx, mode, out, depth),
        "each_statement" => format_each(node, src, ctx, mode, out, depth),
        "for_statement" => format_for(node, src, ctx, mode, out, depth),
        "while_statement" => format_while(node, src, ctx, mode, out, depth),
        "use_statement" => format_use(node, src, ctx, out, depth),
        "forward_statement" => format_forward(node, src, ctx, out, depth),
        "return_statement" => format_return(node, src, ctx, out, depth),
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
    // Same dispatch as top_level — SCSS allows all statements inside blocks
    format_top_level(node, src, ctx, mode, out, depth);
}

// ---------------------------------------------------------------------------
// Rule set (with SCSS dispatch for nested blocks)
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
// Block: { children } with SCSS dispatch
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
// Media statement (with SCSS dispatch for nested blocks)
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
// @mixin name(params) { block }
// ---------------------------------------------------------------------------

fn format_mixin(
    node: &Node,
    src: &[u8],
    ctx: &CssCtx,
    mode: ExecutionMode,
    out: &mut String,
    depth: usize,
) {
    let ind = css::make_indent(ctx.indent, depth, ctx.tab);
    out.push_str(&ind);
    out.push_str("@mixin ");

    if let Some(name) = node.child_by_field_name("name") {
        out.push_str(name.utf8_text(src).unwrap().trim());
    }

    // Parameters
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        if child.kind() == "parameters" {
            format_parameters(&child, src, out);
        }
    }

    out.push_str(" {");

    let mut cursor2 = node.walk();
    for child in node.named_children(&mut cursor2) {
        if child.kind() == "block" {
            format_block(child, src, ctx, mode, out, depth);
            return;
        }
    }
    out.push('}');
}

// ---------------------------------------------------------------------------
// @function name(params) { block }
// ---------------------------------------------------------------------------

fn format_function(
    node: &Node,
    src: &[u8],
    ctx: &CssCtx,
    mode: ExecutionMode,
    out: &mut String,
    depth: usize,
) {
    let ind = css::make_indent(ctx.indent, depth, ctx.tab);
    out.push_str(&ind);
    out.push_str("@function ");

    if let Some(name) = node.child_by_field_name("name") {
        out.push_str(name.utf8_text(src).unwrap().trim());
    }

    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        if child.kind() == "parameters" {
            format_parameters(&child, src, out);
        }
    }

    out.push_str(" {");

    let mut cursor2 = node.walk();
    for child in node.named_children(&mut cursor2) {
        if child.kind() == "block" {
            format_block(child, src, ctx, mode, out, depth);
            return;
        }
    }
    out.push('}');
}

// ---------------------------------------------------------------------------
// Parameters: ($param1, $param2: default)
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
// @include name(args);
// ---------------------------------------------------------------------------

fn format_include(node: &Node, src: &[u8], ctx: &CssCtx, out: &mut String, depth: usize) {
    let ind = css::make_indent(ctx.indent, depth, ctx.tab);
    out.push_str(&ind);
    out.push_str("@include ");

    let mut cursor = node.walk();
    let mut name = String::new();
    let mut args = String::new();

    for child in node.named_children(&mut cursor) {
        match child.kind() {
            "identifier" => name = child.utf8_text(src).unwrap().trim().to_string(),
            "arguments" => {
                args.push('(');
                let mut arg_cursor = child.walk();
                let arguments: Vec<Node> = child.named_children(&mut arg_cursor).collect();
                for (i, arg) in arguments.iter().enumerate() {
                    if i > 0 {
                        args.push_str(", ");
                    }
                    args.push_str(arg.utf8_text(src).unwrap().trim());
                }
                args.push(')');
            }
            _ => {}
        }
    }

    out.push_str(&name);
    out.push_str(&args);
    out.push(';');
}

// ---------------------------------------------------------------------------
// @extend selector;
// ---------------------------------------------------------------------------

fn format_extend(node: &Node, src: &[u8], ctx: &CssCtx, out: &mut String, depth: usize) {
    let ind = css::make_indent(ctx.indent, depth, ctx.tab);
    out.push_str(&ind);
    out.push_str("@extend ");

    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        out.push_str(child.utf8_text(src).unwrap().trim());
    }
    out.push(';');
}

// ---------------------------------------------------------------------------
// @if cond { } @else if cond { } @else { }
// ---------------------------------------------------------------------------

fn format_if(
    node: &Node,
    src: &[u8],
    ctx: &CssCtx,
    mode: ExecutionMode,
    out: &mut String,
    depth: usize,
) {
    let ind = css::make_indent(ctx.indent, depth, ctx.tab);
    out.push_str(&ind);
    out.push_str("@if ");

    // Condition: everything before the block
    if let Some(cond) = node.child_by_field_name("condition") {
        out.push_str(cond.utf8_text(src).unwrap().trim());
    }

    out.push_str(" {");

    // Block
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        if child.kind() == "block" {
            format_block(child, src, ctx, mode, out, depth);
            break;
        }
    }

    // Else clauses
    let mut cursor2 = node.walk();
    for child in node.named_children(&mut cursor2) {
        if child.kind() == "else_clause" {
            format_else_clause(&child, src, ctx, mode, out, depth);
        }
    }
}

fn format_else_clause(
    node: &Node,
    src: &[u8],
    ctx: &CssCtx,
    mode: ExecutionMode,
    out: &mut String,
    depth: usize,
) {
    out.push_str(" @else ");

    // Check for else-if: condition present
    let mut cursor = node.walk();
    let mut has_condition = false;
    for child in node.named_children(&mut cursor) {
        match child.kind() {
            "block" => {}
            "else_clause" => {}
            _ => {
                if !has_condition {
                    out.push_str("if ");
                    out.push_str(child.utf8_text(src).unwrap().trim());
                    out.push(' ');
                    has_condition = true;
                }
            }
        }
    }

    out.push('{');

    let mut cursor2 = node.walk();
    for child in node.named_children(&mut cursor2) {
        if child.kind() == "block" {
            format_block(child, src, ctx, mode, out, depth);
            break;
        }
    }

    // Nested else clauses
    let mut cursor3 = node.walk();
    for child in node.named_children(&mut cursor3) {
        if child.kind() == "else_clause" {
            format_else_clause(&child, src, ctx, mode, out, depth);
        }
    }
}

// ---------------------------------------------------------------------------
// @each $var in list { }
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

    // Output header from source up to the block
    let mut cursor = node.walk();
    let mut header_parts: Vec<String> = Vec::new();
    header_parts.push("@each".to_string());

    for child in node.children(&mut cursor) {
        match child.kind() {
            "block" => break,
            "{" => break,
            _ => {
                let text = child.utf8_text(src).unwrap().trim();
                if !text.is_empty() {
                    header_parts.push(text.to_string());
                }
            }
        }
    }

    out.push_str(&header_parts.join(" "));
    out.push_str(" {");

    let mut cursor2 = node.walk();
    for child in node.named_children(&mut cursor2) {
        if child.kind() == "block" {
            format_block(child, src, ctx, mode, out, depth);
            return;
        }
    }
    out.push('}');
}

// ---------------------------------------------------------------------------
// @for $i from a through b { }
// ---------------------------------------------------------------------------

fn format_for(
    node: &Node,
    src: &[u8],
    ctx: &CssCtx,
    mode: ExecutionMode,
    out: &mut String,
    depth: usize,
) {
    let ind = css::make_indent(ctx.indent, depth, ctx.tab);
    out.push_str(&ind);
    out.push_str("@for ");

    let mut cursor = node.walk();
    let mut parts: Vec<String> = Vec::new();

    for child in node.children(&mut cursor) {
        match child.kind() {
            "block" | "{" | "}" => break,
            "@for" => {}
            _ => {
                let text = child.utf8_text(src).unwrap().trim();
                if !text.is_empty() {
                    parts.push(text.to_string());
                }
            }
        }
    }

    out.push_str(&parts.join(" "));
    out.push_str(" {");

    let mut cursor2 = node.walk();
    for child in node.named_children(&mut cursor2) {
        if child.kind() == "block" {
            format_block(child, src, ctx, mode, out, depth);
            return;
        }
    }
    out.push('}');
}

// ---------------------------------------------------------------------------
// @while cond { }
// ---------------------------------------------------------------------------

fn format_while(
    node: &Node,
    src: &[u8],
    ctx: &CssCtx,
    mode: ExecutionMode,
    out: &mut String,
    depth: usize,
) {
    let ind = css::make_indent(ctx.indent, depth, ctx.tab);
    out.push_str(&ind);
    out.push_str("@while ");

    let mut cursor = node.walk();
    let mut parts: Vec<String> = Vec::new();

    for child in node.children(&mut cursor) {
        match child.kind() {
            "block" | "{" | "}" => break,
            "@while" => {}
            _ => {
                let text = child.utf8_text(src).unwrap().trim();
                if !text.is_empty() {
                    parts.push(text.to_string());
                }
            }
        }
    }

    out.push_str(&parts.join(" "));
    out.push_str(" {");

    let mut cursor2 = node.walk();
    for child in node.named_children(&mut cursor2) {
        if child.kind() == "block" {
            format_block(child, src, ctx, mode, out, depth);
            return;
        }
    }
    out.push('}');
}

// ---------------------------------------------------------------------------
// @use 'path';
// ---------------------------------------------------------------------------

fn format_use(node: &Node, src: &[u8], ctx: &CssCtx, out: &mut String, depth: usize) {
    let ind = css::make_indent(ctx.indent, depth, ctx.tab);
    out.push_str(&ind);
    out.push_str("@use ");

    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        out.push_str(child.utf8_text(src).unwrap().trim());
    }
    out.push(';');
}

// ---------------------------------------------------------------------------
// @forward 'path';
// ---------------------------------------------------------------------------

fn format_forward(node: &Node, src: &[u8], ctx: &CssCtx, out: &mut String, depth: usize) {
    let ind = css::make_indent(ctx.indent, depth, ctx.tab);
    out.push_str(&ind);
    out.push_str("@forward ");

    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        out.push_str(child.utf8_text(src).unwrap().trim());
    }
    out.push(';');
}

// ---------------------------------------------------------------------------
// @return expr;
// ---------------------------------------------------------------------------

fn format_return(node: &Node, src: &[u8], ctx: &CssCtx, out: &mut String, depth: usize) {
    let ind = css::make_indent(ctx.indent, depth, ctx.tab);
    out.push_str(&ind);
    out.push_str("@return ");

    let mut cursor = node.walk();
    let mut parts: Vec<String> = Vec::new();
    for child in node.named_children(&mut cursor) {
        parts.push(child.utf8_text(src).unwrap().trim().to_string());
    }
    out.push_str(&parts.join(" "));
    out.push(';');
}

// ===========================================================================
// Tests
// ===========================================================================

#[cfg(test)]
mod tests {
    use super::*;
    use reformat_api::formatter::{FormatConfig, Formatter};

    fn fmt(input: &str) -> String {
        let f = ScssFormatter;
        let config = FormatConfig::default();
        f.format(input, &config).unwrap()
    }

    #[test]
    fn test_variable_declaration() {
        assert_eq!(fmt("$primary:#333;"), "$primary: #333;\n");
    }

    #[test]
    fn test_variable_reference() {
        assert_eq!(
            fmt("body{color:$primary;}"),
            "body {\n  color: $primary;\n}\n"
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
            fmt(".btn{&:hover{color:blue;}&--primary{background:blue;}}"),
            ".btn {\n  &:hover {\n    color: blue;\n  }\n  &--primary {\n    background: blue;\n  }\n}\n"
        );
    }

    #[test]
    fn test_mixin() {
        assert_eq!(
            fmt("@mixin flex($dir){display:flex;flex-direction:$dir;}"),
            "@mixin flex($dir) {\n  display: flex;\n  flex-direction: $dir;\n}\n"
        );
    }

    #[test]
    fn test_include() {
        assert_eq!(
            fmt(".row{@include flex(row);}"),
            ".row {\n  @include flex(row);\n}\n"
        );
    }

    #[test]
    fn test_extend() {
        assert_eq!(
            fmt(".error{color:red;}.serious{@extend .error;font-weight:bold;}"),
            ".error {\n  color: red;\n}\n\n.serious {\n  @extend .error;\n  font-weight: bold;\n}\n"
        );
    }

    #[test]
    fn test_function_and_return() {
        assert_eq!(
            fmt("@function double($n){@return $n * 2;}"),
            "@function double($n) {\n  @return $n * 2;\n}\n"
        );
    }

    #[test]
    fn test_if_else() {
        assert_eq!(
            fmt("@if $dark{body{background:#000;}}@else{body{background:#fff;}}"),
            "@if $dark {\n  body {\n    background: #000;\n  }\n} @else {\n  body {\n    background: #fff;\n  }\n}\n"
        );
    }

    #[test]
    fn test_for_loop() {
        assert_eq!(
            fmt("@for $i from 1 through 3{.col-#{$i}{width:100%;}}"),
            "@for $i from 1 through 3 {\n  .col-#{$i} {\n    width: 100%;\n  }\n}\n"
        );
    }

    #[test]
    fn test_use() {
        assert_eq!(fmt("@use 'colors';"), "@use 'colors';\n");
    }

    #[test]
    fn test_forward() {
        assert_eq!(fmt("@forward 'mixins';"), "@forward 'mixins';\n");
    }

    #[test]
    fn test_placeholder() {
        assert_eq!(
            fmt("%clearfix{&::after{content:'';display:table;clear:both;}}"),
            "%clearfix {\n  &::after {\n    content: '';\n    display: table;\n    clear: both;\n  }\n}\n"
        );
    }

    #[test]
    fn test_interpolation() {
        assert_eq!(
            fmt("$name:foo;.#{$name}{color:red;}"),
            "$name: foo;\n\n.#{$name} {\n  color: red;\n}\n"
        );
    }

    #[test]
    fn test_idempotent() {
        let input = ".nav {\n  ul {\n    margin: 0;\n  }\n  a {\n    color: red;\n    &:hover {\n      color: blue;\n    }\n  }\n}\n";
        assert_eq!(fmt(input), input);
    }

    #[test]
    fn test_crlf() {
        let f = ScssFormatter;
        let config = FormatConfig::default();
        let result = f.format(".btn {\r\n  color: red;\r\n}", &config).unwrap();
        assert!(result.contains("\r\n"));
    }

    #[test]
    fn test_parse_error() {
        let f = ScssFormatter;
        let config = FormatConfig::default();
        assert!(f.format("{{{invalid", &config).is_err());
    }

    // --- Config: indent_size ---

    fn fmt_with(config: FormatConfig, input: &str) -> String {
        let f = ScssFormatter;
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
            fmt_with(config, "$primary:#AABBCC;"),
            "$primary: #aabbcc;\n"
        );
    }

    #[test]
    fn test_config_color_case_upper() {
        let config = css_config(&[("color_case", "upper")]);
        assert_eq!(
            fmt_with(config, "$primary:#aabbcc;"),
            "$primary: #AABBCC;\n"
        );
    }

    // --- Config: hex_short ---

    #[test]
    fn test_config_hex_short() {
        let config = css_config(&[("hex_short", "true")]);
        assert_eq!(fmt_with(config, "$primary:#aabbcc;"), "$primary: #abc;\n");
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
pub fn scss_plugin_metadata() -> PluginMetadata {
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
        name: "reformat-plugin-scss".into(),
        version: env!("CARGO_PKG_VERSION").into(),
        api_version: PLUGIN_API_VERSION,
        languages: vec![LanguageDescriptor {
            name: "scss".into(),
            extensions: vec!["scss".into()],
        }],
        supported_options,
    }
}

#[cfg(feature = "export-plugin")]
pub fn scss_plugin_run(request: PluginRequest) -> PluginResponse {
    let source = match request.task.source_utf8() {
        Ok(source) => source,
        Err(error) => return PluginResponse::Error(error),
    };
    let config = match config_from_options(Language::Scss, &request.task.task.options) {
        Ok(config) => config,
        Err(error) => return PluginResponse::Error(PluginError::new(error)),
    };

    match format_with_mode(source, &config, request.task.task.mode) {
        Ok(code) => PluginResponse::Done(FormatOutput::from(code)),
        Err(error) => PluginResponse::Error(PluginError::new(error.to_string())),
    }
}

#[cfg(feature = "export-plugin")]
reformat_api::export_plugin!(scss_plugin_metadata, scss_plugin_run);

#[cfg(test)]
mod plugin_tests {
    use reformat_api::{ContentRef, FormatTask, PluginResponse, ResolvedTask};

    use super::*;

    #[test]
    fn metadata_declares_scss_language() {
        let metadata = scss_plugin_metadata();
        assert_eq!(metadata.name, "reformat-plugin-scss");
        assert_eq!(metadata.languages[0].name, "scss");
    }

    #[test]
    fn plugin_formats_scss() {
        let response = scss_plugin_run(reformat_api::PluginRequest {
            task: ResolvedTask {
                task: FormatTask {
                    task_id: 1,
                    parent_task_id: None,
                    slot: None,
                    language: "scss".into(),
                    mode: reformat_api::ExecutionMode::Strict,
                    filepath: Some("test.scss".into()),
                    source_ref: ContentRef {
                        content_id: 1,
                        start: 0,
                        end: 22,
                    },
                    options: serde_json::Value::Null,
                },
                source: "$x: 1;\na { color: red; }".into(),
            },
            child_results: Vec::new(),
        });

        match response {
            PluginResponse::Done(output) => {
                let output = output.code_utf8().unwrap();
                assert!(output.contains("$x: 1;"));
                assert!(output.contains("color: red;"));
            }
            PluginResponse::Spawn(_) => panic!("scss plugin should not spawn child tasks"),
            PluginResponse::Error(error) => panic!("unexpected plugin error: {}", error.message),
        }
    }

    #[test]
    fn plugin_formats_valid_prefix_and_preserves_invalid_suffix_in_editor_mode() {
        let response = scss_plugin_run(reformat_api::PluginRequest {
            task: ResolvedTask {
                task: FormatTask {
                    task_id: 1,
                    parent_task_id: None,
                    slot: None,
                    language: "scss".into(),
                    mode: reformat_api::ExecutionMode::Editor,
                    filepath: Some("test.scss".into()),
                    source_ref: ContentRef {
                        content_id: 1,
                        start: 0,
                        end: 36,
                    },
                    options: serde_json::Value::Null,
                },
                source: b"$x: 1;\na { color: red; }\n@mixin x(".to_vec(),
            },
            child_results: Vec::new(),
        });

        match response {
            PluginResponse::Done(output) => {
                assert_eq!(
                    output.code_utf8().unwrap(),
                    "$x: 1;\n\na {\n  color: red;\n}\n\n@mixin x(\n"
                );
            }
            PluginResponse::Spawn(_) => panic!("scss plugin should not spawn child tasks"),
            PluginResponse::Error(error) => panic!("unexpected plugin error: {}", error.message),
        }
    }
}
