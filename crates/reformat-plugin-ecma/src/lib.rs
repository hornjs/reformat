use anyhow::{Result, anyhow};
use tree_sitter::{Language, Node, Parser};

use reformat_api::{
    ExecutionMode,
    formatter::{FormatConfig, IndentStyle, LineEnding, QuoteStyle},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuoteProps {
    AsNeeded,
    Consistent,
    Preserve,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OperatorLinebreak {
    Before,
    After,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BraceStyle {
    SameLine,
    NextLine,
    Stroustrup,
}

pub struct Ctx {
    pub indent: usize,
    pub nl: LineEnding,
    pub tab: bool,
    pub mode: ExecutionMode,
    pub semi: bool,
    pub trailing_comma: bool,
    pub arrow_parens: bool,
    pub quote_style: Option<QuoteStyle>,
    pub jsx_bracket_same_line: Option<bool>,
    pub bracket_spacing: bool,
    pub object_curly_newline: bool,
    pub array_bracket_newline: bool,
    pub quote_props: QuoteProps,
    pub single_attribute_per_line: bool,
    pub operator_linebreak: OperatorLinebreak,
    pub brace_style: BraceStyle,
    pub type_annotation_spacing: bool,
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

pub fn format_source(
    source: &str,
    config: &FormatConfig,
    language: &Language,
    mode: ExecutionMode,
) -> Result<String> {
    let mut parser = Parser::new();
    parser.set_language(language)?;
    let tree = parser
        .parse(source, None)
        .ok_or_else(|| anyhow!("Failed to parse source"))?;
    let root = tree.root_node();

    if root.has_error() {
        if mode == ExecutionMode::Strict {
            return Err(anyhow!("Source contains syntax errors"));
        }
    }

    let ctx = Ctx {
        indent: config.indent_size.unwrap_or(2),
        nl: config
            .line_ending
            .or_else(|| detect_line_ending(source.as_bytes()))
            .unwrap_or(LineEnding::Lf),
        tab: config.indent_style == Some(IndentStyle::Tab),
        mode,
        semi: parse_bool_option(config, "semicolons").unwrap_or(true),
        trailing_comma: parse_bool_option(config, "trailing_comma").unwrap_or(true),
        arrow_parens: parse_bool_option(config, "arrow_parens").unwrap_or(false),
        quote_style: match config.language_option("quote_style") {
            Some("single") => Some(QuoteStyle::Single),
            Some("double") => Some(QuoteStyle::Double),
            _ => None,
        },
        jsx_bracket_same_line: parse_bool_option(config, "jsx_bracket_same_line"),
        bracket_spacing: parse_bool_option(config, "bracket_spacing").unwrap_or(true),
        object_curly_newline: parse_bool_option(config, "object_curly_newline").unwrap_or(false),
        array_bracket_newline: parse_bool_option(config, "array_bracket_newline").unwrap_or(false),
        quote_props: match config.language_option("quote_props") {
            Some("consistent") => QuoteProps::Consistent,
            Some("preserve") => QuoteProps::Preserve,
            _ => QuoteProps::AsNeeded,
        },
        single_attribute_per_line: parse_bool_option(config, "single_attribute_per_line")
            .unwrap_or(false),
        operator_linebreak: match config.language_option("operator_linebreak") {
            Some("after") => OperatorLinebreak::After,
            _ => OperatorLinebreak::Before,
        },
        brace_style: match config.language_option("brace_style") {
            Some("next-line") => BraceStyle::NextLine,
            Some("stroustrup") => BraceStyle::Stroustrup,
            _ => BraceStyle::SameLine,
        },
        type_annotation_spacing: parse_bool_option(config, "type_annotation_spacing")
            .unwrap_or(true),
    };

    let mut output = String::with_capacity(source.len());
    format_program(&root, source.as_bytes(), &ctx, &mut output);
    if !output.ends_with(ctx.nl.as_str()) {
        output.push_str(ctx.nl.as_str());
    }
    Ok(output)
}

fn parse_bool_option(config: &FormatConfig, key: &str) -> Option<bool> {
    match config.language_option(key) {
        Some("true") => Some(true),
        Some("false") => Some(false),
        _ => None,
    }
}

fn should_preserve_raw(node: &Node, ctx: &Ctx) -> bool {
    ctx.mode == ExecutionMode::Editor && (node.has_error() || node.is_missing())
}

fn push_raw_node(node: &Node, src: &[u8], out: &mut String) {
    out.push_str(node.utf8_text(src).unwrap());
}

pub fn ind(size: usize, depth: usize, tab: bool) -> String {
    if tab {
        "\t".repeat(depth)
    } else {
        " ".repeat(size * depth)
    }
}

/// Emit the space or newline before an opening brace, depending on brace_style.
/// For SameLine and Stroustrup: space (format_block itself pushes '{').
/// For NextLine: newline + indent (format_block still pushes '{').
fn pre_block(ctx: &Ctx, out: &mut String, depth: usize) {
    match ctx.brace_style {
        BraceStyle::NextLine => {
            out.push_str(ctx.nl.as_str());
            out.push_str(&ind(ctx.indent, depth, ctx.tab));
        }
        _ => {
            out.push(' ');
        }
    }
}

/// Emit the connector between a closing brace and an else/catch/finally keyword.
/// For Stroustrup: "}\nkeyword" (newline between } and keyword).
/// For SameLine: "} keyword" (space between).
/// For NextLine: "}\nkeyword" (newline between).
/// Does NOT add a trailing space -- the caller decides what follows.
fn post_block_keyword(ctx: &Ctx, out: &mut String, depth: usize, keyword: &str) {
    match ctx.brace_style {
        BraceStyle::Stroustrup | BraceStyle::NextLine => {
            out.push_str(ctx.nl.as_str());
            out.push_str(&ind(ctx.indent, depth, ctx.tab));
            out.push_str(keyword);
        }
        BraceStyle::SameLine => {
            out.push(' ');
            out.push_str(keyword);
        }
    }
}

pub fn semi(ctx: &Ctx) -> &'static str {
    if ctx.semi { ";" } else { "" }
}

fn contains_unescaped(s: &str, ch: char) -> bool {
    let mut escape = false;
    for c in s.chars() {
        if escape {
            escape = false;
            continue;
        }
        if c == '\\' {
            escape = true;
            continue;
        }
        if c == ch {
            return true;
        }
    }
    false
}

fn convert_quotes(s: &str, style: Option<QuoteStyle>) -> String {
    let style = match style {
        Some(s) => s,
        None => return s.to_string(),
    };

    let bytes = s.as_bytes();
    if bytes.len() < 2 {
        return s.to_string();
    }

    let (old_quote, new_quote) = match (bytes[0], style) {
        (b'\'', QuoteStyle::Double) => ('\'', '"'),
        (b'"', QuoteStyle::Single) => ('"', '\''),
        _ => return s.to_string(),
    };

    let inner = &s[1..s.len() - 1];

    // 内容含未转义的目标引号时不转换，避免破坏语义
    if contains_unescaped(inner, new_quote) {
        return s.to_string();
    }

    let mut result = String::with_capacity(s.len());
    result.push(new_quote);

    let mut chars = inner.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            if let Some(&next) = chars.peek() {
                if next == old_quote {
                    // 旧引号的转义在新引号内不需要了
                    result.push(next);
                    chars.next();
                } else {
                    result.push('\\');
                    result.push(next);
                    chars.next();
                }
            } else {
                result.push('\\');
            }
        } else {
            result.push(ch);
        }
    }

    result.push(new_quote);
    result
}

// ---------------------------------------------------------------------------
// Program
// ---------------------------------------------------------------------------

pub fn format_program(node: &Node, src: &[u8], ctx: &Ctx, out: &mut String) {
    let mut cursor = node.walk();
    let children: Vec<Node> = node.named_children(&mut cursor).collect();

    for (i, child) in children.iter().enumerate() {
        if i > 0 {
            let prev = &children[i - 1];
            let needs_blank = is_block_level(child) || is_block_level(prev);
            if needs_blank {
                out.push_str(ctx.nl.as_str());
            }
        }
        format_statement(child, src, ctx, out, 0);
        out.push_str(ctx.nl.as_str());
    }
}

fn is_block_level(node: &Node) -> bool {
    matches!(
        node.kind(),
        "function_declaration"
            | "class_declaration"
            | "export_statement"
            | "interface_declaration"
            | "type_alias_declaration"
            | "enum_declaration"
            | "abstract_class_declaration"
    )
}

// ---------------------------------------------------------------------------
// Statement dispatcher
// ---------------------------------------------------------------------------

pub fn format_statement(node: &Node, src: &[u8], ctx: &Ctx, out: &mut String, depth: usize) {
    if should_preserve_raw(node, ctx) {
        push_raw_node(node, src, out);
        return;
    }

    match node.kind() {
        "lexical_declaration" => format_lexical_declaration(node, src, ctx, out, depth),
        "variable_declaration" => format_variable_declaration(node, src, ctx, out, depth),
        "function_declaration" => format_function_declaration(node, src, ctx, out, depth),
        "class_declaration" => format_class_declaration(node, src, ctx, out, depth),
        "expression_statement" => format_expression_statement(node, src, ctx, out, depth),
        "return_statement" => format_return_statement(node, src, ctx, out, depth),
        "throw_statement" => format_throw_statement(node, src, ctx, out, depth),
        "if_statement" => format_if_statement(node, src, ctx, out, depth),
        "for_statement" => format_for_statement(node, src, ctx, out, depth),
        "for_in_statement" => format_for_in_statement(node, src, ctx, out, depth),
        "while_statement" => format_while_statement(node, src, ctx, out, depth),
        "do_statement" => format_do_statement(node, src, ctx, out, depth),
        "switch_statement" => format_switch_statement(node, src, ctx, out, depth),
        "try_statement" => format_try_statement(node, src, ctx, out, depth),
        "break_statement" | "continue_statement" => {
            format_keyword_statement(node, src, ctx, out, depth)
        }
        "import_statement" => format_import_statement(node, src, ctx, out, depth),
        "export_statement" => format_export_statement(node, src, ctx, out, depth),
        "statement_block" => {
            out.push_str(&ind(ctx.indent, depth, ctx.tab));
            format_block(node, src, ctx, out, depth);
        }
        "comment" => format_comment(node, src, ctx, out, depth),
        "empty_statement" => {}
        // TypeScript-specific statements
        "interface_declaration" => format_interface_declaration(node, src, ctx, out, depth),
        "type_alias_declaration" => format_type_alias_declaration(node, src, ctx, out, depth),
        "enum_declaration" => format_enum_declaration(node, src, ctx, out, depth),
        "abstract_class_declaration" => {
            format_abstract_class_declaration(node, src, ctx, out, depth)
        }
        _ => {
            out.push_str(&ind(ctx.indent, depth, ctx.tab));
            out.push_str(node.utf8_text(src).unwrap().trim());
        }
    }
}

// ---------------------------------------------------------------------------
// Declarations
// ---------------------------------------------------------------------------

fn format_lexical_declaration(node: &Node, src: &[u8], ctx: &Ctx, out: &mut String, depth: usize) {
    let prefix = &ind(ctx.indent, depth, ctx.tab);
    out.push_str(prefix);

    let mut cursor = node.walk();
    let mut keyword = "";
    let mut declarators = Vec::new();
    for child in node.children(&mut cursor) {
        match child.kind() {
            "const" | "let" => keyword = child.utf8_text(src).unwrap(),
            "variable_declarator" => declarators.push(child),
            _ => {}
        }
    }

    out.push_str(keyword);
    out.push(' ');

    for (i, decl) in declarators.iter().enumerate() {
        if i > 0 {
            out.push_str(", ");
        }
        format_variable_declarator(decl, src, ctx, out, depth);
    }
    out.push_str(semi(ctx));
}

fn format_variable_declaration(node: &Node, src: &[u8], ctx: &Ctx, out: &mut String, depth: usize) {
    let prefix = &ind(ctx.indent, depth, ctx.tab);
    out.push_str(prefix);
    out.push_str("var ");

    let mut cursor = node.walk();
    let declarators: Vec<Node> = node
        .children(&mut cursor)
        .filter(|n| n.kind() == "variable_declarator")
        .collect();

    for (i, decl) in declarators.iter().enumerate() {
        if i > 0 {
            out.push_str(", ");
        }
        format_variable_declarator(decl, src, ctx, out, depth);
    }
    out.push_str(semi(ctx));
}

fn format_variable_declarator(node: &Node, src: &[u8], ctx: &Ctx, out: &mut String, depth: usize) {
    if let Some(name) = node.child_by_field_name("name") {
        out.push_str(name.utf8_text(src).unwrap().trim());
    }
    // TS: type_annotation between name and value
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        if child.kind() == "type_annotation" {
            format_type_annotation(&child, src, ctx, out);
            break;
        }
    }
    if let Some(value) = node.child_by_field_name("value") {
        out.push_str(" = ");
        format_expression(&value, src, ctx, out, depth);
    }
}

