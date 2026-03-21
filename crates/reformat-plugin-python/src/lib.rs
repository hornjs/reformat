use anyhow::{Result, anyhow};
use tree_sitter::{Node, Parser};

use reformat_api::formatter::config_from_options;
use reformat_api::formatter::{
    FormatConfig, Formatter, IndentStyle, Language, LineEnding, QuoteStyle,
};
use reformat_api::{
    ExecutionMode, FormatOutput, LanguageDescriptor, PLUGIN_API_VERSION, PluginError,
    PluginMetadata, PluginRequest, PluginResponse,
};

pub struct PythonFormatter;

/// Bundled Python formatting context extracted from config.
struct PythonCtx {
    indent: usize,
    nl: LineEnding,
    tab: bool,
    mode: ExecutionMode,
    quote_style: QuoteStyle,
    #[allow(dead_code)]
    trailing_comma: bool,
    #[allow(dead_code)]
    magic_trailing_comma: bool,
    #[allow(dead_code)]
    blank_lines_after_imports: usize,
    #[allow(dead_code)]
    blank_lines_between_methods: usize,
    blank_lines_between_top_level: usize,
}

impl PythonCtx {
    fn from_config(config: &FormatConfig, source: &[u8], mode: ExecutionMode) -> Self {
        Self {
            indent: config.indent_size.unwrap_or(4),
            nl: config
                .line_ending
                .or_else(|| detect_line_ending(source))
                .unwrap_or(LineEnding::Lf),
            tab: config.indent_style == Some(IndentStyle::Tab),
            mode,
            quote_style: match config.language_option("python_quote_style") {
                Some("single") => QuoteStyle::Single,
                _ => QuoteStyle::Double,
            },
            trailing_comma: parse_bool_option(config, "python_trailing_comma").unwrap_or(true),
            magic_trailing_comma: parse_bool_option(config, "python_magic_trailing_comma")
                .unwrap_or(true),
            blank_lines_after_imports: parse_usize_option(
                config,
                "python_blank_lines_after_imports",
            )
            .unwrap_or(2),
            blank_lines_between_methods: parse_usize_option(
                config,
                "python_blank_lines_between_methods",
            )
            .unwrap_or(1),
            blank_lines_between_top_level: parse_usize_option(
                config,
                "python_blank_lines_between_top_level",
            )
            .unwrap_or(2),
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

fn parse_usize_option(config: &FormatConfig, key: &str) -> Option<usize> {
    config
        .language_option(key)
        .and_then(|value| value.parse().ok())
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

impl Formatter for PythonFormatter {
    fn format(&self, source: &str, config: &FormatConfig) -> Result<String> {
        format_with_mode(source, config, ExecutionMode::Strict)
    }
}

fn format_with_mode(source: &str, config: &FormatConfig, mode: ExecutionMode) -> Result<String> {
    let mut parser = Parser::new();
    parser.set_language(&tree_sitter_python::LANGUAGE.into())?;
    let tree = parser
        .parse(source, None)
        .ok_or_else(|| anyhow!("Failed to parse Python"))?;
    let root = tree.root_node();

    if root.has_error() && mode == ExecutionMode::Strict {
        return Err(anyhow!("Python contains syntax errors"));
    }

    let ctx = PythonCtx::from_config(config, source.as_bytes(), mode);

    let mut output = String::with_capacity(source.len());
    format_module(&root, source.as_bytes(), &ctx, &mut output);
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

fn should_preserve_raw(node: &Node, ctx: &PythonCtx) -> bool {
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

fn is_block_level(node: &Node) -> bool {
    matches!(
        node.kind(),
        "function_definition" | "class_definition" | "decorated_definition"
    )
}

// ---------------------------------------------------------------------------
// Module (root)
// ---------------------------------------------------------------------------

fn format_module(node: &Node, src: &[u8], ctx: &PythonCtx, out: &mut String) {
    let mut cursor = node.walk();
    let children: Vec<Node> = node.named_children(&mut cursor).collect();

    for (i, child) in children.iter().enumerate() {
        if should_preserve_raw(child, ctx) {
            if i > 0 && !out.ends_with(ctx.nl.as_str()) {
                out.push_str(ctx.nl.as_str());
            }
            push_raw_node(child, src, out);
            if !out.ends_with(ctx.nl.as_str()) {
                out.push_str(ctx.nl.as_str());
            }
            continue;
        }

        if i > 0 {
            let prev = &children[i - 1];
            if is_block_level(child) || is_block_level(prev) {
                // Insert configurable blank lines between top-level definitions.
                // The loop emits (blank_lines_between_top_level) newlines which,
                // combined with the newline already emitted after the previous
                // statement, produces the correct number of blank lines.
                for _ in 0..ctx.blank_lines_between_top_level {
                    out.push_str(ctx.nl.as_str());
                }
            }
        }

        format_statement(child, src, ctx, out, 0);
        if !out.ends_with(ctx.nl.as_str()) {
            out.push_str(ctx.nl.as_str());
        }
    }
}

// ---------------------------------------------------------------------------
// Statement dispatcher
// ---------------------------------------------------------------------------

fn format_statement(node: &Node, src: &[u8], ctx: &PythonCtx, out: &mut String, depth: usize) {
    if should_preserve_raw(node, ctx) {
        out.push_str(&ind(ctx.indent, depth, ctx.tab));
        out.push_str(node.utf8_text(src).unwrap().trim());
        return;
    }

    match node.kind() {
        "function_definition" => format_function_def(node, src, ctx, out, depth),
        "class_definition" => format_class_def(node, src, ctx, out, depth),
        "decorated_definition" => format_decorated_def(node, src, ctx, out, depth),
        "if_statement" => format_if(node, src, ctx, out, depth),
        "for_statement" => format_for(node, src, ctx, out, depth),
        "while_statement" => format_while(node, src, ctx, out, depth),
        "try_statement" => format_try(node, src, ctx, out, depth),
        "with_statement" => format_with(node, src, ctx, out, depth),
        "import_statement" => format_import(node, src, ctx, out, depth),
        "import_from_statement" => format_import_from(node, src, ctx, out, depth),
        "expression_statement" => format_expression_statement(node, src, ctx, out, depth),
        "return_statement" => format_return(node, src, ctx, out, depth),
        "raise_statement" => format_raise(node, src, ctx, out, depth),
        "pass_statement" => {
            out.push_str(&ind(ctx.indent, depth, ctx.tab));
            out.push_str("pass");
        }
        "break_statement" => {
            out.push_str(&ind(ctx.indent, depth, ctx.tab));
            out.push_str("break");
        }
        "continue_statement" => {
            out.push_str(&ind(ctx.indent, depth, ctx.tab));
            out.push_str("continue");
        }
        "assert_statement" => format_assert(node, src, ctx, out, depth),
        "delete_statement" => format_simple_keyword_stmt(node, src, ctx, out, depth, "del"),
        "global_statement" => format_simple_keyword_stmt(node, src, ctx, out, depth, "global"),
        "nonlocal_statement" => format_simple_keyword_stmt(node, src, ctx, out, depth, "nonlocal"),
        "comment" => format_comment(node, src, ctx, out, depth),
        "match_statement" => format_match(node, src, ctx, out, depth),
        _ => {
            out.push_str(&ind(ctx.indent, depth, ctx.tab));
            out.push_str(node.utf8_text(src).unwrap().trim());
        }
    }
}

// ---------------------------------------------------------------------------
// Block (indented statement sequence)
// ---------------------------------------------------------------------------

fn format_block(node: &Node, src: &[u8], ctx: &PythonCtx, out: &mut String, depth: usize) {
    if should_preserve_raw(node, ctx) {
        push_raw_node(node, src, out);
        return;
    }

    let mut cursor = node.walk();
    let children: Vec<Node> = node.named_children(&mut cursor).collect();

    for (i, child) in children.iter().enumerate() {
        if i > 0 && (is_block_level(child) || is_block_level(&children[i - 1])) {
            out.push_str(ctx.nl.as_str());
        }
        format_statement(child, src, ctx, out, depth);
        if !out.ends_with(ctx.nl.as_str()) {
            out.push_str(ctx.nl.as_str());
        }
    }
}

// ---------------------------------------------------------------------------
// Function definition
// ---------------------------------------------------------------------------

fn format_function_def(node: &Node, src: &[u8], ctx: &PythonCtx, out: &mut String, depth: usize) {
    let prefix = ind(ctx.indent, depth, ctx.tab);
    out.push_str(&prefix);

    // Check for async
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if !child.is_named() && child.utf8_text(src).unwrap() == "async" {
            out.push_str("async ");
            break;
        }
    }

    out.push_str("def ");

    if let Some(name) = node.child_by_field_name("name") {
        out.push_str(name.utf8_text(src).unwrap().trim());
    }

    if let Some(params) = node.child_by_field_name("parameters") {
        format_parameters(&params, src, ctx, out);
    }

    if let Some(ret) = node.child_by_field_name("return_type") {
        out.push_str(" -> ");
        out.push_str(ret.utf8_text(src).unwrap().trim());
    }

    out.push(':');
    out.push_str(ctx.nl.as_str());

    if let Some(body) = node.child_by_field_name("body") {
        format_block(&body, src, ctx, out, depth + 1);
    }
}

// ---------------------------------------------------------------------------
// Class definition
// ---------------------------------------------------------------------------

fn format_class_def(node: &Node, src: &[u8], ctx: &PythonCtx, out: &mut String, depth: usize) {
    let prefix = ind(ctx.indent, depth, ctx.tab);
    out.push_str(&prefix);
    out.push_str("class ");

    if let Some(name) = node.child_by_field_name("name") {
        out.push_str(name.utf8_text(src).unwrap().trim());
    }

    if let Some(superclasses) = node.child_by_field_name("superclasses") {
        out.push_str(superclasses.utf8_text(src).unwrap().trim());
    }

    out.push(':');
    out.push_str(ctx.nl.as_str());

    if let Some(body) = node.child_by_field_name("body") {
        format_block(&body, src, ctx, out, depth + 1);
    }
}

// ---------------------------------------------------------------------------
// Decorated definition
// ---------------------------------------------------------------------------

fn format_decorated_def(node: &Node, src: &[u8], ctx: &PythonCtx, out: &mut String, depth: usize) {
    let prefix = ind(ctx.indent, depth, ctx.tab);
    let mut cursor = node.walk();

    for child in node.named_children(&mut cursor) {
        match child.kind() {
            "decorator" => {
                out.push_str(&prefix);
                out.push_str(child.utf8_text(src).unwrap().trim());
                out.push_str(ctx.nl.as_str());
            }
            _ => {
                format_statement(&child, src, ctx, out, depth);
            }
        }
    }
}

// ---------------------------------------------------------------------------
// if / elif / else
// ---------------------------------------------------------------------------

fn format_if(node: &Node, src: &[u8], ctx: &PythonCtx, out: &mut String, depth: usize) {
    let prefix = ind(ctx.indent, depth, ctx.tab);
    out.push_str(&prefix);
    out.push_str("if ");

    if let Some(cond) = node.child_by_field_name("condition") {
        format_expression(&cond, src, ctx, out);
    }

    out.push(':');
    out.push_str(ctx.nl.as_str());

    if let Some(consequence) = node.child_by_field_name("consequence") {
        format_block(&consequence, src, ctx, out, depth + 1);
    }

    // Handle elif and else clauses via the "alternative" field
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        match child.kind() {
            "elif_clause" => {
                out.push_str(&prefix);
                out.push_str("elif ");
                if let Some(cond) = child.child_by_field_name("condition") {
                    format_expression(&cond, src, ctx, out);
                }
                out.push(':');
                out.push_str(ctx.nl.as_str());
                if let Some(consequence) = child.child_by_field_name("consequence") {
                    format_block(&consequence, src, ctx, out, depth + 1);
                }
            }
            "else_clause" => {
                out.push_str(&prefix);
                out.push_str("else:");
                out.push_str(ctx.nl.as_str());
                if let Some(body) = child.child_by_field_name("body") {
                    format_block(&body, src, ctx, out, depth + 1);
                }
            }
            _ => {}
        }
    }
}

// ---------------------------------------------------------------------------
// for
// ---------------------------------------------------------------------------

fn format_for(node: &Node, src: &[u8], ctx: &PythonCtx, out: &mut String, depth: usize) {
    let prefix = ind(ctx.indent, depth, ctx.tab);
    out.push_str(&prefix);

    // Check for async
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if !child.is_named() && child.utf8_text(src).unwrap() == "async" {
            out.push_str("async ");
            break;
        }
    }

    out.push_str("for ");

    if let Some(left) = node.child_by_field_name("left") {
        format_expression(&left, src, ctx, out);
    }

    out.push_str(" in ");

    if let Some(right) = node.child_by_field_name("right") {
        format_expression(&right, src, ctx, out);
    }

    out.push(':');
    out.push_str(ctx.nl.as_str());

    if let Some(body) = node.child_by_field_name("body") {
        format_block(&body, src, ctx, out, depth + 1);
    }

    // else clause on for
    if let Some(alt) = node.child_by_field_name("alternative") {
        out.push_str(&prefix);
        out.push_str("else:");
        out.push_str(ctx.nl.as_str());
        if let Some(body) = alt.child_by_field_name("body") {
            format_block(&body, src, ctx, out, depth + 1);
        }
    }
}

// ---------------------------------------------------------------------------
// while
// ---------------------------------------------------------------------------

fn format_while(node: &Node, src: &[u8], ctx: &PythonCtx, out: &mut String, depth: usize) {
    let prefix = ind(ctx.indent, depth, ctx.tab);
    out.push_str(&prefix);
    out.push_str("while ");

    if let Some(cond) = node.child_by_field_name("condition") {
        format_expression(&cond, src, ctx, out);
    }

    out.push(':');
    out.push_str(ctx.nl.as_str());

    if let Some(body) = node.child_by_field_name("body") {
        format_block(&body, src, ctx, out, depth + 1);
    }

    if let Some(alt) = node.child_by_field_name("alternative") {
        out.push_str(&prefix);
        out.push_str("else:");
        out.push_str(ctx.nl.as_str());
        if let Some(body) = alt.child_by_field_name("body") {
            format_block(&body, src, ctx, out, depth + 1);
        }
    }
}

// ---------------------------------------------------------------------------
// try / except / finally
// ---------------------------------------------------------------------------

fn format_try(node: &Node, src: &[u8], ctx: &PythonCtx, out: &mut String, depth: usize) {
    let prefix = ind(ctx.indent, depth, ctx.tab);
    out.push_str(&prefix);
    out.push_str("try:");
    out.push_str(ctx.nl.as_str());

    if let Some(body) = node.child_by_field_name("body") {
        format_block(&body, src, ctx, out, depth + 1);
    }

    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        match child.kind() {
            "except_clause" => {
                out.push_str(&prefix);
                out.push_str("except");
                // exception type and alias
                let mut ec_cursor = child.walk();
                let mut has_expr = false;
                for ec_child in child.named_children(&mut ec_cursor) {
                    if ec_child.kind() == "block" {
                        continue;
                    }
                    if !has_expr {
                        out.push(' ');
                        has_expr = true;
                    }
                    format_expression(&ec_child, src, ctx, out);
                }
                out.push(':');
                out.push_str(ctx.nl.as_str());
                // block is the last named child
                let mut bc_cursor = child.walk();
                for ec_child in child.named_children(&mut bc_cursor) {
                    if ec_child.kind() == "block" {
                        format_block(&ec_child, src, ctx, out, depth + 1);
                        break;
                    }
                }
            }
            "except_group_clause" => {
                out.push_str(&prefix);
                out.push_str("except*");
                let mut ec_cursor = child.walk();
                let mut has_expr = false;
                for ec_child in child.named_children(&mut ec_cursor) {
                    if ec_child.kind() == "block" {
                        continue;
                    }
                    if !has_expr {
                        out.push(' ');
                        has_expr = true;
                    }
                    format_expression(&ec_child, src, ctx, out);
                }
                out.push(':');
                out.push_str(ctx.nl.as_str());
                let mut bc_cursor = child.walk();
                for ec_child in child.named_children(&mut bc_cursor) {
                    if ec_child.kind() == "block" {
                        format_block(&ec_child, src, ctx, out, depth + 1);
                        break;
                    }
                }
            }
            "else_clause" => {
                out.push_str(&prefix);
                out.push_str("else:");
                out.push_str(ctx.nl.as_str());
                if let Some(body) = child.child_by_field_name("body") {
                    format_block(&body, src, ctx, out, depth + 1);
                }
            }
            "finally_clause" => {
                out.push_str(&prefix);
                out.push_str("finally:");
                out.push_str(ctx.nl.as_str());
                // finally_clause's block is its named child
                let mut fc_cursor = child.walk();
                for fc_child in child.named_children(&mut fc_cursor) {
                    if fc_child.kind() == "block" {
                        format_block(&fc_child, src, ctx, out, depth + 1);
                        break;
                    }
                }
            }
            _ => {}
        }
    }
}

// ---------------------------------------------------------------------------
// with
// ---------------------------------------------------------------------------

fn format_with(node: &Node, src: &[u8], ctx: &PythonCtx, out: &mut String, depth: usize) {
    let prefix = ind(ctx.indent, depth, ctx.tab);
    out.push_str(&prefix);

    // Check for async
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if !child.is_named() && child.utf8_text(src).unwrap() == "async" {
            out.push_str("async ");
            break;
        }
    }

    out.push_str("with ");

    // with_clause contains with_item(s)
    let mut cursor2 = node.walk();
    let mut first_item = true;
    for child in node.named_children(&mut cursor2) {
        if child.kind() == "with_clause" {
            let mut wc_cursor = child.walk();
            for wc_child in child.named_children(&mut wc_cursor) {
                if wc_child.kind() == "with_item" {
                    if !first_item {
                        out.push_str(", ");
                    }
                    first_item = false;
                    format_expression(&wc_child, src, ctx, out);
                }
            }
        }
    }

    out.push(':');
    out.push_str(ctx.nl.as_str());

    if let Some(body) = node.child_by_field_name("body") {
        format_block(&body, src, ctx, out, depth + 1);
    }
}

// ---------------------------------------------------------------------------
// import / from import
// ---------------------------------------------------------------------------

fn format_import(node: &Node, src: &[u8], ctx: &PythonCtx, out: &mut String, depth: usize) {
    out.push_str(&ind(ctx.indent, depth, ctx.tab));
    out.push_str("import ");

    let mut cursor = node.walk();
    let mut first = true;
    for child in node.named_children(&mut cursor) {
        if !first {
            out.push_str(", ");
        }
        first = false;
        out.push_str(child.utf8_text(src).unwrap().trim());
    }
}

fn format_import_from(node: &Node, src: &[u8], ctx: &PythonCtx, out: &mut String, depth: usize) {
    out.push_str(&ind(ctx.indent, depth, ctx.tab));
    // Reconstruct: from MODULE import NAMES
    out.push_str(node.utf8_text(src).unwrap().trim());
}

// ---------------------------------------------------------------------------
// Expression statement
// ---------------------------------------------------------------------------

fn format_expression_statement(
    node: &Node,
    src: &[u8],
    ctx: &PythonCtx,
    out: &mut String,
    depth: usize,
) {
    out.push_str(&ind(ctx.indent, depth, ctx.tab));
    let mut cursor = node.walk();
    if let Some(child) = node.named_children(&mut cursor).next() {
        match child.kind() {
            "assignment" => format_assignment_expr(&child, src, ctx, out),
            "augmented_assignment" => format_augmented_assignment(&child, src, ctx, out),
            _ => format_expression(&child, src, ctx, out),
        }
    }
}

fn format_assignment_expr(node: &Node, src: &[u8], ctx: &PythonCtx, out: &mut String) {
    if let Some(left) = node.child_by_field_name("left") {
        format_expression(&left, src, ctx, out);
    }

    // Check for type annotation
    if let Some(type_node) = node.child_by_field_name("type") {
        out.push_str(": ");
        out.push_str(type_node.utf8_text(src).unwrap().trim());
    }

    if let Some(right) = node.child_by_field_name("right") {
        out.push_str(" = ");
        format_expression(&right, src, ctx, out);
    }
}

fn format_augmented_assignment(node: &Node, src: &[u8], ctx: &PythonCtx, out: &mut String) {
    if let Some(left) = node.child_by_field_name("left") {
        format_expression(&left, src, ctx, out);
    }

    if let Some(op) = node.child_by_field_name("operator") {
        out.push(' ');
        out.push_str(op.utf8_text(src).unwrap().trim());
        out.push(' ');
    } else {
        // fallback: find the operator token
        let mut cursor = node.walk();
        for child in node.children(&mut cursor) {
            if !child.is_named() {
                let text = child.utf8_text(src).unwrap().trim();
                if text.contains('=') && text != "=" {
                    out.push(' ');
                    out.push_str(text);
                    out.push(' ');
                    break;
                }
            }
        }
    }

    if let Some(right) = node.child_by_field_name("right") {
        format_expression(&right, src, ctx, out);
    }
}

// ---------------------------------------------------------------------------
// return / raise / assert
// ---------------------------------------------------------------------------

fn format_return(node: &Node, src: &[u8], ctx: &PythonCtx, out: &mut String, depth: usize) {
    out.push_str(&ind(ctx.indent, depth, ctx.tab));
    out.push_str("return");
    let mut cursor = node.walk();
    let exprs: Vec<Node> = node.named_children(&mut cursor).collect();
    if !exprs.is_empty() {
        out.push(' ');
        for (i, expr) in exprs.iter().enumerate() {
            if i > 0 {
                out.push_str(", ");
            }
            format_expression(expr, src, ctx, out);
        }
    }
}

fn format_raise(node: &Node, src: &[u8], ctx: &PythonCtx, out: &mut String, depth: usize) {
    out.push_str(&ind(ctx.indent, depth, ctx.tab));
    out.push_str("raise");
    let mut cursor = node.walk();
    let children: Vec<Node> = node.named_children(&mut cursor).collect();
    if !children.is_empty() {
        out.push(' ');
        // "raise EXPR" or "raise EXPR from EXPR"
        let text = node.utf8_text(src).unwrap().trim();
        let after_raise = text.strip_prefix("raise").unwrap().trim();
        out.push_str(after_raise);
    }
}

fn format_assert(node: &Node, src: &[u8], ctx: &PythonCtx, out: &mut String, depth: usize) {
    out.push_str(&ind(ctx.indent, depth, ctx.tab));
    out.push_str(node.utf8_text(src).unwrap().trim());
}

// ---------------------------------------------------------------------------
// del / global / nonlocal
// ---------------------------------------------------------------------------

fn format_simple_keyword_stmt(
    node: &Node,
    src: &[u8],
    ctx: &PythonCtx,
    out: &mut String,
    depth: usize,
    _keyword: &str,
) {
    out.push_str(&ind(ctx.indent, depth, ctx.tab));
    out.push_str(node.utf8_text(src).unwrap().trim());
}

// ---------------------------------------------------------------------------
// match
// ---------------------------------------------------------------------------

fn format_match(node: &Node, src: &[u8], ctx: &PythonCtx, out: &mut String, depth: usize) {
    // match is complex; preserve original formatting
    out.push_str(&ind(ctx.indent, depth, ctx.tab));
    // Re-indent the whole match block
    let text = node.utf8_text(src).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    for (i, line) in lines.iter().enumerate() {
        if i > 0 {
            out.push_str(ctx.nl.as_str());
            out.push_str(&ind(ctx.indent, depth, ctx.tab));
        }
        out.push_str(line.trim_start());
    }
}

// ---------------------------------------------------------------------------
// Comment
// ---------------------------------------------------------------------------

fn format_comment(node: &Node, src: &[u8], ctx: &PythonCtx, out: &mut String, depth: usize) {
    out.push_str(&ind(ctx.indent, depth, ctx.tab));
    out.push_str(node.utf8_text(src).unwrap().trim());
}

// ---------------------------------------------------------------------------
// Parameters
// ---------------------------------------------------------------------------

fn format_parameters(node: &Node, src: &[u8], ctx: &PythonCtx, out: &mut String) {
    out.push('(');
    let mut cursor = node.walk();
    let params: Vec<Node> = node.named_children(&mut cursor).collect();
    for (i, param) in params.iter().enumerate() {
        if i > 0 {
            out.push_str(", ");
        }
        match param.kind() {
            "identifier" => out.push_str(param.utf8_text(src).unwrap().trim()),
            "default_parameter" => {
                if let Some(name) = param.child_by_field_name("name") {
                    out.push_str(name.utf8_text(src).unwrap().trim());
                }
                out.push('=');
                if let Some(value) = param.child_by_field_name("value") {
                    format_expression(&value, src, ctx, out);
                }
            }
            "typed_parameter" => {
                // name: type
                out.push_str(param.utf8_text(src).unwrap().trim());
            }
            "typed_default_parameter" => {
                if let Some(name) = param.child_by_field_name("name") {
                    out.push_str(name.utf8_text(src).unwrap().trim());
                }
                if let Some(type_node) = param.child_by_field_name("type") {
                    out.push_str(": ");
                    out.push_str(type_node.utf8_text(src).unwrap().trim());
                }
                out.push_str(" = ");
                if let Some(value) = param.child_by_field_name("value") {
                    format_expression(&value, src, ctx, out);
                }
            }
            "list_splat_pattern" | "dictionary_splat_pattern" => {
                out.push_str(param.utf8_text(src).unwrap().trim());
            }
            "keyword_separator" => out.push('*'),
            "positional_separator" => out.push('/'),
            "tuple_pattern" => out.push_str(param.utf8_text(src).unwrap().trim()),
            _ => out.push_str(param.utf8_text(src).unwrap().trim()),
        }
    }
    out.push(')');
}

// ---------------------------------------------------------------------------
// Quote style normalisation for string literals
// ---------------------------------------------------------------------------

/// Normalise a Python string literal's quotes according to the configured style.
///
/// Rules:
///  - Triple-quoted strings (docstrings / multi-line) are always normalised to `"""`.
///  - For single-line strings, convert quote character only when the string body
///    does **not** contain an unescaped occurrence of the target quote (doing so
///    would require introducing new escapes, which we avoid).
fn normalize_string_quotes(raw: &str, style: QuoteStyle) -> String {
    // Detect optional prefix (r, b, f, u, rb, br, etc.)
    let lower = raw.to_ascii_lowercase();
    let mut prefix_len = 0;
    for ch in lower.chars() {
        if matches!(ch, 'r' | 'b' | 'u' | 'f') {
            prefix_len += ch.len_utf8();
        } else {
            break;
        }
    }
    let prefix = &raw[..prefix_len];
    let after_prefix = &raw[prefix_len..];

    // Determine current quote style (triple vs single, ' vs ")
    let is_triple = after_prefix.starts_with("\"\"\"") || after_prefix.starts_with("'''");

    if is_triple {
        // Always normalise triple-quoted strings to """
        let (body, _cur_quote) = if after_prefix.starts_with("\"\"\"") {
            (&after_prefix[3..after_prefix.len() - 3], "\"\"\"")
        } else {
            (&after_prefix[3..after_prefix.len() - 3], "'''")
        };
        return format!("{prefix}\"\"\"{body}\"\"\"");
    }

    // Single-line string
    let cur_quote_char = after_prefix.as_bytes()[0];
    let target_quote_char: u8 = match style {
        QuoteStyle::Single => b'\'',
        QuoteStyle::Double => b'"',
    };

    if cur_quote_char == target_quote_char {
        // Already the right style
        return raw.to_string();
    }

    let body = &after_prefix[1..after_prefix.len() - 1];

    // Check whether the body contains an unescaped target quote.
    // If so, keep the original quotes to avoid needing new escapes.
    let target_char = target_quote_char as char;
    let mut chars = body.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            // Skip the escaped character
            chars.next();
            continue;
        }
        if ch == target_char {
            // Body contains the target quote unescaped; keep original
            return raw.to_string();
        }
    }

    let target_q = target_char;
    // Un-escape old quote chars in body, and escape if needed (shouldn't be needed
    // since we checked the body doesn't contain the target).
    // We also need to un-escape the current quote character that was escaped in
    // the original string.
    let cur_char = cur_quote_char as char;
    let mut new_body = String::with_capacity(body.len());
    let mut body_chars = body.chars().peekable();
    while let Some(ch) = body_chars.next() {
        if ch == '\\' {
            if let Some(&next) = body_chars.peek() {
                if next == cur_char {
                    // Un-escape: was \' or \" for the old quote style
                    new_body.push(next);
                    body_chars.next();
                    continue;
                }
            }
            new_body.push(ch);
        } else {
            new_body.push(ch);
        }
    }

    format!("{prefix}{target_q}{new_body}{target_q}")
}

