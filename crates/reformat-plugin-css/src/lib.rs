use anyhow::{Result, anyhow};
use tree_sitter::{Node, Parser};

use reformat_api::formatter::{
    ColorCase, ColorFunctionNotation, CombinatorSpacing, FormatConfig, Formatter, IndentStyle,
    LineEnding, PropertySort, QuoteStyle,
};
use reformat_api::ExecutionMode;

#[cfg(feature = "export-plugin")]
use reformat_api::formatter::config_from_options;
#[cfg(feature = "export-plugin")]
use reformat_api::formatter::Language;
#[cfg(feature = "export-plugin")]
use reformat_api::{
    FormatOutput, LanguageDescriptor, PLUGIN_API_VERSION, PluginError,
    PluginMetadata, PluginRequest, PluginResponse,
};

pub struct CssFormatter;

pub fn detect_line_ending(source: &[u8]) -> Option<LineEnding> {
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

pub fn resolve_indent(config: &FormatConfig) -> usize {
    config.indent_size.unwrap_or(2)
}

pub fn resolve_line_ending(config: &FormatConfig, source: &[u8]) -> LineEnding {
    config
        .line_ending
        .or_else(|| detect_line_ending(source))
        .unwrap_or(LineEnding::Lf)
}

pub fn resolve_tab(config: &FormatConfig) -> bool {
    config.indent_style == Some(IndentStyle::Tab)
}

#[derive(Clone, Copy)]
pub struct CssCtx {
    pub indent: usize,
    pub nl: LineEnding,
    pub tab: bool,
    pub property_sort: Option<PropertySort>,
    pub selector_combinator_spacing: Option<CombinatorSpacing>,
    pub color_case: Option<ColorCase>,
    pub hex_short: Option<bool>,
    pub newline_between_rules: Option<bool>,
    pub declaration_colon_space: Option<bool>,
    pub single_line_rule: Option<bool>,
    pub selector_list_newline: Option<bool>,
    pub value_list_newline: Option<bool>,
    pub function_paren_space: Option<bool>,
    pub quote_style: Option<QuoteStyle>,
    pub no_eol_semicolon: Option<bool>,
    pub color_function_notation: Option<ColorFunctionNotation>,
    pub shorthand_property: Option<bool>,
}

impl CssCtx {
    pub fn from_config(config: &FormatConfig, source: &[u8]) -> Self {
        Self {
            indent: resolve_indent(config),
            nl: resolve_line_ending(config, source),
            tab: resolve_tab(config),
            property_sort: match config.language_option("property_sort") {
                Some("alphabetical") => Some(PropertySort::Alphabetical),
                _ => None,
            },
            selector_combinator_spacing: match config.language_option("selector_combinator_spacing")
            {
                Some("always") => Some(CombinatorSpacing::Always),
                Some("never") => Some(CombinatorSpacing::Never),
                _ => None,
            },
            color_case: match config.language_option("color_case") {
                Some("lower") => Some(ColorCase::Lower),
                Some("upper") => Some(ColorCase::Upper),
                _ => None,
            },
            hex_short: parse_bool_option(config, "hex_short"),
            newline_between_rules: parse_bool_option(config, "newline_between_rules"),
            declaration_colon_space: parse_bool_option(config, "css_declaration_colon_space"),
            single_line_rule: parse_bool_option(config, "css_single_line_rule"),
            selector_list_newline: parse_bool_option(config, "css_selector_list_newline"),
            value_list_newline: parse_bool_option(config, "css_value_list_newline"),
            function_paren_space: parse_bool_option(config, "css_function_paren_space"),
            quote_style: match config.language_option("css_quote_style") {
                Some("single") => Some(QuoteStyle::Single),
                Some("double") => Some(QuoteStyle::Double),
                _ => None,
            },
            no_eol_semicolon: parse_bool_option(config, "css_no_eol_semicolon"),
            color_function_notation: match config.language_option("css_color_function_notation") {
                Some("modern") => Some(ColorFunctionNotation::Modern),
                Some("legacy") => Some(ColorFunctionNotation::Legacy),
                _ => None,
            },
            shorthand_property: parse_bool_option(config, "css_shorthand_property"),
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

impl Formatter for CssFormatter {
    fn format(&self, source: &str, config: &FormatConfig) -> Result<String> {
        format_with_mode(source, config, ExecutionMode::Strict)
    }
}

fn format_with_mode(source: &str, config: &FormatConfig, mode: ExecutionMode) -> Result<String> {
    let mut parser = Parser::new();
    parser.set_language(&tree_sitter_css::LANGUAGE.into())?;
    let tree = parser
        .parse(source, None)
        .ok_or_else(|| anyhow!("Failed to parse CSS"))?;
    let root = tree.root_node();

    if root.has_error() && mode == ExecutionMode::Strict {
        return Err(anyhow!("CSS contains syntax errors"));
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
    node.is_error()
        || node.is_missing()
        || node.kind() == "ERROR"
        || (node.has_error()
            && matches!(
                node.kind(),
                "rule_set"
                    | "media_statement"
                    | "supports_statement"
                    | "keyframes_statement"
                    | "keyframe_block"
                    | "block"
                    | "declaration"
                    | "last_declaration"
            ))
}

fn raw_text<'a>(node: &Node<'a>, source: &'a [u8]) -> &'a str {
    node.utf8_text(source).unwrap()
}

pub fn make_indent(size: usize, depth: usize, tab: bool) -> String {
    if tab {
        "\t".repeat(depth)
    } else {
        " ".repeat(size * depth)
    }
}

fn format_stylesheet(
    node: &Node,
    source: &[u8],
    ctx: &CssCtx,
    mode: ExecutionMode,
    out: &mut String,
) {
    let mut cursor = node.walk();
    let children: Vec<Node> = node.named_children(&mut cursor).collect();
    let blank_between = ctx.newline_between_rules.unwrap_or(true);

    for (i, child) in children.iter().enumerate() {
        if i > 0 {
            let prev = &children[i - 1];
            let needs_blank = matches!(
                child.kind(),
                "rule_set" | "media_statement" | "keyframes_statement" | "supports_statement"
            ) || matches!(
                prev.kind(),
                "rule_set" | "media_statement" | "keyframes_statement" | "supports_statement"
            );
            if needs_blank && blank_between {
                out.push_str(ctx.nl.as_str());
            }
        }

        format_top_level(&child, source, ctx, mode, out, 0);
        out.push_str(ctx.nl.as_str());
    }
}

fn format_top_level(
    node: &Node,
    source: &[u8],
    ctx: &CssCtx,
    mode: ExecutionMode,
    out: &mut String,
    depth: usize,
) {
    if mode == ExecutionMode::Editor && should_preserve_raw(node) {
        let ind = make_indent(ctx.indent, depth, ctx.tab);
        out.push_str(&ind);
        out.push_str(raw_text(node, source).trim_end());
        return;
    }

    match node.kind() {
        "rule_set" => format_rule_set(node, source, ctx, mode, out, depth),
        "media_statement" => format_media_statement(node, source, ctx, mode, out, depth),
        "keyframes_statement" => format_keyframes_statement(node, source, ctx, mode, out, depth),
        "supports_statement" => format_supports_statement(node, source, ctx, mode, out, depth),
        "import_statement" | "charset_statement" | "namespace_statement" => {
            format_at_statement(node, source, ctx, out, depth)
        }
        "at_rule" => format_at_statement(node, source, ctx, out, depth),
        "comment" => format_comment(node, source, ctx, out, depth),
        "declaration" | "last_declaration" => {
            let ind = make_indent(ctx.indent, depth, ctx.tab);
            out.push_str(&ind);
            format_declaration(node, source, out, ctx);
        }
        _ => {
            let ind = make_indent(ctx.indent, depth, ctx.tab);
            out.push_str(&ind);
            out.push_str(node.utf8_text(source).unwrap());
        }
    }
}

pub fn format_rule_set(
    node: &Node,
    source: &[u8],
    ctx: &CssCtx,
    mode: ExecutionMode,
    out: &mut String,
    depth: usize,
) {
    let ind = make_indent(ctx.indent, depth, ctx.tab);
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
        format_selectors(&sel, source, ctx, out, depth);
    }

    out.push_str(" {");

    if let Some(block) = block_node {
        let mut block_cursor = block.walk();
        let mut declarations: Vec<Node> = block.named_children(&mut block_cursor).collect();

        if declarations.is_empty() {
            out.push('}');
        } else {
            if ctx.property_sort == Some(PropertySort::Alphabetical)
                && declarations
                    .iter()
                    .all(|n| matches!(n.kind(), "declaration" | "last_declaration" | "comment"))
            {
                declarations.sort_by_key(|node| {
                    declaration_name(node, source)
                        .unwrap_or_default()
                        .to_lowercase()
                });
            }

            let single_line = ctx.single_line_rule.unwrap_or(false);
            let is_single_decl = declarations.len() == 1
                && matches!(declarations[0].kind(), "declaration" | "last_declaration");

            if single_line && is_single_decl {
                // Single-line format: `.foo { color: red; }`
                out.push(' ');
                format_declaration_ex(&declarations[0], source, out, ctx, true);
                out.push_str(" }");
            } else {
                out.push_str(ctx.nl.as_str());
                let count = declarations.len();
                for (i, child) in declarations.iter().enumerate() {
                    let is_last = i == count - 1;
                    format_block_child_ex(child, source, ctx, mode, out, depth + 1, is_last);
                    out.push_str(ctx.nl.as_str());
                }
                out.push_str(&ind);
                out.push('}');
            }
        }
    } else {
        out.push('}');
    }
}

pub fn format_selectors(node: &Node, source: &[u8], ctx: &CssCtx, out: &mut String, depth: usize) {
    let mut cursor = node.walk();
    let selectors: Vec<Node> = node.named_children(&mut cursor).collect();
    let ind = make_indent(ctx.indent, depth, ctx.tab);
    let newline_selectors = ctx.selector_list_newline.unwrap_or(true);

    for (i, sel) in selectors.iter().enumerate() {
        if i > 0 {
            out.push(',');
            if newline_selectors {
                out.push_str(ctx.nl.as_str());
                out.push_str(&ind);
            } else {
                out.push(' ');
            }
        }
        let text = sel.utf8_text(source).unwrap().trim();
        let text = normalize_selector(text, ctx);
        out.push_str(&text);
    }
}

pub fn format_block_child(
    node: &Node,
    source: &[u8],
    ctx: &CssCtx,
    mode: ExecutionMode,
    out: &mut String,
    depth: usize,
) {
    format_block_child_ex(node, source, ctx, mode, out, depth, false)
}

pub fn format_block_child_ex(
    node: &Node,
    source: &[u8],
    ctx: &CssCtx,
    mode: ExecutionMode,
    out: &mut String,
    depth: usize,
    is_last: bool,
) {
    if mode == ExecutionMode::Editor && should_preserve_raw(node) {
        let ind = make_indent(ctx.indent, depth, ctx.tab);
        out.push_str(&ind);
        out.push_str(raw_text(node, source).trim_end());
        return;
    }

    match node.kind() {
        "declaration" | "last_declaration" => {
            let ind = make_indent(ctx.indent, depth, ctx.tab);
            out.push_str(&ind);
            format_declaration_ex(node, source, out, ctx, is_last);
        }
        "rule_set" => format_rule_set(node, source, ctx, mode, out, depth),
        "media_statement" => format_media_statement(node, source, ctx, mode, out, depth),
        "comment" => format_comment(node, source, ctx, out, depth),
        "at_rule" => format_at_statement(node, source, ctx, out, depth),
        _ => {
            let ind = make_indent(ctx.indent, depth, ctx.tab);
            out.push_str(&ind);
            out.push_str(node.utf8_text(source).unwrap().trim());
        }
    }
}

pub fn format_declaration(node: &Node, source: &[u8], out: &mut String, ctx: &CssCtx) {
    format_declaration_ex(node, source, out, ctx, false);
}

pub fn format_declaration_ex(
    node: &Node,
    source: &[u8],
    out: &mut String,
    ctx: &CssCtx,
    is_last: bool,
) {
    let colon_space = ctx.declaration_colon_space.unwrap_or(true);
    let no_eol_semi = ctx.no_eol_semicolon.unwrap_or(false);

    let mut cursor = node.walk();
    let mut parts: Vec<(String, String)> = Vec::new();

    for child in node.children(&mut cursor) {
        parts.push((
            child.kind().to_string(),
            child.utf8_text(source).unwrap().trim().to_string(),
        ));
    }

    let mut first_value = true;
    for (kind, text) in &parts {
        match kind.as_str() {
            "property_name" => {
                out.push_str(text);
            }
            ":" => {
                if colon_space {
                    out.push_str(": ");
                } else {
                    out.push(':');
                }
            }
            "important" => {
                out.push_str(" !important");
            }
            ";" => {}
            _ if kind != "property_name" && text != ":" && text != ";" => {
                let text = normalize_colors(text, ctx);
                if !first_value {
                    out.push(' ');
                }
                first_value = false;
                out.push_str(&text);
            }
            _ => {}
        }
    }

    if !(is_last && no_eol_semi) {
        out.push(';');
    }
}

pub fn format_media_statement(
    node: &Node,
    source: &[u8],
    ctx: &CssCtx,
    mode: ExecutionMode,
    out: &mut String,
    depth: usize,
) {
    let ind = make_indent(ctx.indent, depth, ctx.tab);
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
                format_query(&child, source, &mut part);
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
                if i > 0
                    && ctx.newline_between_rules.unwrap_or(true)
                    && matches!(child.kind(), "rule_set" | "media_statement")
                {
                    out.push_str(ctx.nl.as_str());
                }
                format_block_child(&child, source, ctx, mode, out, depth + 1);
                out.push_str(ctx.nl.as_str());
            }
            out.push_str(&ind);
            out.push('}');
        }
    } else {
        out.push('}');
    }
}

pub fn format_supports_statement(
    node: &Node,
    source: &[u8],
    ctx: &CssCtx,
    mode: ExecutionMode,
    out: &mut String,
    depth: usize,
) {
    let ind = make_indent(ctx.indent, depth, ctx.tab);
    out.push_str(&ind);

    let mut cursor = node.walk();
    let mut query_parts: Vec<String> = Vec::new();
    let mut block_node = None;

    for child in node.children(&mut cursor) {
        match child.kind() {
            "block" => block_node = Some(child),
            "@supports" => query_parts.push("@supports".to_string()),
            "{" | "}" => {}
            _ => {
                let mut part = String::new();
                format_query(&child, source, &mut part);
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
                if i > 0
                    && ctx.newline_between_rules.unwrap_or(true)
                    && matches!(child.kind(), "rule_set" | "media_statement")
                {
                    out.push_str(ctx.nl.as_str());
                }
                format_block_child(&child, source, ctx, mode, out, depth + 1);
                out.push_str(ctx.nl.as_str());
            }
            out.push_str(&ind);
            out.push('}');
        }
    } else {
        out.push('}');
    }
}

pub fn format_keyframes_statement(
    node: &Node,
    source: &[u8],
    ctx: &CssCtx,
    mode: ExecutionMode,
    out: &mut String,
    depth: usize,
) {
    let ind = make_indent(ctx.indent, depth, ctx.tab);
    out.push_str(&ind);

    let mut cursor = node.walk();
    let mut name = String::new();
    let mut block_list_node = None;

    for child in node.children(&mut cursor) {
        match child.kind() {
            "keyframes_name" | "at_keyword" => {
                let text = child.utf8_text(source).unwrap().trim();
                if !name.is_empty() {
                    name.push(' ');
                }
                name.push_str(text);
            }
            "keyframe_block_list" => block_list_node = Some(child),
            _ => {
                let text = child.utf8_text(source).unwrap().trim();
                if text.starts_with('@') {
                    if !name.is_empty() {
                        name.push(' ');
                    }
                    name.push_str(text);
                }
            }
        }
    }

    out.push_str(&name);
    out.push_str(" {");

    if let Some(block_list) = block_list_node {
        let mut bl_cursor = block_list.walk();
        let blocks: Vec<Node> = block_list.named_children(&mut bl_cursor).collect();

        if blocks.is_empty() {
            out.push('}');
        } else {
            out.push_str(ctx.nl.as_str());
            for (i, block) in blocks.iter().enumerate() {
                if i > 0 && ctx.newline_between_rules.unwrap_or(true) {
                    out.push_str(ctx.nl.as_str());
                }
                format_keyframe_block(block, source, ctx, mode, out, depth + 1);
                out.push_str(ctx.nl.as_str());
            }
            out.push_str(&ind);
            out.push('}');
        }
    } else {
        out.push('}');
    }
}

pub fn format_keyframe_block(
    node: &Node,
    source: &[u8],
    ctx: &CssCtx,
    mode: ExecutionMode,
    out: &mut String,
    depth: usize,
) {
    let ind = make_indent(ctx.indent, depth, ctx.tab);
    out.push_str(&ind);

    let mut cursor = node.walk();
    let mut selector_text = String::new();
    let mut block_node = None;

    for child in node.named_children(&mut cursor) {
        match child.kind() {
            "block" => block_node = Some(child),
            "from" | "to" | "integer_value" => {
                selector_text = child.utf8_text(source).unwrap().trim().to_string();
            }
            _ => {}
        }
    }

    out.push_str(&selector_text);
    out.push_str(" {");

    if let Some(block) = block_node {
        let mut block_cursor = block.walk();
        let declarations: Vec<Node> = block.named_children(&mut block_cursor).collect();

        if declarations.is_empty() {
            out.push('}');
        } else {
            out.push_str(ctx.nl.as_str());
            for child in &declarations {
                format_block_child(child, source, ctx, mode, out, depth + 1);
                out.push_str(ctx.nl.as_str());
            }
            out.push_str(&ind);
            out.push('}');
        }
    } else {
        out.push('}');
    }
}

pub fn format_query(node: &Node, source: &[u8], out: &mut String) {
    match node.kind() {
        "feature_query" => {
            out.push('(');
            let mut cursor = node.walk();
            for child in node.children(&mut cursor) {
                match child.kind() {
                    "(" | ")" => {}
                    ":" => out.push_str(": "),
                    _ => {
                        out.push_str(child.utf8_text(source).unwrap().trim());
                    }
                }
            }
            out.push(')');
        }
        "binary_query" => {
            let mut cursor = node.walk();
            let mut first = true;
            for child in node.children(&mut cursor) {
                if !first && matches!(child.kind(), "and" | "or") {
                    out.push(' ');
                }
                format_query(&child, source, out);
                if matches!(child.kind(), "and" | "or") {
                    out.push(' ');
                }
                first = false;
            }
        }
        "unary_query" => {
            let mut cursor = node.walk();
            let mut first = true;
            for child in node.children(&mut cursor) {
                if !first {
                    out.push(' ');
                }
                format_query(&child, source, out);
                first = false;
            }
        }
        "parenthesized_query" => {
            out.push('(');
            let mut cursor = node.walk();
            for child in node.named_children(&mut cursor) {
                format_query(&child, source, out);
            }
            out.push(')');
        }
        _ => {
            out.push_str(node.utf8_text(source).unwrap().trim());
        }
    }
}

pub fn format_at_statement(
    node: &Node,
    source: &[u8],
    ctx: &CssCtx,
    out: &mut String,
    depth: usize,
) {
    let ind = make_indent(ctx.indent, depth, ctx.tab);
    out.push_str(&ind);

    let mut cursor = node.walk();
    let mut parts: Vec<String> = Vec::new();

    for child in node.children(&mut cursor) {
        let text = child.utf8_text(source).unwrap().trim().to_string();
        if text == ";" {
            continue;
        }
        if !text.is_empty() {
            parts.push(text);
        }
    }

    out.push_str(&parts.join(" "));
    out.push(';');
}

pub fn format_comment(node: &Node, source: &[u8], ctx: &CssCtx, out: &mut String, depth: usize) {
    let ind = make_indent(ctx.indent, depth, ctx.tab);
    out.push_str(&ind);
    out.push_str(node.utf8_text(source).unwrap().trim());
}

pub fn declaration_name(node: &Node, source: &[u8]) -> Option<String> {
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if child.kind() == "property_name" {
            return Some(child.utf8_text(source).unwrap().trim().to_string());
        }
    }
    None
}