// ---------------------------------------------------------------------------
// Function declaration
// ---------------------------------------------------------------------------

fn format_function_declaration(node: &Node, src: &[u8], ctx: &Ctx, out: &mut String, depth: usize) {
    let prefix = &ind(ctx.indent, depth, ctx.tab);
    out.push_str(prefix);

    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if !child.is_named() && child.utf8_text(src).unwrap() == "async" {
            out.push_str("async ");
            break;
        }
    }

    out.push_str("function");

    let mut cursor2 = node.walk();
    for child in node.children(&mut cursor2) {
        if !child.is_named() && child.utf8_text(src).unwrap() == "*" {
            out.push('*');
            break;
        }
    }

    if let Some(name) = node.child_by_field_name("name") {
        out.push(' ');
        out.push_str(name.utf8_text(src).unwrap().trim());
    }

    // TS: type_parameters <T, U>
    let mut cursor3 = node.walk();
    for child in node.named_children(&mut cursor3) {
        if child.kind() == "type_parameters" {
            format_type_parameters(&child, src, out);
            break;
        }
    }

    if let Some(params) = node.child_by_field_name("parameters") {
        format_formal_parameters(&params, src, ctx, out, depth);
    }

    // TS: return type annotation
    // The return type_annotation is a direct child after parameters, before body
    let mut cursor4 = node.walk();
    let mut seen_params = false;
    for child in node.named_children(&mut cursor4) {
        if child.kind() == "formal_parameters" {
            seen_params = true;
        } else if seen_params && child.kind() == "type_annotation" {
            format_type_annotation(&child, src, ctx, out);
            break;
        } else if child.kind() == "statement_block" {
            break;
        }
    }

    pre_block(ctx, out, depth);

    if let Some(body) = node.child_by_field_name("body") {
        format_block(&body, src, ctx, out, depth);
    }
}

fn format_formal_parameters(node: &Node, src: &[u8], ctx: &Ctx, out: &mut String, depth: usize) {
    out.push('(');
    let mut cursor = node.walk();
    let params: Vec<Node> = node.named_children(&mut cursor).collect();

    for (i, param) in params.iter().enumerate() {
        if i > 0 {
            out.push_str(", ");
        }
        match param.kind() {
            // TS: required_parameter has pattern + type_annotation
            "required_parameter" | "optional_parameter" => {
                if let Some(pattern) = param.child_by_field_name("pattern") {
                    format_expression(&pattern, src, ctx, out, depth);
                }
                if param.kind() == "optional_parameter" {
                    out.push('?');
                }
                if let Some(type_ann) = param.child_by_field_name("type") {
                    format_type_annotation(&type_ann, src, ctx, out);
                }
                // default value
                if let Some(value) = param.child_by_field_name("value") {
                    out.push_str(" = ");
                    format_expression(&value, src, ctx, out, depth);
                }
            }
            _ => format_expression(param, src, ctx, out, depth),
        }
    }
    out.push(')');
}

// ---------------------------------------------------------------------------
// Class declaration
// ---------------------------------------------------------------------------

fn format_class_declaration(node: &Node, src: &[u8], ctx: &Ctx, out: &mut String, depth: usize) {
    let prefix = &ind(ctx.indent, depth, ctx.tab);
    out.push_str(prefix);
    out.push_str("class");

    if let Some(name) = node.child_by_field_name("name") {
        out.push(' ');
        out.push_str(name.utf8_text(src).unwrap().trim());
    }

    // TS: type_parameters
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        if child.kind() == "type_parameters" {
            format_type_parameters(&child, src, out);
            break;
        }
    }

    // class_heritage: "extends Foo" / "implements Bar"
    let mut cursor2 = node.walk();
    for child in node.named_children(&mut cursor2) {
        if child.kind() == "class_heritage" {
            out.push(' ');
            out.push_str(child.utf8_text(src).unwrap().trim());
        }
    }

    if let Some(body) = node.child_by_field_name("body") {
        pre_block(ctx, out, depth);
        format_class_body(&body, src, ctx, out, depth);
    }
}

fn format_class_body(node: &Node, src: &[u8], ctx: &Ctx, out: &mut String, depth: usize) {
    let prefix = &ind(ctx.indent, depth, ctx.tab);
    out.push('{');

    let mut cursor = node.walk();
    let members: Vec<Node> = node.named_children(&mut cursor).collect();

    if members.is_empty() {
        out.push('}');
    } else {
        out.push_str(ctx.nl.as_str());
        for (i, member) in members.iter().enumerate() {
            if i > 0 {
                out.push_str(ctx.nl.as_str());
            }
            format_class_member(member, src, ctx, out, depth + 1);
            out.push_str(ctx.nl.as_str());
        }
        out.push_str(prefix);
        out.push('}');
    }
}