// ---------------------------------------------------------------------------
// Expression (mostly preserve original text)
// ---------------------------------------------------------------------------

fn format_expression(node: &Node, src: &[u8], ctx: &PythonCtx, out: &mut String) {
    match node.kind() {
        "binary_operator" => {
            if let Some(left) = node.child_by_field_name("left") {
                format_expression(&left, src, ctx, out);
            }
            if let Some(op) = node.child_by_field_name("operator") {
                out.push(' ');
                out.push_str(op.utf8_text(src).unwrap().trim());
                out.push(' ');
            }
            if let Some(right) = node.child_by_field_name("right") {
                format_expression(&right, src, ctx, out);
            }
        }
        "comparison_operator" => {
            // children alternate: expr, op, expr, op, expr ...
            let mut cursor = node.walk();
            let mut first = true;
            for child in node.children(&mut cursor) {
                if child.is_named() {
                    if !first {
                        out.push(' ');
                    }
                    format_expression(&child, src, ctx, out);
                    first = false;
                } else {
                    let text = child.utf8_text(src).unwrap().trim();
                    if !text.is_empty() {
                        out.push(' ');
                        out.push_str(text);
                    }
                }
            }
        }
        "boolean_operator" => {
            if let Some(left) = node.child_by_field_name("left") {
                format_expression(&left, src, ctx, out);
            }
            if let Some(op) = node.child_by_field_name("operator") {
                out.push(' ');
                out.push_str(op.utf8_text(src).unwrap().trim());
                out.push(' ');
            }
            if let Some(right) = node.child_by_field_name("right") {
                format_expression(&right, src, ctx, out);
            }
        }
        "not_operator" => {
            out.push_str("not ");
            if let Some(arg) = node.child_by_field_name("argument") {
                format_expression(&arg, src, ctx, out);
            }
        }
        "unary_operator" => {
            if let Some(op) = node.child_by_field_name("operator") {
                out.push_str(op.utf8_text(src).unwrap());
            }
            if let Some(arg) = node.child_by_field_name("argument") {
                format_expression(&arg, src, ctx, out);
            }
        }
        "parenthesized_expression" => {
            out.push('(');
            let mut cursor = node.walk();
            for child in node.named_children(&mut cursor) {
                format_expression(&child, src, ctx, out);
            }
            out.push(')');
        }
        "call" => {
            if let Some(func) = node.child_by_field_name("function") {
                format_expression(&func, src, ctx, out);
            }
            if let Some(args) = node.child_by_field_name("arguments") {
                format_argument_list(&args, src, ctx, out);
            }
        }
        "attribute" => {
            if let Some(obj) = node.child_by_field_name("object") {
                format_expression(&obj, src, ctx, out);
            }
            out.push('.');
            if let Some(attr) = node.child_by_field_name("attribute") {
                out.push_str(attr.utf8_text(src).unwrap().trim());
            }
        }
        "subscript" => {
            if let Some(value) = node.child_by_field_name("value") {
                format_expression(&value, src, ctx, out);
            }
            out.push('[');
            if let Some(sub) = node.child_by_field_name("subscript") {
                format_expression(&sub, src, ctx, out);
            }
            out.push(']');
        }
        "as_pattern" => {
            // expr as name
            let mut cursor = node.walk();
            let mut first = true;
            for child in node.named_children(&mut cursor) {
                if child.kind() == "as_pattern_target" {
                    out.push_str(" as ");
                    if let Some(alias) = child.child_by_field_name("alias") {
                        out.push_str(alias.utf8_text(src).unwrap().trim());
                    } else {
                        // The identifier is a direct child
                        let mut tc = child.walk();
                        if let Some(id) = child.named_children(&mut tc).next() {
                            out.push_str(id.utf8_text(src).unwrap().trim());
                        }
                    }
                } else {
                    if !first {
                        out.push(' ');
                    }
                    format_expression(&child, src, ctx, out);
                    first = false;
                }
            }
        }
        "with_item" => {
            // value [as alias]
            if let Some(value) = node.child_by_field_name("value") {
                format_expression(&value, src, ctx, out);
            } else {
                // Older grammar structure
                out.push_str(node.utf8_text(src).unwrap().trim());
            }
        }
        "conditional_expression" => {
            // body if condition else alternative (Python ternary)
            out.push_str(node.utf8_text(src).unwrap().trim());
        }
        "lambda" => {
            out.push_str("lambda");
            if let Some(params) = node.child_by_field_name("parameters") {
                out.push(' ');
                // lambda_parameters: just identifiers separated by commas
                let mut cursor = params.walk();
                let children: Vec<Node> = params.named_children(&mut cursor).collect();
                for (i, child) in children.iter().enumerate() {
                    if i > 0 {
                        out.push_str(", ");
                    }
                    out.push_str(child.utf8_text(src).unwrap().trim());
                }
            }
            out.push_str(": ");
            if let Some(body) = node.child_by_field_name("body") {
                format_expression(&body, src, ctx, out);
            }
        }
        "tuple" => {
            // Check if it has parens
            let text = node.utf8_text(src).unwrap();
            let has_parens = text.starts_with('(');
            if has_parens {
                out.push('(');
            }
            let mut cursor = node.walk();
            let elements: Vec<Node> = node.named_children(&mut cursor).collect();
            for (i, elem) in elements.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                format_expression(elem, src, ctx, out);
            }
            if elements.len() == 1 {
                out.push(',');
            }
            if has_parens {
                out.push(')');
            }
        }
        "list" | "set" => {
            let (open, close) = if node.kind() == "list" {
                ('[', ']')
            } else {
                ('{', '}')
            };
            out.push(open);
            let mut cursor = node.walk();
            let elements: Vec<Node> = node.named_children(&mut cursor).collect();
            for (i, elem) in elements.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                format_expression(elem, src, ctx, out);
            }
            out.push(close);
        }
        "dictionary" => {
            out.push('{');
            let mut cursor = node.walk();
            let pairs: Vec<Node> = node.named_children(&mut cursor).collect();
            for (i, pair) in pairs.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                if pair.kind() == "pair" {
                    if let Some(key) = pair.child_by_field_name("key") {
                        format_expression(&key, src, ctx, out);
                    }
                    out.push_str(": ");
                    if let Some(value) = pair.child_by_field_name("value") {
                        format_expression(&value, src, ctx, out);
                    }
                } else {
                    // dictionary_splat etc
                    out.push_str(pair.utf8_text(src).unwrap().trim());
                }
            }
            out.push('}');
        }
        // Complex expressions: preserve original text
        "list_comprehension"
        | "dictionary_comprehension"
        | "set_comprehension"
        | "generator_expression" => {
            out.push_str(node.utf8_text(src).unwrap().trim());
        }
        "string" => {
            let raw = node.utf8_text(src).unwrap();
            out.push_str(&normalize_string_quotes(raw, ctx.quote_style));
        }
        "concatenated_string" => {
            // A concatenated_string has multiple string children.
            // Normalise each one individually.
            let mut cursor = node.walk();
            let mut first = true;
            for child in node.named_children(&mut cursor) {
                if child.kind() == "string" {
                    if !first {
                        out.push(' ');
                    }
                    first = false;
                    let raw = child.utf8_text(src).unwrap();
                    out.push_str(&normalize_string_quotes(raw, ctx.quote_style));
                } else {
                    if !first {
                        out.push(' ');
                    }
                    first = false;
                    out.push_str(child.utf8_text(src).unwrap());
                }
            }
        }
        "integer" | "float" | "true" | "false" | "none" | "identifier" | "ellipsis" | "type" => {
            out.push_str(node.utf8_text(src).unwrap());
        }
        "await" => {
            out.push_str("await ");
            let mut cursor = node.walk();
            if let Some(child) = node.named_children(&mut cursor).next() {
                format_expression(&child, src, ctx, out);
            }
        }
        "yield" => {
            out.push_str(node.utf8_text(src).unwrap().trim());
        }
        "starred_expression" => {
            out.push('*');
            let mut cursor = node.walk();
            if let Some(child) = node.named_children(&mut cursor).next() {
                format_expression(&child, src, ctx, out);
            }
        }
        "slice" => {
            out.push_str(node.utf8_text(src).unwrap().trim());
        }
        _ => {
            out.push_str(node.utf8_text(src).unwrap().trim());
        }
    }
}