fn normalize_selector(text: &str, ctx: &CssCtx) -> String {
    match ctx.selector_combinator_spacing {
        Some(CombinatorSpacing::Always) => normalize_combinator_spacing(text, true),
        Some(CombinatorSpacing::Never) => normalize_combinator_spacing(text, false),
        None => text.to_string(),
    }
}

fn normalize_combinator_spacing(text: &str, spaced: bool) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    let mut in_attr = false;
    let mut in_paren = false;
    let mut in_string: Option<char> = None;

    while let Some(ch) = chars.next() {
        if let Some(q) = in_string {
            out.push(ch);
            if ch == q {
                in_string = None;
            } else if ch == '\\' {
                if let Some(next) = chars.next() {
                    out.push(next);
                }
            }
            continue;
        }

        match ch {
            '"' | '\'' => {
                in_string = Some(ch);
                out.push(ch);
            }
            '[' => {
                in_attr = true;
                out.push(ch);
            }
            ']' => {
                in_attr = false;
                out.push(ch);
            }
            '(' => {
                in_paren = true;
                out.push(ch);
            }
            ')' => {
                in_paren = false;
                out.push(ch);
            }
            '>' | '+' | '~' if !in_attr && !in_paren => {
                while out.ends_with(' ') {
                    out.pop();
                }
                if spaced {
                    out.push(' ');
                    out.push(ch);
                    out.push(' ');
                    while let Some(' ') = chars.peek() {
                        chars.next();
                    }
                } else {
                    out.push(ch);
                    while let Some(' ') = chars.peek() {
                        chars.next();
                    }
                }
            }
            _ => out.push(ch),
        }
    }

    out
}