fn format_class_member(node: &Node, src: &[u8], ctx: &Ctx, out: &mut String, depth: usize) {
    let prefix = &ind(ctx.indent, depth, ctx.tab);
    match node.kind() {
        "method_definition" => {
            out.push_str(prefix);
            let mut cursor = node.walk();
            let mut saw_name = false;
            for child in node.children(&mut cursor) {
                if child.is_named() && child.kind() == "property_identifier" {
                    saw_name = true;
                    out.push_str(child.utf8_text(src).unwrap().trim());
                } else if child.is_named() && child.kind() == "formal_parameters" {
                    format_formal_parameters(&child, src, ctx, out, depth);
                } else if child.is_named() && child.kind() == "type_annotation" {
                    format_type_annotation(&child, src, ctx, out);
                } else if child.is_named() && child.kind() == "type_parameters" {
                    format_type_parameters(&child, src, out);
                } else if child.is_named() && child.kind() == "statement_block" {
                    pre_block(ctx, out, depth);
                    format_block(&child, src, ctx, out, depth);
                } else if !child.is_named() {
                    let text = child.utf8_text(src).unwrap();
                    match text {
                        "static" | "async" | "get" | "set" | "override" => {
                            out.push_str(text);
                            out.push(' ');
                        }
                        "*" => {
                            if !saw_name {
                                out.push('*');
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
        "comment" => format_comment(node, src, ctx, out, depth),
        // TS: public_field_definition — name + type_annotation + optional value
        "public_field_definition" => {
            out.push_str(prefix);
            // modifiers: readonly, static, etc.
            let mut cursor = node.walk();
            for child in node.children(&mut cursor) {
                if !child.is_named() {
                    let text = child.utf8_text(src).unwrap();
                    match text {
                        "static" | "readonly" | "declare" | "abstract" | "override" => {
                            out.push_str(text);
                            out.push(' ');
                        }
                        _ => {}
                    }
                }
            }
            if let Some(name) = node.child_by_field_name("name") {
                out.push_str(name.utf8_text(src).unwrap().trim());
            }
            if let Some(type_ann) = node.child_by_field_name("type") {
                format_type_annotation(&type_ann, src, ctx, out);
            }
            if let Some(value) = node.child_by_field_name("value") {
                out.push_str(" = ");
                format_expression(&value, src, ctx, out, depth);
            }
            out.push_str(semi(ctx));
        }
        // TS: abstract_method_signature — abstract name(params): returnType
        "abstract_method_signature" => {
            out.push_str(prefix);
            out.push_str("abstract ");
            if let Some(name) = node.child_by_field_name("name") {
                out.push_str(name.utf8_text(src).unwrap().trim());
            }
            // type_parameters
            let mut cursor = node.walk();
            for child in node.named_children(&mut cursor) {
                if child.kind() == "type_parameters" {
                    format_type_parameters(&child, src, out);
                    break;
                }
            }
            if let Some(params) = node.child_by_field_name("parameters") {
                format_formal_parameters(&params, src, ctx, out, depth);
            }
            // return type
            let mut cursor2 = node.walk();
            let mut seen_params = false;
            for child in node.named_children(&mut cursor2) {
                if child.kind() == "formal_parameters" {
                    seen_params = true;
                } else if seen_params && child.kind() == "type_annotation" {
                    format_type_annotation(&child, src, ctx, out);
                    break;
                }
            }
            out.push_str(semi(ctx));
        }
        _ => {
            out.push_str(prefix);
            out.push_str(node.utf8_text(src).unwrap().trim());
            let text = node.utf8_text(src).unwrap().trim();
            if !text.ends_with(';') && !text.ends_with('}') {
                out.push_str(semi(ctx));
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Statement block { ... }
// ---------------------------------------------------------------------------

pub fn format_block(node: &Node, src: &[u8], ctx: &Ctx, out: &mut String, depth: usize) {
    if should_preserve_raw(node, ctx) {
        push_raw_node(node, src, out);
        return;
    }

    let prefix = &ind(ctx.indent, depth, ctx.tab);
    out.push('{');

    let mut cursor = node.walk();
    let stmts: Vec<Node> = node.named_children(&mut cursor).collect();

    if stmts.is_empty() {
        out.push('}');
    } else {
        out.push_str(ctx.nl.as_str());
        for stmt in &stmts {
            format_statement(stmt, src, ctx, out, depth + 1);
            out.push_str(ctx.nl.as_str());
        }
        out.push_str(prefix);
        out.push('}');
    }
}

// ---------------------------------------------------------------------------
// Expression statement
// ---------------------------------------------------------------------------

fn format_expression_statement(node: &Node, src: &[u8], ctx: &Ctx, out: &mut String, depth: usize) {
    let prefix = &ind(ctx.indent, depth, ctx.tab);
    out.push_str(prefix);

    let mut cursor = node.walk();
    if let Some(expr) = node.named_children(&mut cursor).next() {
        format_expression(&expr, src, ctx, out, depth);
    }
    out.push_str(semi(ctx));
}

// ---------------------------------------------------------------------------
// return / throw
// ---------------------------------------------------------------------------

fn format_return_statement(node: &Node, src: &[u8], ctx: &Ctx, out: &mut String, depth: usize) {
    let prefix = &ind(ctx.indent, depth, ctx.tab);
    out.push_str(prefix);
    out.push_str("return");

    let mut cursor = node.walk();
    let value = node.named_children(&mut cursor).next();
    if let Some(v) = value {
        out.push(' ');
        format_expression(&v, src, ctx, out, depth);
    }
    out.push_str(semi(ctx));
}

fn format_throw_statement(node: &Node, src: &[u8], ctx: &Ctx, out: &mut String, depth: usize) {
    let prefix = &ind(ctx.indent, depth, ctx.tab);
    out.push_str(prefix);
    out.push_str("throw ");

    let mut cursor = node.walk();
    if let Some(v) = node.named_children(&mut cursor).next() {
        format_expression(&v, src, ctx, out, depth);
    }
    out.push_str(semi(ctx));
}

// ---------------------------------------------------------------------------
// break / continue
// ---------------------------------------------------------------------------

fn format_keyword_statement(node: &Node, src: &[u8], ctx: &Ctx, out: &mut String, depth: usize) {
    let prefix = &ind(ctx.indent, depth, ctx.tab);
    out.push_str(prefix);

    let keyword = if node.kind() == "break_statement" {
        "break"
    } else {
        "continue"
    };
    out.push_str(keyword);

    let mut cursor = node.walk();
    if let Some(label) = node.named_children(&mut cursor).next() {
        out.push(' ');
        out.push_str(label.utf8_text(src).unwrap().trim());
    }
    out.push_str(semi(ctx));
}

// ---------------------------------------------------------------------------
// if / else
// ---------------------------------------------------------------------------

fn format_if_statement(node: &Node, src: &[u8], ctx: &Ctx, out: &mut String, depth: usize) {
    let prefix = &ind(ctx.indent, depth, ctx.tab);
    out.push_str(prefix);
    format_if_inner(node, src, ctx, out, depth);
}

fn format_if_inner(node: &Node, src: &[u8], ctx: &Ctx, out: &mut String, depth: usize) {
    out.push_str("if ");

    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        if child.kind() == "parenthesized_expression" {
            format_expression(&child, src, ctx, out, depth);
        }
    }

    pre_block(ctx, out, depth);

    let mut cursor2 = node.walk();
    for child in node.named_children(&mut cursor2) {
        if child.kind() == "statement_block" {
            format_block(&child, src, ctx, out, depth);
            break;
        } else if child.kind() != "parenthesized_expression" && child.kind() != "else_clause" {
            out.push_str(ctx.nl.as_str());
            format_statement(&child, src, ctx, out, depth + 1);
            break;
        }
    }

    let mut cursor3 = node.walk();
    for child in node.named_children(&mut cursor3) {
        if child.kind() == "else_clause" {
            post_block_keyword(ctx, out, depth, "else");
            format_else_clause(&child, src, ctx, out, depth);
        }
    }
}

fn format_else_clause(node: &Node, src: &[u8], ctx: &Ctx, out: &mut String, depth: usize) {
    let mut cursor = node.walk();
    if let Some(body) = node.named_children(&mut cursor).next() {
        if body.kind() == "if_statement" {
            out.push(' ');
            format_if_inner(&body, src, ctx, out, depth);
        } else if body.kind() == "statement_block" {
            pre_block(ctx, out, depth);
            format_block(&body, src, ctx, out, depth);
        } else {
            out.push_str(ctx.nl.as_str());
            format_statement(&body, src, ctx, out, depth + 1);
        }
    }
}

// ---------------------------------------------------------------------------
// for
// ---------------------------------------------------------------------------

fn format_for_statement(node: &Node, src: &[u8], ctx: &Ctx, out: &mut String, depth: usize) {
    let prefix = &ind(ctx.indent, depth, ctx.tab);
    out.push_str(prefix);
    out.push_str("for (");

    if let Some(init) = node.child_by_field_name("initializer") {
        format_for_header_part(&init, src, ctx, out);
    }
    out.push_str("; ");

    if let Some(cond) = node.child_by_field_name("condition") {
        format_for_header_part(&cond, src, ctx, out);
    }
    out.push_str("; ");

    if let Some(incr) = node.child_by_field_name("increment") {
        format_expression(&incr, src, ctx, out, depth);
    }
    out.push(')');
    pre_block(ctx, out, depth);

    if let Some(body) = node.child_by_field_name("body") {
        if body.kind() == "statement_block" {
            format_block(&body, src, ctx, out, depth);
        } else {
            out.push_str(ctx.nl.as_str());
            format_statement(&body, src, ctx, out, depth + 1);
        }
    }
}

fn format_for_header_part(node: &Node, src: &[u8], ctx: &Ctx, out: &mut String) {
    let mut tmp = String::new();
    format_statement(node, src, ctx, &mut tmp, 0);
    let trimmed = tmp.trim().trim_end_matches(';');
    out.push_str(trimmed);
}

// ---------------------------------------------------------------------------
// for-in / for-of
// ---------------------------------------------------------------------------

fn format_for_in_statement(node: &Node, src: &[u8], ctx: &Ctx, out: &mut String, depth: usize) {
    let prefix = &ind(ctx.indent, depth, ctx.tab);
    out.push_str(prefix);
    out.push_str("for (");

    if let Some(kind) = node.child_by_field_name("kind") {
        out.push_str(kind.utf8_text(src).unwrap().trim());
        out.push(' ');
    }
    if let Some(left) = node.child_by_field_name("left") {
        format_expression(&left, src, ctx, out, depth);
    }
    if let Some(op) = node.child_by_field_name("operator") {
        out.push(' ');
        out.push_str(op.utf8_text(src).unwrap().trim());
        out.push(' ');
    }
    if let Some(right) = node.child_by_field_name("right") {
        format_expression(&right, src, ctx, out, depth);
    }
    out.push(')');
    pre_block(ctx, out, depth);

    if let Some(body) = node.child_by_field_name("body") {
        if body.kind() == "statement_block" {
            format_block(&body, src, ctx, out, depth);
        } else {
            out.push_str(ctx.nl.as_str());
            format_statement(&body, src, ctx, out, depth + 1);
        }
    }
}

// ---------------------------------------------------------------------------
// while
// ---------------------------------------------------------------------------

fn format_while_statement(node: &Node, src: &[u8], ctx: &Ctx, out: &mut String, depth: usize) {
    let prefix = &ind(ctx.indent, depth, ctx.tab);
    out.push_str(prefix);
    out.push_str("while ");

    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        if child.kind() == "parenthesized_expression" {
            format_expression(&child, src, ctx, out, depth);
            break;
        }
    }

    pre_block(ctx, out, depth);

    if let Some(body) = node.child_by_field_name("body") {
        if body.kind() == "statement_block" {
            format_block(&body, src, ctx, out, depth);
        } else {
            out.push_str(ctx.nl.as_str());
            format_statement(&body, src, ctx, out, depth + 1);
        }
    }
}

// ---------------------------------------------------------------------------
// do-while
// ---------------------------------------------------------------------------

fn format_do_statement(node: &Node, src: &[u8], ctx: &Ctx, out: &mut String, depth: usize) {
    let prefix = &ind(ctx.indent, depth, ctx.tab);
    out.push_str(prefix);
    out.push_str("do");
    pre_block(ctx, out, depth);

    if let Some(body) = node.child_by_field_name("body") {
        if body.kind() == "statement_block" {
            format_block(&body, src, ctx, out, depth);
        } else {
            out.push_str(ctx.nl.as_str());
            format_statement(&body, src, ctx, out, depth + 1);
        }
    }

    post_block_keyword(ctx, out, depth, "while");
    out.push(' ');

    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        if child.kind() == "parenthesized_expression" {
            format_expression(&child, src, ctx, out, depth);
            break;
        }
    }

    out.push_str(semi(ctx));
}

// ---------------------------------------------------------------------------
// switch
// ---------------------------------------------------------------------------

fn format_switch_statement(node: &Node, src: &[u8], ctx: &Ctx, out: &mut String, depth: usize) {
    let prefix = &ind(ctx.indent, depth, ctx.tab);
    out.push_str(prefix);
    out.push_str("switch ");

    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        if child.kind() == "parenthesized_expression" {
            format_expression(&child, src, ctx, out, depth);
            break;
        }
    }

    pre_block(ctx, out, depth);

    let mut cursor2 = node.walk();
    for child in node.named_children(&mut cursor2) {
        if child.kind() == "switch_body" {
            format_switch_body(&child, src, ctx, out, depth);
            break;
        }
    }
}

fn format_switch_body(node: &Node, src: &[u8], ctx: &Ctx, out: &mut String, depth: usize) {
    let prefix = &ind(ctx.indent, depth, ctx.tab);
    out.push('{');

    let mut cursor = node.walk();
    let cases: Vec<Node> = node.named_children(&mut cursor).collect();

    if cases.is_empty() {
        out.push('}');
    } else {
        out.push_str(ctx.nl.as_str());
        for case in &cases {
            format_switch_case(case, src, ctx, out, depth + 1);
        }
        out.push_str(prefix);
        out.push('}');
    }
}

fn format_switch_case(node: &Node, src: &[u8], ctx: &Ctx, out: &mut String, depth: usize) {
    let prefix = &ind(ctx.indent, depth, ctx.tab);
    out.push_str(prefix);

    if node.kind() == "switch_default" {
        out.push_str("default:");
    } else {
        out.push_str("case ");
        let mut cursor = node.walk();
        if let Some(value) = node.named_children(&mut cursor).next() {
            format_expression(&value, src, ctx, out, depth);
        }
        out.push(':');
    }

    let mut cursor = node.walk();
    let stmts: Vec<Node> = node.named_children(&mut cursor).collect();
    let body_stmts = if node.kind() == "switch_default" {
        &stmts[..]
    } else if stmts.len() > 1 {
        &stmts[1..]
    } else {
        &[]
    };

    if !body_stmts.is_empty() {
        out.push_str(ctx.nl.as_str());
        for stmt in body_stmts {
            format_statement(stmt, src, ctx, out, depth + 1);
            out.push_str(ctx.nl.as_str());
        }
    } else {
        out.push_str(ctx.nl.as_str());
    }
}

// ---------------------------------------------------------------------------
// try / catch / finally
// ---------------------------------------------------------------------------

fn format_try_statement(node: &Node, src: &[u8], ctx: &Ctx, out: &mut String, depth: usize) {
    let prefix = &ind(ctx.indent, depth, ctx.tab);
    out.push_str(prefix);
    out.push_str("try");
    pre_block(ctx, out, depth);

    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        match child.kind() {
            "statement_block" => format_block(&child, src, ctx, out, depth),
            "catch_clause" => {
                post_block_keyword(ctx, out, depth, "catch");
                format_catch_clause(&child, src, ctx, out, depth);
            }
            "finally_clause" => {
                post_block_keyword(ctx, out, depth, "finally");
                format_finally_clause(&child, src, ctx, out, depth);
            }
            _ => {}
        }
    }
}

fn format_catch_clause(node: &Node, src: &[u8], ctx: &Ctx, out: &mut String, depth: usize) {
    // "catch" keyword already emitted by caller via post_block_keyword

    let mut cursor = node.walk();
    let mut has_param = false;
    for child in node.named_children(&mut cursor) {
        if child.kind() != "statement_block" {
            if !has_param {
                out.push_str(" (");
                has_param = true;
            }
            out.push_str(child.utf8_text(src).unwrap().trim());
        }
    }
    if has_param {
        out.push(')');
    }

    pre_block(ctx, out, depth);

    let mut cursor2 = node.walk();
    for child in node.named_children(&mut cursor2) {
        if child.kind() == "statement_block" {
            format_block(&child, src, ctx, out, depth);
            break;
        }
    }
}

fn format_finally_clause(node: &Node, src: &[u8], ctx: &Ctx, out: &mut String, depth: usize) {
    // "finally" keyword already emitted by caller via post_block_keyword
    pre_block(ctx, out, depth);

    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        if child.kind() == "statement_block" {
            format_block(&child, src, ctx, out, depth);
            break;
        }
    }
}

// ---------------------------------------------------------------------------
// import
// ---------------------------------------------------------------------------

fn format_import_statement(node: &Node, src: &[u8], ctx: &Ctx, out: &mut String, depth: usize) {
    let prefix = &ind(ctx.indent, depth, ctx.tab);
    out.push_str(prefix);
    out.push_str("import ");

    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        match child.kind() {
            "import" | ";" => {}
            "import_clause" => format_import_clause(&child, src, ctx, out),
            "from" => out.push_str("from "),
            "string" => out.push_str(&convert_quotes(
                child.utf8_text(src).unwrap(),
                ctx.quote_style,
            )),
            _ => {
                let text = child.utf8_text(src).unwrap().trim();
                if !text.is_empty() {
                    out.push_str(text);
                    out.push(' ');
                }
            }
        }
    }

    out.push_str(semi(ctx));
}

fn format_import_clause(node: &Node, src: &[u8], ctx: &Ctx, out: &mut String) {
    let mut cursor = node.walk();
    let mut first = true;
    for child in node.named_children(&mut cursor) {
        if !first {
            out.push_str(", ");
        }
        first = false;
        match child.kind() {
            "named_imports" => format_named_imports(&child, src, ctx, out),
            _ => out.push_str(child.utf8_text(src).unwrap().trim()),
        }
    }
    out.push(' ');
}

fn format_named_imports(node: &Node, src: &[u8], ctx: &Ctx, out: &mut String) {
    if ctx.bracket_spacing {
        out.push_str("{ ");
    } else {
        out.push('{');
    }
    let mut cursor = node.walk();
    let specifiers: Vec<Node> = node.named_children(&mut cursor).collect();
    for (i, spec) in specifiers.iter().enumerate() {
        if i > 0 {
            out.push_str(", ");
        }
        out.push_str(spec.utf8_text(src).unwrap().trim());
    }
    if ctx.bracket_spacing {
        out.push_str(" }");
    } else {
        out.push('}');
    }
}

// ---------------------------------------------------------------------------
// export
// ---------------------------------------------------------------------------

fn format_export_statement(node: &Node, src: &[u8], ctx: &Ctx, out: &mut String, depth: usize) {
    let prefix = &ind(ctx.indent, depth, ctx.tab);
    out.push_str(prefix);
    out.push_str("export ");

    let mut cursor = node.walk();
    let mut has_default = false;

    for child in node.children(&mut cursor) {
        match child.kind() {
            "export" => {}
            "default" => {
                out.push_str("default ");
                has_default = true;
            }
            "function_declaration" | "class_declaration" | "abstract_class_declaration" => {
                format_statement(&child, src, ctx, out, 0);
                return;
            }
            "lexical_declaration" | "variable_declaration" => {
                format_statement(&child, src, ctx, out, 0);
                return;
            }
            // TS: export type, export interface
            "type_alias_declaration" | "interface_declaration" | "enum_declaration" => {
                format_statement(&child, src, ctx, out, 0);
                return;
            }
            _ if child.is_named() => {
                if has_default {
                    format_expression(&child, src, ctx, out, depth);
                    out.push_str(semi(ctx));
                    return;
                }
                out.push_str(child.utf8_text(src).unwrap().trim());
            }
            _ => {
                let text = child.utf8_text(src).unwrap().trim();
                if text == ";" {
                    continue;
                }
                if text != "export" && !text.is_empty() {
                    out.push_str(text);
                    out.push(' ');
                }
            }
        }
    }

    let trimmed = out.trim_end();
    let len = trimmed.len();
    out.truncate(len);
    out.push_str(semi(ctx));
}

// ---------------------------------------------------------------------------
// Comment
// ---------------------------------------------------------------------------

fn format_comment(node: &Node, src: &[u8], ctx: &Ctx, out: &mut String, depth: usize) {
    let prefix = &ind(ctx.indent, depth, ctx.tab);
    out.push_str(prefix);
    out.push_str(node.utf8_text(src).unwrap().trim());
}

// ---------------------------------------------------------------------------
// Expression dispatcher
// ---------------------------------------------------------------------------

pub fn format_expression(node: &Node, src: &[u8], ctx: &Ctx, out: &mut String, depth: usize) {
    if should_preserve_raw(node, ctx) {
        push_raw_node(node, src, out);
        return;
    }

    match node.kind() {
        "arrow_function" => format_arrow_function(node, src, ctx, out, depth),
        "function_expression" => format_function_expression(node, src, ctx, out, depth),
        "object" => format_object(node, src, ctx, out, depth),
        "array" => format_array(node, src, ctx, out, depth),
        "call_expression" => format_call_expression(node, src, ctx, out, depth),
        "assignment_expression" | "augmented_assignment_expression" => {
            format_assignment_expression(node, src, ctx, out, depth)
        }
        "parenthesized_expression" => format_parenthesized_expression(node, src, ctx, out, depth),
        "binary_expression" => format_binary_expression(node, src, ctx, out, depth),
        "unary_expression" => format_unary_expression(node, src, ctx, out, depth),
        "ternary_expression" => format_ternary_expression(node, src, ctx, out, depth),
        "member_expression" => format_member_expression(node, src, ctx, out, depth),
        "subscript_expression" => format_subscript_expression(node, src, ctx, out, depth),
        "new_expression" => format_new_expression(node, src, ctx, out, depth),
        "await_expression" => format_await_expression(node, src, ctx, out, depth),
        "update_expression" => out.push_str(node.utf8_text(src).unwrap().trim()),
        "template_string" => out.push_str(node.utf8_text(src).unwrap()),
        "string" => out.push_str(&convert_quotes(
            node.utf8_text(src).unwrap(),
            ctx.quote_style,
        )),
        "spread_element" => {
            out.push_str("...");
            let mut cursor = node.walk();
            if let Some(child) = node.named_children(&mut cursor).next() {
                format_expression(&child, src, ctx, out, depth);
            }
        }
        // JSX
        "jsx_element" => format_jsx_element(node, src, ctx, out, depth),
        "jsx_self_closing_element" => format_jsx_self_closing(node, src, ctx, out, depth),
        "jsx_fragment" => format_jsx_fragment(node, src, ctx, out, depth),
        "jsx_expression" => format_jsx_expression(node, src, ctx, out, depth),
        // TS-specific expressions
        "as_expression" => format_as_expression(node, src, ctx, out, depth),
        "satisfies_expression" => format_satisfies_expression(node, src, ctx, out, depth),
        "non_null_expression" => format_non_null_expression(node, src, ctx, out, depth),
        // Fallback
        _ => out.push_str(node.utf8_text(src).unwrap().trim()),
    }
}

// ---------------------------------------------------------------------------
// Arrow function
// ---------------------------------------------------------------------------

fn format_arrow_function(node: &Node, src: &[u8], ctx: &Ctx, out: &mut String, depth: usize) {
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if !child.is_named() && child.utf8_text(src).unwrap() == "async" {
            out.push_str("async ");
            break;
        }
    }

    let mut cursor2 = node.walk();
    let named: Vec<Node> = node.named_children(&mut cursor2).collect();

    let mut param_node = None;
    let mut body_node = None;
    let mut return_type_node = None;

    let mut cursor3 = node.walk();
    for child in node.named_children(&mut cursor3) {
        if child.kind() == "statement_block" || body_node.is_some() {
            body_node = Some(child);
        } else if child.kind() == "formal_parameters" {
            param_node = Some(child);
        } else if child.kind() == "type_annotation" {
            return_type_node = Some(child);
        } else if param_node.is_none() && body_node.is_none() {
            if child.kind() == "identifier" && named.len() >= 2 {
                param_node = Some(child);
            } else if param_node.is_none() {
                param_node = Some(child);
            }
        } else {
            body_node = Some(child);
        }
    }

    if let Some(p) = param_node {
        if p.kind() == "formal_parameters" {
            format_formal_parameters(&p, src, ctx, out, depth);
        } else if p.kind() == "identifier" {
            if ctx.arrow_parens {
                out.push('(');
                out.push_str(p.utf8_text(src).unwrap().trim());
                out.push(')');
            } else {
                out.push_str(p.utf8_text(src).unwrap().trim());
            }
        } else {
            out.push('(');
            out.push_str(p.utf8_text(src).unwrap().trim());
            out.push(')');
        }
    } else {
        out.push_str("()");
    }

    // TS: return type annotation on arrow
    if let Some(rt) = return_type_node {
        format_type_annotation(&rt, src, ctx, out);
    }

    out.push_str(" => ");

    if let Some(b) = body_node {
        if b.kind() == "statement_block" {
            format_block(&b, src, ctx, out, depth);
        } else {
            format_expression(&b, src, ctx, out, depth);
        }
    }
}

// ---------------------------------------------------------------------------
// Function expression
// ---------------------------------------------------------------------------

fn format_function_expression(node: &Node, src: &[u8], ctx: &Ctx, out: &mut String, depth: usize) {
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if !child.is_named() && child.utf8_text(src).unwrap() == "async" {
            out.push_str("async ");
            break;
        }
    }

    out.push_str("function");

    let mut cursor2 = node.walk();
    for child in node.children(&mut cursor2) {
        if !child.is_named() && child.utf8_text(src).unwrap() == "*" {
            out.push('*');
            break;
        }
    }

    if let Some(name) = node.child_by_field_name("name") {
        out.push(' ');
        out.push_str(name.utf8_text(src).unwrap().trim());
    }

    if let Some(params) = node.child_by_field_name("parameters") {
        format_formal_parameters(&params, src, ctx, out, depth);
    }

    pre_block(ctx, out, depth);

    if let Some(body) = node.child_by_field_name("body") {
        format_block(&body, src, ctx, out, depth);
    }
}

// ---------------------------------------------------------------------------
// Object literal
// ---------------------------------------------------------------------------

fn format_object(node: &Node, src: &[u8], ctx: &Ctx, out: &mut String, depth: usize) {
    let mut cursor = node.walk();
    let members: Vec<Node> = node.named_children(&mut cursor).collect();

    if members.is_empty() {
        out.push_str("{}");
        return;
    }

    out.push('{');
    out.push_str(ctx.nl.as_str());
    let inner = ind(ctx.indent, depth + 1, ctx.tab);
    let outer = ind(ctx.indent, depth, ctx.tab);

    for (i, member) in members.iter().enumerate() {
        out.push_str(&inner);
        format_object_member(member, src, ctx, out, depth + 1);
        if i < members.len() - 1 {
            out.push(',');
        } else if ctx.trailing_comma {
            out.push(',');
        }
        out.push_str(ctx.nl.as_str());
    }

    out.push_str(&outer);
    out.push('}');
}

fn format_object_member(node: &Node, src: &[u8], ctx: &Ctx, out: &mut String, depth: usize) {
    match node.kind() {
        "pair" => {
            if let Some(key) = node.child_by_field_name("key") {
                format_expression(&key, src, ctx, out, depth);
            }
            out.push_str(": ");
            if let Some(value) = node.child_by_field_name("value") {
                format_expression(&value, src, ctx, out, depth);
            }
        }
        "shorthand_property_identifier" => {
            out.push_str(node.utf8_text(src).unwrap().trim());
        }
        "spread_element" => {
            out.push_str("...");
            let mut cursor = node.walk();
            if let Some(child) = node.named_children(&mut cursor).next() {
                format_expression(&child, src, ctx, out, depth);
            }
        }
        _ => out.push_str(node.utf8_text(src).unwrap().trim()),
    }
}

// ---------------------------------------------------------------------------
// Array literal
// ---------------------------------------------------------------------------

fn format_array(node: &Node, src: &[u8], ctx: &Ctx, out: &mut String, depth: usize) {
    let mut cursor = node.walk();
    let elements: Vec<Node> = node.named_children(&mut cursor).collect();

    if elements.is_empty() {
        out.push_str("[]");
        return;
    }

    let should_expand = elements.len() > 3
        || elements
            .iter()
            .any(|e| matches!(e.kind(), "object" | "array" | "arrow_function"));

    if should_expand {
        out.push('[');
        out.push_str(ctx.nl.as_str());
        let inner = ind(ctx.indent, depth + 1, ctx.tab);
        let outer = ind(ctx.indent, depth, ctx.tab);

        for (i, elem) in elements.iter().enumerate() {
            out.push_str(&inner);
            format_expression(elem, src, ctx, out, depth + 1);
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
                out.push_str(", ");
            }
            format_expression(elem, src, ctx, out, depth);
        }
        out.push(']');
    }
}