fn format_argument_list(node: &Node, src: &[u8], ctx: &PythonCtx, out: &mut String) {
    out.push('(');
    let mut cursor = node.walk();
    let args: Vec<Node> = node.named_children(&mut cursor).collect();
    for (i, arg) in args.iter().enumerate() {
        if i > 0 {
            out.push_str(", ");
        }
        match arg.kind() {
            "keyword_argument" => {
                if let Some(name) = arg.child_by_field_name("name") {
                    out.push_str(name.utf8_text(src).unwrap().trim());
                }
                out.push('=');
                if let Some(value) = arg.child_by_field_name("value") {
                    format_expression(&value, src, ctx, out);
                }
            }
            "dictionary_splat" => {
                out.push_str("**");
                let mut sc = arg.walk();
                if let Some(child) = arg.named_children(&mut sc).next() {
                    format_expression(&child, src, ctx, out);
                }
            }
            "list_splat" => {
                out.push('*');
                let mut sc = arg.walk();
                if let Some(child) = arg.named_children(&mut sc).next() {
                    format_expression(&child, src, ctx, out);
                }
            }
            _ => format_expression(arg, src, ctx, out),
        }
    }
    out.push(')');
}

#[cfg(test)]
mod tests {
    use super::*;
    use reformat_api::formatter::FormatConfig;