fn normalize_colors(text: &str, ctx: &CssCtx) -> String {
    if ctx.color_case.is_none() && ctx.hex_short.is_none() {
        return text.to_string();
    }

    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch != '#' {
            out.push(ch);
            continue;
        }
        let mut hex = String::new();
        while let Some(&next) = chars.peek() {
            if next.is_ascii_hexdigit() {
                hex.push(next);
                chars.next();
            } else {
                break;
            }
        }

        if hex.is_empty() {
            out.push('#');
            continue;
        }

        let mut normalized = hex;
        if let Some(color_case) = ctx.color_case {
            normalized = match color_case {
                ColorCase::Lower => normalized.to_lowercase(),
                ColorCase::Upper => normalized.to_uppercase(),
            };
        }

        if let Some(hex_short) = ctx.hex_short {
            if hex_short && normalized.len() == 6 {
                let chars: Vec<char> = normalized.chars().collect();
                if chars[0] == chars[1] && chars[2] == chars[3] && chars[4] == chars[5] {
                    normalized = vec![chars[0], chars[2], chars[4]].iter().collect();
                }
            } else if !hex_short && normalized.len() == 3 {
                let chars: Vec<char> = normalized.chars().collect();
                normalized = vec![chars[0], chars[0], chars[1], chars[1], chars[2], chars[2]]
                    .iter()
                    .collect();
            }
        }

        out.push('#');
        out.push_str(&normalized);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use reformat_api::formatter::{FormatConfig, Formatter};

    fn fmt(input: &str) -> String {
        let f = CssFormatter;
        let config = FormatConfig::default();
        f.format(input, &config).unwrap()
    }

    fn fmt_with(config: FormatConfig, input: &str) -> String {
        let f = CssFormatter;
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
    fn test_simple_rule() {
        let input = "body{color:red;}";
        let expected = "body {\n  color: red;\n}\n";
        assert_eq!(fmt(input), expected);
    }

    #[test]
    fn test_multiple_declarations() {
        let input = "body{color:red;font-size:16px;margin:0;}";
        let expected = "body {\n  color: red;\n  font-size: 16px;\n  margin: 0;\n}\n";
        assert_eq!(fmt(input), expected);
    }

    #[test]
    fn test_multiple_selectors() {
        let input = "h1,h2,h3{color:blue;}";
        let expected = "h1,\nh2,\nh3 {\n  color: blue;\n}\n";
        assert_eq!(fmt(input), expected);
    }

    #[test]
    fn test_class_selector() {
        let input = ".container{padding:10px;}";
        let expected = ".container {\n  padding: 10px;\n}\n";
        assert_eq!(fmt(input), expected);
    }

    #[test]
    fn test_property_sort_alphabetical() {
        let input = "body{b:1;a:2;}";
        let config = css_config(&[("property_sort", "alphabetical")]);
        let expected = "body {\n  a: 2;\n  b: 1;\n}\n";
        assert_eq!(fmt_with(config, input), expected);
    }

    #[test]
    fn test_selector_combinator_spacing_always() {
        let input = "a>b+c~d{color:red;}";
        let config = css_config(&[("selector_combinator_spacing", "always")]);
        let expected = "a > b + c ~ d {\n  color: red;\n}\n";
        assert_eq!(fmt_with(config, input), expected);
    }

    #[test]
    fn test_selector_combinator_spacing_never() {
        let input = "a > b + c ~ d{color:red;}";
        let config = css_config(&[("selector_combinator_spacing", "never")]);
        let expected = "a>b+c~d {\n  color: red;\n}\n";
        assert_eq!(fmt_with(config, input), expected);
    }

    #[test]
    fn test_color_case_and_hex_short() {
        let input = "body{color:#AaBbCc;}";
        let config = css_config(&[("color_case", "lower"), ("hex_short", "true")]);
        let expected = "body {\n  color: #abc;\n}\n";
        assert_eq!(fmt_with(config, input), expected);
    }

    #[test]
    fn test_hex_short_false_expands() {
        let input = "body{color:#abc;}";
        let config = css_config(&[("color_case", "upper"), ("hex_short", "false")]);
        let expected = "body {\n  color: #AABBCC;\n}\n";
        assert_eq!(fmt_with(config, input), expected);
    }

    #[test]
    fn test_newline_between_rules_false() {
        let input = "a{color:red;}b{color:blue;}";
        let config = css_config(&[("newline_between_rules", "false")]);
        let expected = "a {\n  color: red;\n}\nb {\n  color: blue;\n}\n";
        assert_eq!(fmt_with(config, input), expected);
    }

    #[test]
    fn test_id_selector() {
        let input = "#main{width:100%;}";
        let expected = "#main {\n  width: 100%;\n}\n";
        assert_eq!(fmt(input), expected);
    }

    #[test]
    fn test_empty_rule() {
        let input = "body{}";
        let expected = "body {}\n";
        assert_eq!(fmt(input), expected);
    }

    #[test]
    fn test_important() {
        let input = "body{color:red !important;}";
        let expected = "body {\n  color: red !important;\n}\n";
        assert_eq!(fmt(input), expected);
    }

    #[test]
    fn test_media_query() {
        let input = "@media(max-width:600px){.container{padding:10px;}}";
        let expected = "@media (max-width: 600px) {\n  .container {\n    padding: 10px;\n  }\n}\n";
        assert_eq!(fmt(input), expected);
    }

    #[test]
    fn test_import() {
        let input = "@import url(\"style.css\");";
        let expected = "@import url(\"style.css\");\n";
        assert_eq!(fmt(input), expected);
    }

    #[test]
    fn test_multiple_rules_blank_line() {
        let input = "body{color:red;}h1{font-size:24px;}";
        let expected = "body {\n  color: red;\n}\n\nh1 {\n  font-size: 24px;\n}\n";
        assert_eq!(fmt(input), expected);
    }

    #[test]
    fn test_pseudo_class() {
        let input = "a:hover{color:blue;}";
        let expected = "a:hover {\n  color: blue;\n}\n";
        assert_eq!(fmt(input), expected);
    }

    #[test]
    fn test_parse_error() {
        let f = CssFormatter;
        let config = FormatConfig::default();
        assert!(f.format("{{{invalid", &config).is_err());
    }

    #[test]
    fn test_auto_detect_crlf() {
        let f = CssFormatter;
        let config = FormatConfig::default();
        let result = f.format("body {\r\n  color: red;\r\n}", &config).unwrap();
        assert!(result.contains("\r\n"));
    }
    // -----------------------------------------------------------------------
    // New config option tests
    // -----------------------------------------------------------------------

    #[test]
    fn test_declaration_colon_no_space() {
        let config = css_config(&[("css_declaration_colon_space", "false")]);
        let input = "body { color: red; }";
        let expected = "body {\n  color:red;\n}\n";
        assert_eq!(fmt_with(config, input), expected);
    }

    #[test]
    fn test_declaration_colon_space_default() {
        // Default (true) should produce a space after the colon
        let input = "body{color:red;}";
        let expected = "body {\n  color: red;\n}\n";
        assert_eq!(fmt(input), expected);
    }

    #[test]
    fn test_single_line_rule() {
        let config = css_config(&[("css_single_line_rule", "true")]);
        let input = ".foo { color: red; }";
        let expected = ".foo { color: red; }\n";
        assert_eq!(fmt_with(config, input), expected);
    }

    #[test]
    fn test_single_line_rule_multi_decl_stays_multiline() {
        let config = css_config(&[("css_single_line_rule", "true")]);
        let input = ".foo { color: red; font-size: 16px; }";
        let expected = ".foo {\n  color: red;\n  font-size: 16px;\n}\n";
        assert_eq!(fmt_with(config, input), expected);
    }

    #[test]
    fn test_selector_list_no_newline() {
        let config = css_config(&[("css_selector_list_newline", "false")]);
        let input = "h1, h2, h3 { color: blue; }";
        let expected = "h1, h2, h3 {\n  color: blue;\n}\n";
        assert_eq!(fmt_with(config, input), expected);
    }

    #[test]
    fn test_selector_list_newline_default() {
        // Default (true) should produce newlines between selectors
        let input = "h1,h2,h3{color:blue;}";
        let expected = "h1,\nh2,\nh3 {\n  color: blue;\n}\n";
        assert_eq!(fmt(input), expected);
    }

    #[test]
    fn test_no_eol_semicolon() {
        let config = css_config(&[("css_no_eol_semicolon", "true")]);
        let input = "body { color: red; font-size: 16px; }";
        let expected = "body {\n  color: red;\n  font-size: 16px\n}\n";
        assert_eq!(fmt_with(config, input), expected);
    }

    #[test]
    fn test_single_line_rule_with_no_eol_semicolon() {
        let config = css_config(&[
            ("css_single_line_rule", "true"),
            ("css_no_eol_semicolon", "true"),
        ]);
        let input = ".foo { color: red; }";
        let expected = ".foo { color: red }\n";
        assert_eq!(fmt_with(config, input), expected);
    }

    #[test]
    fn test_colon_no_space_with_important() {
        let config = css_config(&[("css_declaration_colon_space", "false")]);
        let input = "body { color: red !important; }";
        let expected = "body {\n  color:red !important;\n}\n";
        assert_eq!(fmt_with(config, input), expected);
    }
}

#[cfg(feature = "export-plugin")]
pub fn css_plugin_metadata() -> PluginMetadata {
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
        name: "reformat-plugin-css".into(),
        version: env!("CARGO_PKG_VERSION").into(),
        api_version: PLUGIN_API_VERSION,
        languages: vec![LanguageDescriptor {
            name: "css".into(),
            extensions: vec!["css".into()],
        }],
        supported_options,
    }
}