// ---------------------------------------------------------------------------
// Call expression
// ---------------------------------------------------------------------------

fn format_call_expression(node: &Node, src: &[u8], ctx: &Ctx, out: &mut String, depth: usize) {
    if let Some(func) = node.child_by_field_name("function") {
        format_expression(&func, src, ctx, out, depth);
    }

    // TS: type_arguments <number> on calls
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        if child.kind() == "type_arguments" {
            out.push_str(child.utf8_text(src).unwrap().trim());
            break;
        }
    }

    if let Some(args) = node.child_by_field_name("arguments") {
        format_arguments(&args, src, ctx, out, depth);
    }
}

fn format_arguments(node: &Node, src: &[u8], ctx: &Ctx, out: &mut String, depth: usize) {
    out.push('(');
    let mut cursor = node.walk();
    let args: Vec<Node> = node.named_children(&mut cursor).collect();

    for (i, arg) in args.iter().enumerate() {
        if i > 0 {
            out.push_str(", ");
        }
        format_expression(arg, src, ctx, out, depth);
    }
    out.push(')');
}

// ---------------------------------------------------------------------------
// Assignment expression
// ---------------------------------------------------------------------------

fn format_assignment_expression(
    node: &Node,
    src: &[u8],
    ctx: &Ctx,
    out: &mut String,
    depth: usize,
) {
    if let Some(left) = node.child_by_field_name("left") {
        format_expression(&left, src, ctx, out, depth);
    }

    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if !child.is_named() {
            let text = child.utf8_text(src).unwrap().trim();
            if text.contains('=') {
                out.push(' ');
                out.push_str(text);
                out.push(' ');
                break;
            }
        }
    }

    if let Some(right) = node.child_by_field_name("right") {
        format_expression(&right, src, ctx, out, depth);
    }
}