    fn fmt(input: &str) -> String {
        let f = PythonFormatter;
        f.format(input, &FormatConfig::default()).unwrap()
    }

    #[test]
    fn test_simple_assignment() {
        assert_eq!(fmt("x = 42"), "x = 42\n");
    }

    #[test]
    fn test_multiple_assignments() {
        assert_eq!(fmt("x = 1\ny = 2"), "x = 1\ny = 2\n");
    }

    #[test]
    fn test_function_definition() {
        let input = "def greet(name):\n    return name";
        let expected = "def greet(name):\n    return name\n";
        assert_eq!(fmt(input), expected);
    }

    #[test]
    fn test_function_with_types() {
        let input = "def greet(name: str = \"world\") -> str:\n    return name";
        let expected = "def greet(name: str = \"world\") -> str:\n    return name\n";
        assert_eq!(fmt(input), expected);
    }

    #[test]
    fn test_class_definition() {
        let input = "class MyClass:\n    pass";
        let expected = "class MyClass:\n    pass\n";
        assert_eq!(fmt(input), expected);
    }

    #[test]
    fn test_class_with_bases() {
        let input = "class Child(Parent):\n    pass";
        let expected = "class Child(Parent):\n    pass\n";
        assert_eq!(fmt(input), expected);
    }

    #[test]
    fn test_if_elif_else() {
        let input = "if x > 0:\n    print(x)\nelif x == 0:\n    pass\nelse:\n    print(-x)";
        let expected = "if x > 0:\n    print(x)\nelif x == 0:\n    pass\nelse:\n    print(-x)\n";
        assert_eq!(fmt(input), expected);
    }