#[cfg(feature = "export-plugin")]
pub fn css_plugin_run(request: PluginRequest) -> PluginResponse {
    let source = match request.task.source_utf8() {
        Ok(source) => source,
        Err(error) => return PluginResponse::Error(error),
    };
    let config = match config_from_options(Language::Css, &request.task.task.options) {
        Ok(config) => config,
        Err(error) => return PluginResponse::Error(PluginError::new(error)),
    };

    match format_with_mode(source, &config, request.task.task.mode) {
        Ok(code) => PluginResponse::Done(FormatOutput::from(code)),
        Err(error) => PluginResponse::Error(PluginError::new(error.to_string())),
    }
}

#[cfg(feature = "export-plugin")]
reformat_api::export_plugin!(css_plugin_metadata, css_plugin_run);

#[cfg(test)]
mod plugin_tests {
    use reformat_api::{ContentRef, FormatTask, PluginResponse, ResolvedTask};

    use super::*;

    #[test]
    fn metadata_declares_css_language() {
        let metadata = css_plugin_metadata();
        assert_eq!(metadata.name, "reformat-plugin-css");
        assert_eq!(metadata.languages[0].name, "css");
    }

    #[test]
    fn plugin_formats_css_with_options() {
        let response = css_plugin_run(reformat_api::PluginRequest {
            task: ResolvedTask {
                task: FormatTask {
                    task_id: 1,
                    parent_task_id: None,
                    slot: None,
                    language: "css".into(),
                    mode: reformat_api::ExecutionMode::Strict,
                    filepath: Some("test.css".into()),
                    source_ref: ContentRef {
                        content_id: 1,
                        start: 0,
                        end: 19,
                    },
                    options: serde_json::json!({
                        "css_no_eol_semicolon": "true"
                    }),
                },
                source: "a { color: red; }".into(),
            },
            child_results: Vec::new(),
        });

        match response {
            PluginResponse::Done(output) => {
                assert_eq!(output.code_utf8().unwrap(), "a {\n  color: red\n}\n");
            }
            PluginResponse::Spawn(_) => panic!("css plugin should not spawn child tasks"),
            PluginResponse::Error(error) => panic!("unexpected plugin error: {}", error.message),
        }
    }

    #[test]
    fn plugin_returns_original_source_in_editor_mode_on_parse_error() {
        let response = css_plugin_run(reformat_api::PluginRequest {
            task: ResolvedTask {
                task: FormatTask {
                    task_id: 1,
                    parent_task_id: None,
                    slot: None,
                    language: "css".into(),
                    mode: reformat_api::ExecutionMode::Editor,
                    filepath: Some("test.css".into()),
                    source_ref: ContentRef {
                        content_id: 1,
                        start: 0,
                        end: 10,
                    },
                    options: serde_json::Value::Null,
                },
                source: b"a { color:".to_vec(),
            },
            child_results: Vec::new(),
        });

        match response {
            PluginResponse::Done(output) => {
                assert_eq!(output.code_utf8().unwrap(), "a { color:\n");
            }
            PluginResponse::Spawn(_) => panic!("css plugin should not spawn child tasks"),
            PluginResponse::Error(error) => panic!("unexpected plugin error: {}", error.message),
        }
    }
}