// ---------------------------------------------------------------------------
// Parenthesized expression
// ---------------------------------------------------------------------------

fn format_parenthesized_expression(
    node: &Node,
    src: &[u8],
    ctx: &Ctx,
    out: &mut String,
    depth: usize,
) {
    out.push('(');
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        format_expression(&child, src, ctx, out, depth);
    }
    out.push(')');
}

// ---------------------------------------------------------------------------
// Binary expression
// ---------------------------------------------------------------------------

fn format_binary_expression(node: &Node, src: &[u8], ctx: &Ctx, out: &mut String, depth: usize) {
    if let Some(left) = node.child_by_field_name("left") {
        format_expression(&left, src, ctx, out, depth);
    }

    if let Some(op) = node.child_by_field_name("operator") {
        out.push(' ');
        out.push_str(op.utf8_text(src).unwrap().trim());
        out.push(' ');
    }

    if let Some(right) = node.child_by_field_name("right") {
        format_expression(&right, src, ctx, out, depth);
    }
}

// ---------------------------------------------------------------------------
// Unary expression
// ---------------------------------------------------------------------------

fn format_unary_expression(node: &Node, src: &[u8], ctx: &Ctx, out: &mut String, depth: usize) {
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if !child.is_named() {
            let op = child.utf8_text(src).unwrap();
            out.push_str(op);
            if op.chars().all(|c| c.is_alphabetic()) {
                out.push(' ');
            }
            break;
        }
    }

    if let Some(arg) = node.child_by_field_name("argument") {
        format_expression(&arg, src, ctx, out, depth);
    }
}