    #[test]
    fn test_for_loop() {
        let input = "for i in range(10):\n    print(i)";
        let expected = "for i in range(10):\n    print(i)\n";
        assert_eq!(fmt(input), expected);
    }

    #[test]
    fn test_while_loop() {
        let input = "while True:\n    break";
        let expected = "while True:\n    break\n";
        assert_eq!(fmt(input), expected);
    }

    #[test]
    fn test_try_except_finally() {
        let input =
            "try:\n    foo()\nexcept Exception as e:\n    print(e)\nfinally:\n    cleanup()";
        let expected =
            "try:\n    foo()\nexcept Exception as e:\n    print(e)\nfinally:\n    cleanup()\n";
        assert_eq!(fmt(input), expected);
    }

    #[test]
    fn test_with_statement() {
        let input = "with open(\"f.txt\") as f:\n    data = f.read()";
        let expected = "with open(\"f.txt\") as f:\n    data = f.read()\n";
        assert_eq!(fmt(input), expected);
    }

    #[test]
    fn test_import() {
        assert_eq!(fmt("import os"), "import os\n");
    }

    #[test]
    fn test_from_import() {
        assert_eq!(fmt("from sys import argv"), "from sys import argv\n");
    }

    #[test]
    fn test_decorator() {
        let input = "@staticmethod\ndef foo():\n    pass";
        let expected = "@staticmethod\ndef foo():\n    pass\n";
        assert_eq!(fmt(input), expected);
    }