// ---------------------------------------------------------------------------
// Ternary expression
// ---------------------------------------------------------------------------

fn format_ternary_expression(node: &Node, src: &[u8], ctx: &Ctx, out: &mut String, depth: usize) {
    if let Some(cond) = node.child_by_field_name("condition") {
        format_expression(&cond, src, ctx, out, depth);
    }
    out.push_str(" ? ");
    if let Some(cons) = node.child_by_field_name("consequence") {
        format_expression(&cons, src, ctx, out, depth);
    }
    out.push_str(" : ");
    if let Some(alt) = node.child_by_field_name("alternative") {
        format_expression(&alt, src, ctx, out, depth);
    }
}

// ---------------------------------------------------------------------------
// Member expression
// ---------------------------------------------------------------------------

fn format_member_expression(node: &Node, src: &[u8], ctx: &Ctx, out: &mut String, depth: usize) {
    if let Some(obj) = node.child_by_field_name("object") {
        format_expression(&obj, src, ctx, out, depth);
    }

    let mut cursor = node.walk();
    let mut is_optional = false;
    for child in node.children(&mut cursor) {
        if !child.is_named() && child.utf8_text(src).unwrap() == "?." {
            is_optional = true;
            break;
        }
    }

    if is_optional {
        out.push_str("?.");
    } else {
        out.push('.');
    }

    if let Some(prop) = node.child_by_field_name("property") {
        out.push_str(prop.utf8_text(src).unwrap().trim());
    }
}

// ---------------------------------------------------------------------------
// Subscript expression
// ---------------------------------------------------------------------------

fn format_subscript_expression(node: &Node, src: &[u8], ctx: &Ctx, out: &mut String, depth: usize) {
    if let Some(obj) = node.child_by_field_name("object") {
        format_expression(&obj, src, ctx, out, depth);
    }
    out.push('[');
    if let Some(index) = node.child_by_field_name("index") {
        format_expression(&index, src, ctx, out, depth);
    }
    out.push(']');
}

// ---------------------------------------------------------------------------
// New expression
// ---------------------------------------------------------------------------

fn format_new_expression(node: &Node, src: &[u8], ctx: &Ctx, out: &mut String, depth: usize) {
    out.push_str("new ");
    if let Some(constructor) = node.child_by_field_name("constructor") {
        format_expression(&constructor, src, ctx, out, depth);
    }
    if let Some(args) = node.child_by_field_name("arguments") {
        format_arguments(&args, src, ctx, out, depth);
    }
}

// ---------------------------------------------------------------------------
// Await expression
// ---------------------------------------------------------------------------

fn format_await_expression(node: &Node, src: &[u8], ctx: &Ctx, out: &mut String, depth: usize) {
    out.push_str("await ");
    let mut cursor = node.walk();
    if let Some(child) = node.named_children(&mut cursor).next() {
        format_expression(&child, src, ctx, out, depth);
    }
}

// ===========================================================================
// JSX
// ===========================================================================

fn format_jsx_element(node: &Node, src: &[u8], ctx: &Ctx, out: &mut String, depth: usize) {
    let open_tag = node.child_by_field_name("open_tag");
    let close_tag = node.child_by_field_name("close_tag");

    // Collect content children (everything between open and close tags)
    let mut children: Vec<Node> = Vec::new();
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        match child.kind() {
            "jsx_opening_element" | "jsx_closing_element" => {}
            _ => children.push(child),
        }
    }

    // Determine if we should render inline:
    // - no children
    // - single jsx_text or single jsx_expression
    // - mix of jsx_text and jsx_expression (prose with interpolation)
    let is_inline = children.is_empty()
        || (children.len() == 1 && matches!(children[0].kind(), "jsx_text" | "jsx_expression"))
        || jsx_is_inline_content(&children);

    if let Some(open) = open_tag {
        format_jsx_opening(&open, src, ctx, out, depth, is_inline);
    }

    if is_inline {
        // Single-line: <tag>text</tag> or <tag>text {expr} text</tag>
        for child in &children {
            format_jsx_inline_child(child, src, ctx, out, depth);
        }
    } else {
        // Multi-line: children indented
        for child in &children {
            match child.kind() {
                "jsx_text" => {
                    let text = child.utf8_text(src).unwrap().trim();
                    if !text.is_empty() {
                        out.push_str(ctx.nl.as_str());
                        out.push_str(&ind(ctx.indent, depth + 1, ctx.tab));
                        out.push_str(text);
                    }
                }
                _ => {
                    out.push_str(ctx.nl.as_str());
                    out.push_str(&ind(ctx.indent, depth + 1, ctx.tab));
                    format_expression(child, src, ctx, out, depth + 1);
                }
            }
        }
        out.push_str(ctx.nl.as_str());
        out.push_str(&ind(ctx.indent, depth, ctx.tab));
    }

    if let Some(close) = close_tag {
        format_jsx_closing(&close, src, out);
    }
}

/// Check if JSX children should be rendered inline.
/// Inline when: all children are jsx_text or jsx_expression with no nested jsx_element.
fn jsx_is_inline_content(children: &[Node]) -> bool {
    if children.is_empty() {
        return true;
    }
    // Must have at least one text node to qualify as inline prose
    let has_text = children.iter().any(|c| c.kind() == "jsx_text");
    if !has_text {
        return false;
    }
    children
        .iter()
        .all(|c| matches!(c.kind(), "jsx_text" | "jsx_expression"))
}

fn format_jsx_inline_child(node: &Node, src: &[u8], ctx: &Ctx, out: &mut String, depth: usize) {
    match node.kind() {
        "jsx_text" => {
            // Preserve internal spacing for inline content (e.g. "Hello " before {name})
            let text = node.utf8_text(src).unwrap();
            let trimmed = text.trim_matches('\n').trim_matches('\r');
            out.push_str(trimmed);
        }
        "jsx_expression" => {
            format_jsx_expression(node, src, ctx, out, depth);
        }
        _ => {
            format_expression(node, src, ctx, out, depth);
        }
    }
}

fn format_jsx_opening(
    node: &Node,
    src: &[u8],
    ctx: &Ctx,
    out: &mut String,
    depth: usize,
    is_inline: bool,
) {
    out.push('<');
    if let Some(name) = node.child_by_field_name("name") {
        format_jsx_tag_name(&name, src, out);
    }

    let mut cursor = node.walk();
    let attributes: Vec<Node> = node
        .children(&mut cursor)
        .filter(|child| child.kind() == "jsx_attribute")
        .collect();

    let wrap_attrs = !is_inline && ctx.jsx_bracket_same_line.is_some() && !attributes.is_empty();

    if !wrap_attrs {
        for attr in attributes {
            out.push(' ');
            format_jsx_attribute(&attr, src, ctx, out);
        }
        out.push('>');
        return;
    }

    for (i, attr) in attributes.iter().enumerate() {
        out.push_str(ctx.nl.as_str());
        out.push_str(&ind(ctx.indent, depth + 1, ctx.tab));
        format_jsx_attribute(attr, src, ctx, out);
        if i + 1 == attributes.len() && ctx.jsx_bracket_same_line == Some(true) {
            out.push('>');
        }
    }

    if ctx.jsx_bracket_same_line != Some(true) {
        out.push_str(ctx.nl.as_str());
        out.push_str(&ind(ctx.indent, depth, ctx.tab));
        out.push('>');
    }
}

fn format_jsx_closing(node: &Node, src: &[u8], out: &mut String) {
    out.push_str("</");
    if let Some(name) = node.child_by_field_name("name") {
        format_jsx_tag_name(&name, src, out);
    }
    out.push('>');
}

fn format_jsx_self_closing(node: &Node, src: &[u8], ctx: &Ctx, out: &mut String, depth: usize) {
    out.push('<');
    if let Some(name) = node.child_by_field_name("name") {
        format_jsx_tag_name(&name, src, out);
    }

    let mut cursor = node.walk();
    let attributes: Vec<Node> = node
        .children(&mut cursor)
        .filter(|child| child.kind() == "jsx_attribute")
        .collect();

    let wrap_attrs = ctx.jsx_bracket_same_line.is_some() && !attributes.is_empty();

    if !wrap_attrs {
        for attr in attributes {
            out.push(' ');
            format_jsx_attribute(&attr, src, ctx, out);
        }
        out.push_str(" />");
        return;
    }

    for (i, attr) in attributes.iter().enumerate() {
        out.push_str(ctx.nl.as_str());
        out.push_str(&ind(ctx.indent, depth + 1, ctx.tab));
        format_jsx_attribute(attr, src, ctx, out);
        if i + 1 == attributes.len() && ctx.jsx_bracket_same_line == Some(true) {
            out.push_str(" />");
        }
    }

    if ctx.jsx_bracket_same_line != Some(true) {
        out.push_str(ctx.nl.as_str());
        out.push_str(&ind(ctx.indent, depth, ctx.tab));
        out.push_str("/>");
    }
}

fn format_jsx_fragment(node: &Node, src: &[u8], ctx: &Ctx, out: &mut String, depth: usize) {
    // Collect content children
    let mut children: Vec<Node> = Vec::new();
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        match child.kind() {
            "jsx_opening_element" | "jsx_closing_element" => {}
            _ => children.push(child),
        }
    }

    out.push_str("<>");

    if children.is_empty() {
        // empty fragment
    } else {
        for child in &children {
            match child.kind() {
                "jsx_text" => {
                    let text = child.utf8_text(src).unwrap().trim();
                    if !text.is_empty() {
                        out.push_str(ctx.nl.as_str());
                        out.push_str(&ind(ctx.indent, depth + 1, ctx.tab));
                        out.push_str(text);
                    }
                }
                _ => {
                    out.push_str(ctx.nl.as_str());
                    out.push_str(&ind(ctx.indent, depth + 1, ctx.tab));
                    format_expression(child, src, ctx, out, depth + 1);
                }
            }
        }
        out.push_str(ctx.nl.as_str());
        out.push_str(&ind(ctx.indent, depth, ctx.tab));
    }

    out.push_str("</>");
}

fn format_jsx_expression(node: &Node, src: &[u8], ctx: &Ctx, out: &mut String, depth: usize) {
    out.push('{');
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        format_expression(&child, src, ctx, out, depth);
    }
    out.push('}');
}

fn format_jsx_tag_name(node: &Node, src: &[u8], out: &mut String) {
    // Can be identifier, member_expression, or nested_identifier
    out.push_str(node.utf8_text(src).unwrap().trim());
}

fn format_jsx_attribute(node: &Node, src: &[u8], ctx: &Ctx, out: &mut String) {
    let mut cursor = node.walk();
    let mut has_value = false;
    for child in node.children(&mut cursor) {
        match child.kind() {
            "property_identifier" | "jsx_namespace_name" => {
                out.push_str(child.utf8_text(src).unwrap().trim());
            }
            "=" => {
                out.push('=');
                has_value = true;
            }
            "string" => {
                out.push_str(&convert_quotes(
                    child.utf8_text(src).unwrap(),
                    ctx.quote_style,
                ));
            }
            "jsx_expression" => {
                format_jsx_expression(&child, src, ctx, out, 0);
            }
            _ if child.is_named() && has_value => {
                out.push_str(child.utf8_text(src).unwrap().trim());
            }
            _ => {}
        }
    }
}

// ===========================================================================
// TypeScript-specific: type helpers
// ===========================================================================

/// Format `: Type` — outputs as-is from source (preserving type syntax).
fn format_type_annotation(node: &Node, src: &[u8], ctx: &Ctx, out: &mut String) {
    // node is type_annotation: ": Type"
    if ctx.type_annotation_spacing {
        out.push_str(": ");
    } else {
        out.push(':');
    }
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        format_type_node(&child, src, out);
    }
}

/// Format `<T, U>` type parameters.
fn format_type_parameters(node: &Node, src: &[u8], out: &mut String) {
    out.push_str(node.utf8_text(src).unwrap().trim());
}

/// Format a type node with proper spacing for unions/intersections.
fn format_type_node(node: &Node, src: &[u8], out: &mut String) {
    match node.kind() {
        "union_type" => {
            let mut cursor = node.walk();
            let mut first = true;
            for child in node.named_children(&mut cursor) {
                if !first {
                    out.push_str(" | ");
                }
                first = false;
                format_type_node(&child, src, out);
            }
        }
        "intersection_type" => {
            let mut cursor = node.walk();
            let mut first = true;
            for child in node.named_children(&mut cursor) {
                if !first {
                    out.push_str(" & ");
                }
                first = false;
                format_type_node(&child, src, out);
            }
        }
        _ => out.push_str(node.utf8_text(src).unwrap().trim()),
    }
}

// ===========================================================================
// TypeScript-specific: statements
// ===========================================================================

fn format_interface_declaration(
    node: &Node,
    src: &[u8],
    ctx: &Ctx,
    out: &mut String,
    depth: usize,
) {
    let prefix = &ind(ctx.indent, depth, ctx.tab);
    out.push_str(prefix);
    out.push_str("interface ");

    // name (type_identifier)
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        match child.kind() {
            "type_identifier" => {
                out.push_str(child.utf8_text(src).unwrap().trim());
            }
            "type_parameters" => {
                format_type_parameters(&child, src, out);
            }
            "extends_type_clause" => {
                out.push(' ');
                out.push_str(child.utf8_text(src).unwrap().trim());
            }
            "interface_body" | "object_type" => {
                pre_block(ctx, out, depth);
                format_interface_body(&child, src, ctx, out, depth);
            }
            _ => {}
        }
    }
}

fn format_interface_body(node: &Node, src: &[u8], ctx: &Ctx, out: &mut String, depth: usize) {
    let prefix = &ind(ctx.indent, depth, ctx.tab);
    out.push('{');

    let mut cursor = node.walk();
    let members: Vec<Node> = node.named_children(&mut cursor).collect();

    if members.is_empty() {
        out.push('}');
    } else {
        out.push_str(ctx.nl.as_str());
        for member in &members {
            let inner = ind(ctx.indent, depth + 1, ctx.tab);
            out.push_str(&inner);
            format_interface_member(member, src, ctx, out);
            out.push_str(semi(ctx));
            out.push_str(ctx.nl.as_str());
        }
        out.push_str(prefix);
        out.push('}');
    }
}

fn format_interface_member(node: &Node, src: &[u8], ctx: &Ctx, out: &mut String) {
    match node.kind() {
        "property_signature" => {
            if let Some(name) = node.child_by_field_name("name") {
                out.push_str(name.utf8_text(src).unwrap().trim());
            }
            // optional ?
            let mut cursor = node.walk();
            for child in node.children(&mut cursor) {
                if !child.is_named() && child.utf8_text(src).unwrap() == "?" {
                    out.push('?');
                    break;
                }
            }
            if let Some(type_ann) = node.child_by_field_name("type") {
                format_type_annotation(&type_ann, src, ctx, out);
            }
        }
        "method_signature" => {
            if let Some(name) = node.child_by_field_name("name") {
                out.push_str(name.utf8_text(src).unwrap().trim());
            }
            if let Some(params) = node.child_by_field_name("parameters") {
                out.push_str(params.utf8_text(src).unwrap().trim());
            }
            // return type
            let mut cursor = node.walk();
            let mut seen_params = false;
            for child in node.named_children(&mut cursor) {
                if child.kind() == "formal_parameters" {
                    seen_params = true;
                } else if seen_params && child.kind() == "type_annotation" {
                    format_type_annotation(&child, src, ctx, out);
                    break;
                }
            }
        }
        _ => out.push_str(node.utf8_text(src).unwrap().trim()),
    }
}

fn format_type_alias_declaration(
    node: &Node,
    src: &[u8],
    ctx: &Ctx,
    out: &mut String,
    depth: usize,
) {
    let prefix = &ind(ctx.indent, depth, ctx.tab);
    out.push_str(prefix);
    out.push_str("type ");

    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        match child.kind() {
            "type" | ";" => {}
            "type_identifier" => {
                out.push_str(child.utf8_text(src).unwrap().trim());
            }
            "type_parameters" => {
                format_type_parameters(&child, src, out);
            }
            "=" => {
                out.push_str(" = ");
            }
            _ if child.is_named() => {
                format_type_node(&child, src, out);
            }
            _ => {}
        }
    }

    out.push_str(semi(ctx));
}