    #[test]
    fn test_lambda() {
        assert_eq!(fmt("f = lambda x, y: x + y"), "f = lambda x, y: x + y\n");
    }

    #[test]
    fn test_comment_preserved() {
        let input = "# A comment\nx = 1";
        let expected = "# A comment\nx = 1\n";
        assert_eq!(fmt(input), expected);
    }

    #[test]
    fn test_blank_line_around_functions() {
        let input = "x = 1\n\ndef foo():\n    pass\n\ndef bar():\n    pass";
        let expected = "x = 1\n\n\ndef foo():\n    pass\n\n\ndef bar():\n    pass\n";
        assert_eq!(fmt(input), expected);
    }

    #[test]
    fn test_nested_indentation() {
        let input = "def foo():\n    if True:\n        for i in range(3):\n            print(i)";
        let expected =
            "def foo():\n    if True:\n        for i in range(3):\n            print(i)\n";
        assert_eq!(fmt(input), expected);
    }

    #[test]
    fn test_list_and_dict() {
        assert_eq!(fmt("x = [1, 2, 3]"), "x = [1, 2, 3]\n");
        assert_eq!(fmt("x = {\"a\": 1}"), "x = {\"a\": 1}\n");
    }

    #[test]
    fn test_idempotent() {
        let input = "def foo(x: int = 0) -> str:\n    if x > 0:\n        return str(x)\n    return \"zero\"\n";
        let first = fmt(input);
        let second = fmt(&first);
        assert_eq!(first, second);
    }

    #[test]
    fn test_parse_error() {
        let f = PythonFormatter;
        assert!(f.format("def (broken", &FormatConfig::default()).is_err());
    }

    #[test]
    fn test_crlf() {
        let f = PythonFormatter;
        let config = FormatConfig::default();
        let result = f.format("x = 1\r\ny = 2\r\n", &config).unwrap();
        assert!(result.contains("\r\n"));
    }

    // --- Config: indent_size ---

    fn fmt_with(config: FormatConfig, input: &str) -> String {
        let f = PythonFormatter;
        f.format(input, &config).unwrap()
    }