fn format_enum_declaration(node: &Node, src: &[u8], ctx: &Ctx, out: &mut String, depth: usize) {
    let prefix = &ind(ctx.indent, depth, ctx.tab);
    out.push_str(prefix);

    // Check for "const" enum
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if !child.is_named() && child.utf8_text(src).unwrap() == "const" {
            out.push_str("const ");
            break;
        }
    }

    out.push_str("enum ");

    if let Some(name) = node.child_by_field_name("name") {
        out.push_str(name.utf8_text(src).unwrap().trim());
    }

    pre_block(ctx, out, depth);

    // enum_body
    let mut cursor2 = node.walk();
    for child in node.named_children(&mut cursor2) {
        if child.kind() == "enum_body" {
            format_enum_body(&child, src, ctx, out, depth);
            break;
        }
    }
}

fn format_enum_body(node: &Node, src: &[u8], ctx: &Ctx, out: &mut String, depth: usize) {
    let prefix = &ind(ctx.indent, depth, ctx.tab);
    out.push('{');

    let mut cursor = node.walk();
    let members: Vec<Node> = node.named_children(&mut cursor).collect();

    if members.is_empty() {
        out.push('}');
    } else {
        out.push_str(ctx.nl.as_str());
        for (i, member) in members.iter().enumerate() {
            let inner = ind(ctx.indent, depth + 1, ctx.tab);
            out.push_str(&inner);
            format_enum_member(member, src, ctx, out, depth + 1);
            if i < members.len() - 1 {
                out.push(',');
            } else if ctx.trailing_comma {
                out.push(',');
            }
            out.push_str(ctx.nl.as_str());
        }
        out.push_str(prefix);
        out.push('}');
    }
}

fn format_enum_member(node: &Node, src: &[u8], ctx: &Ctx, out: &mut String, depth: usize) {
    match node.kind() {
        "enum_assignment" => {
            if let Some(name) = node.child_by_field_name("name") {
                out.push_str(name.utf8_text(src).unwrap().trim());
            }
            out.push_str(" = ");
            if let Some(value) = node.child_by_field_name("value") {
                format_expression(&value, src, ctx, out, depth);
            }
        }
        _ => out.push_str(node.utf8_text(src).unwrap().trim()),
    }
}

fn format_abstract_class_declaration(
    node: &Node,
    src: &[u8],
    ctx: &Ctx,
    out: &mut String,
    depth: usize,
) {
    let prefix = &ind(ctx.indent, depth, ctx.tab);
    out.push_str(prefix);
    out.push_str("abstract class");

    if let Some(name) = node.child_by_field_name("name") {
        out.push(' ');
        out.push_str(name.utf8_text(src).unwrap().trim());
    }

    // type_parameters
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        if child.kind() == "type_parameters" {
            format_type_parameters(&child, src, out);
            break;
        }
    }

    // class_heritage
    let mut cursor2 = node.walk();
    for child in node.named_children(&mut cursor2) {
        if child.kind() == "class_heritage" {
            out.push(' ');
            out.push_str(child.utf8_text(src).unwrap().trim());
        }
    }

    if let Some(body) = node.child_by_field_name("body") {
        pre_block(ctx, out, depth);
        format_class_body(&body, src, ctx, out, depth);
    }
}

// ===========================================================================
// TypeScript-specific: expressions
// ===========================================================================

fn format_as_expression(node: &Node, src: &[u8], ctx: &Ctx, out: &mut String, depth: usize) {
    // expr as Type
    let mut cursor = node.walk();
    let children: Vec<Node> = node.named_children(&mut cursor).collect();
    if let Some(expr) = children.first() {
        format_expression(expr, src, ctx, out, depth);
    }
    out.push_str(" as ");
    if children.len() > 1 {
        out.push_str(children[1].utf8_text(src).unwrap().trim());
    }
}

fn format_satisfies_expression(node: &Node, src: &[u8], ctx: &Ctx, out: &mut String, depth: usize) {
    let mut cursor = node.walk();
    let children: Vec<Node> = node.named_children(&mut cursor).collect();
    if let Some(expr) = children.first() {
        format_expression(expr, src, ctx, out, depth);
    }
    out.push_str(" satisfies ");
    if children.len() > 1 {
        out.push_str(children[1].utf8_text(src).unwrap().trim());
    }
}

fn format_non_null_expression(node: &Node, src: &[u8], ctx: &Ctx, out: &mut String, depth: usize) {
    let mut cursor = node.walk();
    if let Some(expr) = node.named_children(&mut cursor).next() {
        format_expression(&expr, src, ctx, out, depth);
    }
    out.push('!');
}

// ===========================================================================
// Tests
// ===========================================================================

#[cfg(test)]
mod tests {
    use super::*;
    use reformat_api::formatter::FormatConfig;

    fn fmt(input: &str) -> String {
        let config = FormatConfig::default();
        format_source(
            input,
            &config,
            &tree_sitter_javascript::LANGUAGE.into(),
            ExecutionMode::Strict,
        )
        .unwrap()
    }

    fn fmt_with(config: FormatConfig, input: &str) -> String {
        format_source(
            input,
            &config,
            &tree_sitter_javascript::LANGUAGE.into(),
            ExecutionMode::Strict,
        )
        .unwrap()
    }

    fn fmt_ts(input: &str) -> String {
        let config = FormatConfig::default();
        format_source(
            input,
            &config,
            &tree_sitter_typescript::language_tsx(),
            ExecutionMode::Strict,
        )
        .unwrap()
    }

    fn fmt_ts_with(config: FormatConfig, input: &str) -> String {
        format_source(
            input,
            &config,
            &tree_sitter_typescript::language_tsx(),
            ExecutionMode::Strict,
        )
        .unwrap()
    }

    fn ecma_config(options: &[(&str, &str)]) -> FormatConfig {
        let mut config = FormatConfig::default();
        for (key, value) in options {
            config.set_language_option(*key, *value);
        }
        config
    }

    // --- bracket_spacing = true (default) ---

    #[test]
    fn test_bracket_spacing_default_import() {
        assert_eq!(
            fmt("import {a, b} from 'mod';"),
            "import { a, b } from 'mod';\n"
        );
    }

    // --- bracket_spacing = false ---

    #[test]
    fn test_bracket_spacing_false_import() {
        let config = ecma_config(&[("bracket_spacing", "false")]);
        assert_eq!(
            fmt_with(config, "import {a, b} from 'mod';"),
            "import {a, b} from 'mod';\n"
        );
    }

    #[test]
    fn test_bracket_spacing_false_named_export() {
        let config = ecma_config(&[("bracket_spacing", "false")]);
        // Named exports go through format_named_imports too
        assert_eq!(
            fmt_with(config, "import { x } from 'y';"),
            "import {x} from 'y';\n"
        );
    }

    // --- brace_style: SameLine (default) ---

    #[test]
    fn test_brace_style_same_line_default() {
        assert_eq!(
            fmt("function foo() { return 1; }"),
            "function foo() {\n  return 1;\n}\n"
        );
    }

    // --- brace_style: NextLine ---

    #[test]
    fn test_brace_style_next_line_function() {
        let config = ecma_config(&[("brace_style", "next-line")]);
        assert_eq!(
            fmt_with(config, "function foo() { return 1; }"),
            "function foo()\n{\n  return 1;\n}\n"
        );
    }

    #[test]
    fn test_brace_style_next_line_if_else() {
        let config = ecma_config(&[("brace_style", "next-line")]);
        assert_eq!(
            fmt_with(config, "if (x) { a(); } else { b(); }"),
            "if (x)\n{\n  a();\n}\nelse\n{\n  b();\n}\n"
        );
    }

    #[test]
    fn test_brace_style_next_line_class() {
        let config = ecma_config(&[("brace_style", "next-line")]);
        assert_eq!(fmt_with(config, "class Foo { }"), "class Foo\n{}\n");
    }

    // --- brace_style: Stroustrup ---

    #[test]
    fn test_brace_style_stroustrup_if_else() {
        let config = ecma_config(&[("brace_style", "stroustrup")]);
        assert_eq!(
            fmt_with(config, "if (x) { a(); } else { b(); }"),
            "if (x) {\n  a();\n}\nelse {\n  b();\n}\n"
        );
    }

    #[test]
    fn test_brace_style_stroustrup_try_catch() {
        let config = ecma_config(&[("brace_style", "stroustrup")]);
        assert_eq!(
            fmt_with(
                config,
                "try { foo(); } catch (e) { bar(); } finally { baz(); }"
            ),
            "try {\n  foo();\n}\ncatch (e) {\n  bar();\n}\nfinally {\n  baz();\n}\n"
        );
    }

    // --- type_annotation_spacing = true (default) ---

    #[test]
    fn test_type_annotation_spacing_default() {
        assert_eq!(fmt_ts("const x: number = 1;"), "const x: number = 1;\n");
    }

    // --- type_annotation_spacing = false ---

    #[test]
    fn test_type_annotation_spacing_false() {
        let config = ecma_config(&[("type_annotation_spacing", "false")]);
        assert_eq!(
            fmt_ts_with(config, "const x: number = 1;"),
            "const x:number = 1;\n"
        );
    }

    #[test]
    fn test_type_annotation_spacing_false_function() {
        let config = ecma_config(&[("type_annotation_spacing", "false")]);
        assert_eq!(
            fmt_ts_with(
                config,
                "function add(a: number, b: number): number { return a + b; }"
            ),
            "function add(a:number, b:number):number {\n  return a + b;\n}\n"
        );
    }
}