    fn python_config(options: &[(&str, &str)]) -> FormatConfig {
        let mut config = FormatConfig::default();
        for (key, value) in options {
            config.set_language_option(*key, *value);
        }
        config
    }

    #[test]
    fn test_config_indent_size_2() {
        let config = FormatConfig {
            indent_size: Some(2),
            ..FormatConfig::default()
        };
        assert_eq!(
            fmt_with(config, "def foo():\n    pass"),
            "def foo():\n  pass\n"
        );
    }

    #[test]
    fn test_config_indent_size_2_nested() {
        let config = FormatConfig {
            indent_size: Some(2),
            ..FormatConfig::default()
        };
        assert_eq!(
            fmt_with(config, "if True:\n    if False:\n        pass"),
            "if True:\n  if False:\n    pass\n"
        );
    }

    #[test]
    fn test_config_indent_size_8() {
        let config = FormatConfig {
            indent_size: Some(8),
            ..FormatConfig::default()
        };
        assert_eq!(
            fmt_with(config, "def foo():\n    return 1"),
            "def foo():\n        return 1\n"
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
            fmt_with(config, "def foo():\n    return 1"),
            "def foo():\n\treturn 1\n"
        );
    }

    #[test]
    fn test_config_indent_tab_nested() {
        let config = FormatConfig {
            indent_style: Some(reformat_api::formatter::IndentStyle::Tab),
            ..FormatConfig::default()
        };
        assert_eq!(
            fmt_with(config, "if True:\n    if False:\n        pass"),
            "if True:\n\tif False:\n\t\tpass\n"
        );
    }

    #[test]
    fn test_config_indent_tab_class() {
        let config = FormatConfig {
            indent_style: Some(reformat_api::formatter::IndentStyle::Tab),
            ..FormatConfig::default()
        };
        assert_eq!(
            fmt_with(config, "class Foo:\n    def bar(self):\n        pass"),
            "class Foo:\n\tdef bar(self):\n\t\tpass\n"
        );
    }

    // --- Config: line_ending ---

    #[test]
    fn test_config_line_ending_crlf() {
        let config = FormatConfig {
            line_ending: Some(reformat_api::formatter::LineEnding::CrLf),
            ..FormatConfig::default()
        };
        let result = fmt_with(config, "x = 1\ny = 2");
        assert!(result.contains("\r\n"));
        assert_eq!(result, "x = 1\r\ny = 2\r\n");
    }

    #[test]
    fn test_config_line_ending_lf_override() {
        let config = FormatConfig {
            line_ending: Some(reformat_api::formatter::LineEnding::Lf),
            ..FormatConfig::default()
        };
        let result = fmt_with(config, "x = 1\r\ny = 2\r\n");
        assert!(!result.contains("\r\n"));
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
            fmt_with(config, "def foo():\n    return 1"),
            "def foo():\r\n\treturn 1\r\n"
        );
    }

    #[test]
    fn test_config_combined_indent_2_space() {
        let config = FormatConfig {
            indent_size: Some(2),
            indent_style: Some(reformat_api::formatter::IndentStyle::Space),
            ..FormatConfig::default()
        };
        assert_eq!(
            fmt_with(config, "class Foo:\n    def bar(self):\n        pass"),
            "class Foo:\n  def bar(self):\n    pass\n"
        );
    }

    // --- Config: python_quote_style ---

    #[test]
    fn test_python_quote_style_single() {
        let config = python_config(&[("python_quote_style", "single")]);
        // Double-quoted strings should be converted to single quotes
        assert_eq!(fmt_with(config, "x = \"hello\""), "x = 'hello'\n");
    }

    #[test]
    fn test_python_quote_style_double() {
        let config = python_config(&[("python_quote_style", "double")]);
        // Single-quoted strings should be converted to double quotes
        assert_eq!(fmt_with(config, "x = 'hello'"), "x = \"hello\"\n");
    }

    #[test]
    fn test_python_quote_style_no_change_when_contains_target() {
        let config = python_config(&[("python_quote_style", "single")]);
        // String contains a single quote, so keep double quotes
        assert_eq!(fmt_with(config, "x = \"it's fine\""), "x = \"it's fine\"\n");
    }

    #[test]
    fn test_python_quote_style_triple_always_double() {
        let config = python_config(&[("python_quote_style", "single")]);
        // Even with single-quote style, triple-quoted strings become """
        assert_eq!(
            fmt_with(config, "x = '''docstring'''"),
            "x = \"\"\"docstring\"\"\"\n"
        );
    }

    #[test]
    fn test_python_quote_style_prefix_preserved() {
        let config = python_config(&[("python_quote_style", "single")]);
        assert_eq!(
            fmt_with(config, "x = f\"hello {name}\""),
            "x = f'hello {name}'\n"
        );
    }

    // --- Config: python_blank_lines_between_top_level ---

    #[test]
    fn test_python_blank_lines_1() {
        let config = python_config(&[("python_blank_lines_between_top_level", "1")]);
        let input = "def foo():\n    pass\n\n\ndef bar():\n    pass";
        let expected = "def foo():\n    pass\n\ndef bar():\n    pass\n";
        assert_eq!(fmt_with(config, input), expected);
    }

    #[test]
    fn test_python_blank_lines_default_2() {
        // Default: 2 blank lines between top-level (but default config is
        // FormatConfig::default() which has None, so the PythonCtx default of 2
        // is used via unwrap_or).
        // Note: with default config (no python_blank_lines_between_top_level set)
        // the ctx defaults to 2.
        let config = python_config(&[("python_blank_lines_between_top_level", "2")]);
        let input = "def foo():\n    pass\ndef bar():\n    pass";
        let expected = "def foo():\n    pass\n\n\ndef bar():\n    pass\n";
        assert_eq!(fmt_with(config, input), expected);
    }

    #[test]
    fn test_python_blank_lines_0() {
        let config = python_config(&[("python_blank_lines_between_top_level", "0")]);
        let input = "def foo():\n    pass\n\n\ndef bar():\n    pass";
        let expected = "def foo():\n    pass\ndef bar():\n    pass\n";
        assert_eq!(fmt_with(config, input), expected);
    }

    // --- normalize_string_quotes unit tests ---

    #[test]
    fn test_normalize_double_to_single() {
        assert_eq!(
            normalize_string_quotes("\"hello\"", QuoteStyle::Single),
            "'hello'"
        );
    }

    #[test]
    fn test_normalize_single_to_double() {
        assert_eq!(
            normalize_string_quotes("'hello'", QuoteStyle::Double),
            "\"hello\""
        );
    }

    #[test]
    fn test_normalize_already_correct() {
        assert_eq!(
            normalize_string_quotes("'hello'", QuoteStyle::Single),
            "'hello'"
        );
    }

    #[test]
    fn test_normalize_skip_when_body_has_target() {
        // Body contains a single quote, so skip conversion to single
        assert_eq!(
            normalize_string_quotes("\"it's\"", QuoteStyle::Single),
            "\"it's\""
        );
    }

    #[test]
    fn test_normalize_triple_to_double() {
        assert_eq!(
            normalize_string_quotes("'''doc'''", QuoteStyle::Single),
            "\"\"\"doc\"\"\""
        );
    }

    #[test]
    fn test_normalize_triple_already_double() {
        assert_eq!(
            normalize_string_quotes("\"\"\"doc\"\"\"", QuoteStyle::Single),
            "\"\"\"doc\"\"\""
        );
    }

    #[test]
    fn test_normalize_with_prefix() {
        assert_eq!(
            normalize_string_quotes("f\"hello\"", QuoteStyle::Single),
            "f'hello'"
        );
        assert_eq!(
            normalize_string_quotes("rb\"hello\"", QuoteStyle::Single),
            "rb'hello'"
        );
    }

    #[test]
    fn test_normalize_unescape_old_quote() {
        // When converting "it\'s" (double-quoted, escaped single) to single style,
        // the body contains \' which should remain as-is because the target is '
        // and the body contains an unescaped '. Wait, let's reconsider:
        // "it\'s" -> the body is: it\'s
        // Converting to single: body has unescaped ' at position after \,
        // but \' is an escaped single quote. Let's check more carefully.
        // In "it\'s", the body is literally: it\'s
        // Walking chars: i, t, \, ', s
        // The \ escapes the ', so ' is escaped. But then 's' follows.
        // Actually re-reading: "it\'s" - that's a double-quoted string with body it\'s
        // The \' in a double-quoted string is just a literal backslash-quote (not needed).
        // When checking for unescaped target (single quote): i, t, \(skip next: '), s
        // So there's no unescaped single quote -> we'd convert.
        // After conversion: 'it\'s' -- hmm, that contains an escaped single quote.
        // Actually wait, in double-quoted Python "it\'s" the \' is unnecessary
        // escaping. The body is it\'s. When converting to single quotes, we'd
        // produce 'it\'s' which is actually valid Python (the \' escapes the quote).
        // But our function would un-escape the old quote char (") not the (').
        // Since old quote is " and there's no \" in body, no un-escaping happens.
        // The result is: 'it\'s' which is valid.
        //
        // A simpler test: converting 'he said \"hi\"' to double quotes should
        // un-escape the \" to produce "he said "hi"" -- wait that's wrong.
        // Let me think again. Actually in 'he said \"hi\"' the old quote char is '.
        // The body is: he said \"hi\"
        // For target double: check unescaped " in body: h,e, ,s,a,i,d, ,\(skip "),h,i,\(skip ")
        // No unescaped double quotes. Good, we can convert.
        // Un-escape old quote char (') in body: there are no \' sequences.
        // Result: "he said \"hi\"" -- but that has unnecessary escapes for " inside "".
        // Actually wait, those are escaped double quotes inside the body which would be
        // problematic. But the check found no *unescaped* double quotes - the \" pairs
        // are escaped. So the body after un-escaping old quote (no-op since no \' exists):
        // he said \"hi\" -> this put inside "" gives "he said \"hi\"" which is valid Python.
        //
        // Let's test a clear case: 'he\'s' -> converting to double:
        // old quote = ', target = "
        // body = he\'s
        // Check unescaped ": none found -> can convert
        // Un-escape old quote: \' -> ' so body becomes: he's
        // Result: "he's" -- correct!
        assert_eq!(
            normalize_string_quotes("'he\\'s'", QuoteStyle::Double),
            "\"he's\""
        );
    }
}

pub fn python_plugin_metadata() -> PluginMetadata {
    let mut supported_options = reformat_api::formatter::common_option_descriptors();
    supported_options.extend([
        reformat_api::formatter::enum_option("python_quote_style", &["single", "double"]),
        reformat_api::formatter::bool_option("python_trailing_comma"),
        reformat_api::formatter::bool_option("python_magic_trailing_comma"),
        reformat_api::formatter::int_option("python_blank_lines_after_imports"),
        reformat_api::formatter::int_option("python_blank_lines_between_methods"),
        reformat_api::formatter::int_option("python_blank_lines_between_top_level"),
    ]);

    PluginMetadata {
        name: "reformat-plugin-python".into(),
        version: env!("CARGO_PKG_VERSION").into(),
        api_version: PLUGIN_API_VERSION,
        languages: vec![LanguageDescriptor {
            name: "python".into(),
            extensions: vec!["py".into()],
        }],
        supported_options,
    }
}

pub fn python_plugin_run(request: PluginRequest) -> PluginResponse {
    let source = match request.task.source_utf8() {
        Ok(source) => source,
        Err(error) => return PluginResponse::Error(error),
    };
    let config = match config_from_options(Language::Python, &request.task.task.options) {
        Ok(config) => config,
        Err(error) => return PluginResponse::Error(PluginError::new(error)),
    };

    match format_with_mode(source, &config, request.task.task.mode) {
        Ok(code) => PluginResponse::Done(FormatOutput::from(code)),
        Err(error) => PluginResponse::Error(PluginError::new(error.to_string())),
    }
}

reformat_api::export_plugin!(python_plugin_metadata, python_plugin_run);

#[cfg(test)]
mod plugin_tests {
    use reformat_api::{ContentRef, FormatTask, PluginResponse, ResolvedTask};

    use super::*;

    #[test]
    fn metadata_declares_python_language() {
        let metadata = python_plugin_metadata();

        assert_eq!(metadata.name, "reformat-plugin-python");
        assert_eq!(metadata.languages[0].name, "python");
        assert_eq!(metadata.languages[0].extensions, vec!["py"]);
    }

    #[test]
    fn plugin_formats_python_with_common_and_language_options() {
        let response = python_plugin_run(reformat_api::PluginRequest {
            task: ResolvedTask {
                task: FormatTask {
                    task_id: 1,
                    parent_task_id: None,
                    slot: None,
                    language: "python".into(),
                    mode: reformat_api::ExecutionMode::Strict,
                    filepath: Some("test.py".into()),
                    source_ref: ContentRef {
                        content_id: 1,
                        start: 0,
                        end: 14,
                    },
                    options: serde_json::json!({
                        "python_quote_style": "single"
                    }),
                },
                source: "x = \"hello\"".into(),
            },
            child_results: Vec::new(),
        });

        match response {
            PluginResponse::Done(output) => {
                assert_eq!(output.code_utf8().unwrap(), "x = 'hello'\n");
            }
            PluginResponse::Spawn(_) => panic!("python plugin should not spawn child tasks"),
            PluginResponse::Error(error) => panic!("unexpected plugin error: {}", error.message),
        }
    }

    #[test]
    fn plugin_formats_valid_prefix_and_preserves_invalid_suffix_in_editor_mode() {
        let response = python_plugin_run(reformat_api::PluginRequest {
            task: ResolvedTask {
                task: FormatTask {
                    task_id: 1,
                    parent_task_id: None,
                    slot: None,
                    language: "python".into(),
                    mode: reformat_api::ExecutionMode::Editor,
                    filepath: Some("test.py".into()),
                    source_ref: ContentRef {
                        content_id: 1,
                        start: 0,
                        end: 27,
                    },
                    options: serde_json::Value::Null,
                },
                source: b"x = \"hello\"\nprint(".to_vec(),
            },
            child_results: Vec::new(),
        });

        match response {
            PluginResponse::Done(output) => {
                assert_eq!(output.code_utf8().unwrap(), "x = \"hello\"\nprint(\n");
            }
            PluginResponse::Spawn(_) => panic!("python plugin should not spawn child tasks"),
            PluginResponse::Error(error) => panic!("unexpected plugin error: {}", error.message),
        }
    }
}
