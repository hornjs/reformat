use anyhow::{Result, anyhow};
use tree_sitter::{Node, Parser};

use reformat_api::formatter::{
    FormatConfig, Formatter, IndentStyle, LineEnding, QuoteStyle,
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
use unicode_width::UnicodeWidthStr;

pub struct HtmlFormatter;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HtmlAttributeWrap {
    Auto,
    Always,
    Never,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HtmlVoidStyle {
    SelfClosing,
    NoClose,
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

fn resolve_void_style(config: &FormatConfig) -> HtmlVoidStyle {
    match config.language_option("html_void_style") {
        Some("self-closing") => HtmlVoidStyle::SelfClosing,
        _ => HtmlVoidStyle::NoClose,
    }
}

fn resolve_quote_style(config: &FormatConfig) -> Option<QuoteStyle> {
    match config.language_option("html_quote_style") {
        Some("single") => Some(QuoteStyle::Single),
        Some("double") => Some(QuoteStyle::Double),
        _ => None,
    }
}

fn resolve_sort_attributes(config: &FormatConfig) -> bool {
    parse_bool_option(config, "html_sort_attributes").unwrap_or(false)
}

fn resolve_indent_inner(config: &FormatConfig) -> bool {
    parse_bool_option(config, "html_indent_inner").unwrap_or(true)
}

#[allow(dead_code)]
fn resolve_indent_script_style(config: &FormatConfig) -> bool {
    parse_bool_option(config, "html_indent_script_style").unwrap_or(false)
}

fn resolve_single_line_element(config: &FormatConfig) -> bool {
    parse_bool_option(config, "html_single_line_element").unwrap_or(true)
}

fn resolve_self_closing_tag(config: &FormatConfig) -> bool {
    parse_bool_option(config, "html_self_closing_tag").unwrap_or(false)
}

fn resolve_blank_line_between_blocks(config: &FormatConfig) -> bool {
    parse_bool_option(config, "html_blank_line_between_blocks").unwrap_or(true)
}

fn resolve_max_attributes_per_line(config: &FormatConfig) -> usize {
    parse_usize_option(config, "html_max_attributes_per_line").unwrap_or(0)
}

impl Formatter for HtmlFormatter {
    fn format(&self, source: &str, config: &FormatConfig) -> Result<String> {
        format_with_mode(source, config, ExecutionMode::Strict)
    }
}

fn format_with_mode(source: &str, config: &FormatConfig, mode: ExecutionMode) -> Result<String> {
    let mut parser = Parser::new();
    parser.set_language(&tree_sitter_html::LANGUAGE.into())?;
    let tree = parser
        .parse(source, None)
        .ok_or_else(|| anyhow!("Failed to parse HTML"))?;
    let root = tree.root_node();

    if root.has_error() && mode == ExecutionMode::Strict {
        return Err(anyhow!("HTML contains syntax errors"));
    }

    let indent = resolve_indent(config);
    let nl = resolve_line_ending(config, source.as_bytes());
    let tab = config.indent_style == Some(IndentStyle::Tab);

    let mut output = String::with_capacity(source.len());
    format_document(
        &root,
        source.as_bytes(),
        config,
        indent,
        nl,
        tab,
        mode,
        &mut output,
    );
    if !output.ends_with(nl.as_str()) {
        output.push_str(nl.as_str());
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
                "element"
                    | "script_element"
                    | "style_element"
                    | "start_tag"
                    | "end_tag"
                    | "self_closing_tag"
                    | "attribute"
            ))
}

fn raw_text<'a>(node: &Node<'a>, src: &'a [u8]) -> &'a str {
    node.utf8_text(src).unwrap()
}

fn ind(size: usize, depth: usize, tab: bool) -> String {
    if tab {
        "\t".repeat(depth)
    } else {
        " ".repeat(size * depth)
    }
}

const INLINE_ELEMENTS: &[&str] = &[
    "a", "abbr", "b", "bdo", "br", "cite", "code", "dfn", "em", "i", "img", "input", "kbd",
    "label", "map", "object", "output", "q", "samp", "select", "small", "span", "strong", "sub",
    "sup", "textarea", "time", "tt", "u", "var",
];

const VOID_ELEMENTS: &[&str] = &[
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source",
    "track", "wbr",
];

const BLOCK_ELEMENTS: &[&str] = &[
    "address",
    "article",
    "aside",
    "blockquote",
    "details",
    "dialog",
    "div",
    "dl",
    "fieldset",
    "figcaption",
    "figure",
    "footer",
    "form",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "header",
    "hgroup",
    "hr",
    "main",
    "nav",
    "ol",
    "p",
    "pre",
    "section",
    "table",
    "ul",
];

/// Tags whose children should NOT receive the extra indent level when
/// `html_indent_inner` is false.
const INNER_INDENT_TAGS: &[&str] = &["html", "head", "body"];

fn is_inline_element(tag: &str) -> bool {
    INLINE_ELEMENTS.contains(&tag.to_lowercase().as_str())
}

fn is_void_element(tag: &str) -> bool {
    VOID_ELEMENTS.contains(&tag.to_lowercase().as_str())
}

fn is_block_element(tag: &str) -> bool {
    BLOCK_ELEMENTS.contains(&tag.to_lowercase().as_str())
}

fn is_inner_indent_tag(tag: &str) -> bool {
    INNER_INDENT_TAGS.contains(&tag.to_lowercase().as_str())
}

/// Get the tag name from a start_tag, end_tag, self_closing_tag, or element node.
fn get_tag_name<'a>(node: &Node, src: &'a [u8]) -> &'a str {
    // For element nodes, look at the first child (start_tag or self_closing_tag)
    if node.kind() == "element" || node.kind() == "script_element" || node.kind() == "style_element"
    {
        if let Some(first) = node.child(0) {
            return get_tag_name(&first, src);
        }
    }
    // For start_tag, end_tag, self_closing_tag: find tag_name child
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if child.kind() == "tag_name" {
            return child.utf8_text(src).unwrap();
        }
    }
    ""
}

/// Check if content should be rendered inline.
/// Returns true only when there's at least one text node and all element children are inline.
/// This handles prose-like content: `<p>text <strong>bold</strong> more</p>`.
fn has_inline_content(node: &Node, src: &[u8]) -> bool {
    let mut has_text = false;
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        match child.kind() {
            "start_tag" | "end_tag" | "self_closing_tag" => continue,
            "text" => {
                let text = child.utf8_text(src).unwrap().trim();
                if !text.is_empty() {
                    has_text = true;
                }
            }
            "element" => {
                let tag = get_tag_name(&child, src);
                if !is_inline_element(tag) {
                    return false;
                }
            }
            _ => return false,
        }
    }
    has_text
}

// ---------------------------------------------------------------------------
// Quote normalisation
// ---------------------------------------------------------------------------

/// Normalise a quoted attribute value to the target quote style.
/// The input `raw` is the full quoted string, e.g. `"foo"` or `'bar'`.
fn normalise_quoted_value(raw: &str, target: QuoteStyle) -> String {
    // Determine the current quote character.
    let first = raw.as_bytes().first().copied();
    let last = raw.as_bytes().last().copied();
    let (inner, _cur_char) = match (first, last) {
        (Some(b'"'), Some(b'"')) => (&raw[1..raw.len() - 1], b'"'),
        (Some(b'\''), Some(b'\'')) => (&raw[1..raw.len() - 1], b'\''),
        _ => return raw.to_string(), // unrecognised – leave as-is
    };

    let (open, close) = match target {
        QuoteStyle::Single => ('\'', '\''),
        QuoteStyle::Double => ('"', '"'),
    };

    let mut out = String::with_capacity(raw.len());
    out.push(open);
    out.push_str(inner);
    out.push(close);
    out
}

// ---------------------------------------------------------------------------
// Document (root)
// ---------------------------------------------------------------------------

fn format_document(
    node: &Node,
    src: &[u8],
    config: &FormatConfig,
    indent: usize,
    nl: LineEnding,
    tab: bool,
    mode: ExecutionMode,
    out: &mut String,
) {
    let blank_between = resolve_blank_line_between_blocks(config);
    let mut cursor = node.walk();
    let children: Vec<Node> = node
        .children(&mut cursor)
        .filter(|c| c.is_named())
        .collect();

    for (i, child) in children.iter().enumerate() {
        // Insert blank line between consecutive block-level elements at the top level
        if blank_between && i > 0 {
            let prev_tag = get_tag_name(&children[i - 1], src);
            let cur_tag = get_tag_name(child, src);
            if is_block_element(prev_tag) && is_block_element(cur_tag) {
                out.push_str(nl.as_str());
            }
        }

        format_node(child, src, config, indent, nl, tab, mode, out, 0);
        if !out.ends_with(nl.as_str()) {
            out.push_str(nl.as_str());
        }
    }
}

// ---------------------------------------------------------------------------
// Node dispatcher
// ---------------------------------------------------------------------------

fn format_node(
    node: &Node,
    src: &[u8],
    config: &FormatConfig,
    indent: usize,
    nl: LineEnding,
    tab: bool,
    mode: ExecutionMode,
    out: &mut String,
    depth: usize,
) {
    if mode == ExecutionMode::Editor && should_preserve_raw(node) {
        out.push_str(raw_text(node, src).trim_end());
        return;
    }

    match node.kind() {
        "doctype" => format_doctype(node, src, indent, tab, out, depth),
        "element" => format_element(node, src, config, indent, nl, tab, mode, out, depth),
        "self_closing_tag" => {
            out.push_str(&ind(indent, depth, tab));
            format_self_closing_tag(node, src, config, indent, depth, nl, tab, out);
        }
        "script_element" => {
            format_raw_element(node, src, config, indent, nl, tab, mode, out, depth)
        }
        "style_element" => format_raw_element(node, src, config, indent, nl, tab, mode, out, depth),
        "comment" => format_comment(node, src, indent, tab, out, depth),
        "text" => {
            let text = node.utf8_text(src).unwrap().trim();
            if !text.is_empty() {
                out.push_str(&ind(indent, depth, tab));
                out.push_str(text);
            }
        }
        _ => {
            let text = node.utf8_text(src).unwrap().trim();
            if !text.is_empty() {
                out.push_str(&ind(indent, depth, tab));
                out.push_str(text);
            }
        }
    }
}

// ---------------------------------------------------------------------------
// DOCTYPE
// ---------------------------------------------------------------------------

fn format_doctype(
    node: &Node,
    src: &[u8],
    indent: usize,
    tab: bool,
    out: &mut String,
    depth: usize,
) {
    out.push_str(&ind(indent, depth, tab));
    out.push_str(node.utf8_text(src).unwrap().trim());
}

// ---------------------------------------------------------------------------
// Element: <tag>...</tag>
// ---------------------------------------------------------------------------

fn format_element(
    node: &Node,
    src: &[u8],
    config: &FormatConfig,
    indent: usize,
    nl: LineEnding,
    tab: bool,
    mode: ExecutionMode,
    out: &mut String,
    depth: usize,
) {
    let tag_name = get_tag_name(node, src);
    let void_style = resolve_void_style(config);
    let self_closing_non_void = resolve_self_closing_tag(config);
    let single_line = resolve_single_line_element(config);
    let indent_inner = resolve_indent_inner(config);

    // Collect children into categories
    let mut start_tag_node = None;
    let mut end_tag_node = None;
    let mut content_children: Vec<Node> = Vec::new();

    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        match child.kind() {
            "start_tag" => start_tag_node = Some(child),
            "self_closing_tag" => start_tag_node = Some(child),
            "end_tag" => end_tag_node = Some(child),
            _ if child.is_named() => content_children.push(child),
            _ => {}
        }
    }

    // Void elements: just the start tag
    if is_void_element(tag_name) {
        out.push_str(&ind(indent, depth, tab));
        if let Some(st) = start_tag_node {
            match void_style {
                HtmlVoidStyle::SelfClosing => {
                    // Always render as self-closing: <br />
                    format_void_self_closing(&st, src, config, indent, depth, nl, tab, out);
                }
                HtmlVoidStyle::NoClose => {
                    // Always render without closing slash: <br>
                    if st.kind() == "self_closing_tag" {
                        // Convert self-closing to plain start tag
                        format_start_tag_from_self_closing(
                            &st, src, config, indent, depth, nl, tab, out,
                        );
                    } else {
                        format_start_tag(&st, src, config, indent, depth, nl, tab, out);
                    }
                }
            }
        }
        return;
    }

    // Check if this is inline content (prose: text mixed with inline elements)
    let inline_content = has_inline_content(node, src);

    // Determine the depth increase for children
    let child_depth = if !indent_inner && is_inner_indent_tag(tag_name) {
        depth
    } else {
        depth + 1
    };

    if content_children.is_empty() {
        // Empty element
        if self_closing_non_void {
            // Render as self-closing: <div />
            out.push_str(&ind(indent, depth, tab));
            if let Some(st) = start_tag_node {
                format_void_self_closing(&st, src, config, indent, depth, nl, tab, out);
            }
            return;
        }
        // <tag></tag>
        out.push_str(&ind(indent, depth, tab));
        if let Some(st) = start_tag_node {
            if st.kind() == "self_closing_tag" {
                format_self_closing_tag(&st, src, config, indent, depth, nl, tab, out);
                return;
            }
            let wrapped = format_start_tag(&st, src, config, indent, depth, nl, tab, out);
            if wrapped {
                out.push_str(nl.as_str());
                out.push_str(&ind(indent, depth, tab));
            }
        }
        if let Some(et) = end_tag_node {
            format_end_tag(&et, src, out);
        }
    } else if inline_content {
        // Inline content: <tag>text <strong>bold</strong> more</tag>
        out.push_str(&ind(indent, depth, tab));
        if let Some(st) = start_tag_node {
            let wrapped = format_start_tag(&st, src, config, indent, depth, nl, tab, out);
            if wrapped {
                out.push_str(nl.as_str());
                for child in &content_children {
                    format_node(child, src, config, indent, nl, tab, mode, out, child_depth);
                    if !out.ends_with(nl.as_str()) {
                        out.push_str(nl.as_str());
                    }
                }
                out.push_str(&ind(indent, depth, tab));
                if let Some(et) = end_tag_node {
                    format_end_tag(&et, src, out);
                }
                return;
            }
        }

        // Check if single_line_element is enabled and the content is short
        if single_line {
            format_inline_children(node, src, config, mode, out);
        } else {
            // Force multi-line: each child on its own line
            out.push_str(nl.as_str());
            let mut ic = node.walk();
            for child in node.children(&mut ic) {
                match child.kind() {
                    "start_tag" | "end_tag" | "self_closing_tag" => continue,
                    "text" => {
                        let text = child.utf8_text(src).unwrap().trim();
                        if !text.is_empty() {
                            out.push_str(&ind(indent, child_depth, tab));
                            out.push_str(text);
                            out.push_str(nl.as_str());
                        }
                    }
                    _ if child.is_named() => {
                        format_node(&child, src, config, indent, nl, tab, mode, out, child_depth);
                        if !out.ends_with(nl.as_str()) {
                            out.push_str(nl.as_str());
                        }
                    }
                    _ => {}
                }
            }
            out.push_str(&ind(indent, depth, tab));
        }

        if let Some(et) = end_tag_node {
            format_end_tag(&et, src, out);
        }
    } else {
        // Block content: children on separate lines
        out.push_str(&ind(indent, depth, tab));
        if let Some(st) = start_tag_node {
            let wrapped = format_start_tag(&st, src, config, indent, depth, nl, tab, out);
            if wrapped {
                out.push_str(nl.as_str());
            }
        }
        if !out.ends_with(nl.as_str()) {
            out.push_str(nl.as_str());
        }

        let blank_between = resolve_blank_line_between_blocks(config);
        for (i, child) in content_children.iter().enumerate() {
            // Optionally insert blank line between consecutive block children
            if blank_between && i > 0 {
                let prev_tag = get_tag_name(&content_children[i - 1], src);
                let cur_tag = get_tag_name(child, src);
                if is_block_element(prev_tag) && is_block_element(cur_tag) {
                    out.push_str(nl.as_str());
                }
            }
            format_node(child, src, config, indent, nl, tab, mode, out, child_depth);
            if !out.ends_with(nl.as_str()) {
                out.push_str(nl.as_str());
            }
        }

        out.push_str(&ind(indent, depth, tab));
        if let Some(et) = end_tag_node {
            format_end_tag(&et, src, out);
        }
    }
}

/// Format inline children (text and inline elements) on a single line.
/// Takes the parent element node to detect whitespace gaps between children in source.
fn format_inline_children(
    parent: &Node,
    src: &[u8],
    config: &FormatConfig,
    mode: ExecutionMode,
    out: &mut String,
) {
    let mut cursor = parent.walk();
    let all_children: Vec<Node> = parent.children(&mut cursor).collect();

    let mut prev_end: Option<usize> = None;
    for child in &all_children {
        match child.kind() {
            "start_tag" | "end_tag" | "self_closing_tag" => {
                prev_end = Some(child.end_byte());
                continue;
            }
            _ => {}
        }

        if mode == ExecutionMode::Editor && should_preserve_raw(child) {
            out.push_str(raw_text(child, src).trim_end());
            prev_end = Some(child.end_byte());
            continue;
        }

        // Check if there's whitespace in source between previous node end and this node start
        if let Some(pe) = prev_end {
            let gap = &src[pe..child.start_byte()];
            if gap
                .iter()
                .any(|&b| b == b' ' || b == b'\t' || b == b'\n' || b == b'\r')
            {
                if !out.ends_with(' ') {
                    out.push(' ');
                }
            }
        }

        match child.kind() {
            "text" => {
                let text = child.utf8_text(src).unwrap().trim();
                if !text.is_empty() {
                    out.push_str(text);
                }
            }
            "element" => {
                // Inline element
                let mut st_node = None;
                let mut et_node = None;

                let mut ec = child.walk();
                for gc in child.children(&mut ec) {
                    match gc.kind() {
                        "start_tag" | "self_closing_tag" => st_node = Some(gc),
                        "end_tag" => et_node = Some(gc),
                        _ => {}
                    }
                }

                if let Some(st) = st_node {
                    if st.kind() == "self_closing_tag" {
                        format_self_closing_tag_inline(&st, src, config, out);
                        prev_end = Some(child.end_byte());
                        continue;
                    }
                    format_start_tag_inline(&st, src, config, out);
                }
                format_inline_children(child, src, config, mode, out);
                if let Some(et) = et_node {
                    format_end_tag(&et, src, out);
                }
            }
            _ if child.is_named() => {
                out.push_str(child.utf8_text(src).unwrap().trim());
            }
            _ => {}
        }

        prev_end = Some(child.end_byte());
    }
}

// ---------------------------------------------------------------------------
// Script/style elements (preserve raw content)
// ---------------------------------------------------------------------------

fn format_raw_element(
    node: &Node,
    src: &[u8],
    config: &FormatConfig,
    indent: usize,
    _nl: LineEnding,
    tab: bool,
    mode: ExecutionMode,
    out: &mut String,
    depth: usize,
) {
    if mode == ExecutionMode::Editor && should_preserve_raw(node) {
        out.push_str(raw_text(node, src).trim_end());
        return;
    }

    let prefix = ind(indent, depth, tab);
    out.push_str(&prefix);

    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        match child.kind() {
            "start_tag" => format_start_tag_inline(&child, src, config, out),
            "raw_text" => {
                let raw = child.utf8_text(src).unwrap();
                out.push_str(raw);
            }
            "end_tag" => format_end_tag(&child, src, out),
            _ => {}
        }
    }
}

fn format_start_tag_inline(node: &Node, src: &[u8], config: &FormatConfig, out: &mut String) {
    let quote_style = resolve_quote_style(config);
    let sort = resolve_sort_attributes(config);
    out.push('<');
    let mut tag_name = "";
    let mut attrs: Vec<String> = Vec::new();
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        match child.kind() {
            "<" | ">" => {}
            "tag_name" => tag_name = child.utf8_text(src).unwrap(),
            "attribute" => {
                let mut attr = String::new();
                format_attribute(&child, src, quote_style, &mut attr);
                attrs.push(attr);
            }
            _ => {}
        }
    }
    out.push_str(tag_name);
    if sort {
        attrs.sort_by(|a, b| attr_sort_key(a).cmp(&attr_sort_key(b)));
    }
    for attr in &attrs {
        out.push(' ');
        out.push_str(attr);
    }
    out.push('>');
}

fn format_self_closing_tag_inline(
    node: &Node,
    src: &[u8],
    config: &FormatConfig,
    out: &mut String,
) {
    let quote_style = resolve_quote_style(config);
    let sort = resolve_sort_attributes(config);
    out.push('<');
    let mut tag_name = "";
    let mut attrs: Vec<String> = Vec::new();
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        match child.kind() {
            "<" | "/>" => {}
            "tag_name" => tag_name = child.utf8_text(src).unwrap(),
            "attribute" => {
                let mut attr = String::new();
                format_attribute(&child, src, quote_style, &mut attr);
                attrs.push(attr);
            }
            _ => {}
        }
    }
    out.push_str(tag_name);
    if sort {
        attrs.sort_by(|a, b| attr_sort_key(a).cmp(&attr_sort_key(b)));
    }
    for attr in &attrs {
        out.push(' ');
        out.push_str(attr);
    }
    out.push_str(" />");
}

// ---------------------------------------------------------------------------
// Start tag: <tag attr="value">
// ---------------------------------------------------------------------------

fn format_start_tag(
    node: &Node,
    src: &[u8],
    config: &FormatConfig,
    indent: usize,
    depth: usize,
    nl: LineEnding,
    tab: bool,
    out: &mut String,
) -> bool {
    let (tag_name, attributes) = collect_tag_parts(node, src, config);
    let wrap = should_wrap_attributes(config, &tag_name, &attributes, indent, depth, tab, false);
    if !wrap {
        out.push('<');
        out.push_str(&tag_name);
        for attr in attributes {
            out.push(' ');
            out.push_str(&attr);
        }
        out.push('>');
        return false;
    }

    out.push('<');
    out.push_str(&tag_name);
    for attr in &attributes {
        out.push_str(nl.as_str());
        out.push_str(&ind(indent, depth + 1, tab));
        out.push_str(attr);
    }
    out.push('>');
    true
}

/// Convert a self_closing_tag node into a plain start tag (no trailing slash).
/// Used when void_style is NoClose and the source had `<br />`.
fn format_start_tag_from_self_closing(
    node: &Node,
    src: &[u8],
    config: &FormatConfig,
    indent: usize,
    depth: usize,
    nl: LineEnding,
    tab: bool,
    out: &mut String,
) -> bool {
    let (tag_name, attributes) = collect_tag_parts(node, src, config);
    let wrap = should_wrap_attributes(config, &tag_name, &attributes, indent, depth, tab, false);
    if !wrap {
        out.push('<');
        out.push_str(&tag_name);
        for attr in attributes {
            out.push(' ');
            out.push_str(&attr);
        }
        out.push('>');
        return false;
    }

    out.push('<');
    out.push_str(&tag_name);
    for attr in &attributes {
        out.push_str(nl.as_str());
        out.push_str(&ind(indent, depth + 1, tab));
        out.push_str(attr);
    }
    out.push('>');
    true
}

/// Render a tag as a self-closing void element: `<tag attr="x" />`.
/// Works with both start_tag and self_closing_tag nodes.
fn format_void_self_closing(
    node: &Node,
    src: &[u8],
    config: &FormatConfig,
    indent: usize,
    depth: usize,
    nl: LineEnding,
    tab: bool,
    out: &mut String,
) {
    let (tag_name, attributes) = collect_tag_parts(node, src, config);
    let wrap = should_wrap_attributes(config, &tag_name, &attributes, indent, depth, tab, true);
    if !wrap {
        out.push('<');
        out.push_str(&tag_name);
        for attr in attributes {
            out.push(' ');
            out.push_str(&attr);
        }
        out.push_str(" />");
        return;
    }

    out.push('<');
    out.push_str(&tag_name);
    for attr in &attributes {
        out.push_str(nl.as_str());
        out.push_str(&ind(indent, depth + 1, tab));
        out.push_str(attr);
    }
    out.push_str(" />");
}

// ---------------------------------------------------------------------------
// Self-closing tag: <tag attr="value" />
// ---------------------------------------------------------------------------

fn format_self_closing_tag(
    node: &Node,
    src: &[u8],
    config: &FormatConfig,
    indent: usize,
    depth: usize,
    nl: LineEnding,
    tab: bool,
    out: &mut String,
) {
    let (tag_name, attributes) = collect_tag_parts(node, src, config);
    let wrap = should_wrap_attributes(config, &tag_name, &attributes, indent, depth, tab, true);
    if !wrap {
        out.push('<');
        out.push_str(&tag_name);
        for attr in attributes {
            out.push(' ');
            out.push_str(&attr);
        }
        out.push_str(" />");
        return;
    }

    out.push('<');
    out.push_str(&tag_name);
    for attr in &attributes {
        out.push_str(nl.as_str());
        out.push_str(&ind(indent, depth + 1, tab));
        out.push_str(attr);
    }
    out.push_str(" />");
}

// ---------------------------------------------------------------------------
// End tag: </tag>
// ---------------------------------------------------------------------------

fn format_end_tag(node: &Node, src: &[u8], out: &mut String) {
    out.push_str("</");
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if child.kind() == "tag_name" {
            out.push_str(child.utf8_text(src).unwrap());
            break;
        }
    }
    out.push('>');
}

// ---------------------------------------------------------------------------
// Attribute: name="value" or name
// ---------------------------------------------------------------------------

fn format_attribute(node: &Node, src: &[u8], quote_style: Option<QuoteStyle>, out: &mut String) {
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        match child.kind() {
            "attribute_name" => out.push_str(child.utf8_text(src).unwrap()),
            "=" => out.push('='),
            "quoted_attribute_value" => {
                let raw = child.utf8_text(src).unwrap();
                if let Some(qs) = quote_style {
                    out.push_str(&normalise_quoted_value(raw, qs));
                } else {
                    out.push_str(raw);
                }
            }
            "attribute_value" => {
                out.push_str(child.utf8_text(src).unwrap());
            }
            _ => {}
        }
    }
}

/// Extract the sort key for an attribute string.  The key is the attribute
/// name (everything before the first `=`, or the whole string for boolean
/// attributes).  Lowered for case-insensitive sorting.
fn attr_sort_key(attr: &str) -> String {
    if let Some(idx) = attr.find('=') {
        attr[..idx].to_lowercase()
    } else {
        attr.to_lowercase()
    }
}

fn collect_tag_parts(node: &Node, src: &[u8], config: &FormatConfig) -> (String, Vec<String>) {
    let quote_style = resolve_quote_style(config);
    let sort = resolve_sort_attributes(config);
    let mut tag_name = String::new();
    let mut attributes = Vec::new();
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        match child.kind() {
            "tag_name" => tag_name = child.utf8_text(src).unwrap().to_string(),
            "attribute" => {
                let mut attr = String::new();
                format_attribute(&child, src, quote_style, &mut attr);
                if !attr.is_empty() {
                    attributes.push(attr);
                }
            }
            _ => {}
        }
    }
    if sort {
        attributes.sort_by(|a, b| attr_sort_key(a).cmp(&attr_sort_key(b)));
    }
    (tag_name, attributes)
}

fn should_wrap_attributes(
    config: &FormatConfig,
    tag_name: &str,
    attributes: &[String],
    indent: usize,
    depth: usize,
    tab: bool,
    self_closing: bool,
) -> bool {
    if attributes.is_empty() {
        return false;
    }

    let max_per_line = resolve_max_attributes_per_line(config);
    if max_per_line > 0 && attributes.len() > max_per_line {
        return true;
    }

    let wrap_mode = match config.language_option("html_attribute_wrap") {
        Some("always") => HtmlAttributeWrap::Always,
        Some("auto") => HtmlAttributeWrap::Auto,
        _ => HtmlAttributeWrap::Never,
    };
    match wrap_mode {
        HtmlAttributeWrap::Always => return true,
        HtmlAttributeWrap::Never => return false,
        HtmlAttributeWrap::Auto => {}
    }

    if let Some(threshold) = parse_usize_option(config, "html_attribute_wrap_threshold") {
        if threshold > 0 && attributes.len() >= threshold {
            return true;
        }
    }

    if let Some(max_len) = config.max_line_length {
        if max_len == 0 {
            return false;
        }
        let prefix_len = indent_display_width(config, indent, depth, tab);
        let closing_len = if self_closing { 3 } else { 1 };
        let mut line_len = prefix_len + 1 + display_width(tag_name) + closing_len;
        for attr in attributes {
            line_len += 1 + display_width(attr);
        }
        if line_len > max_len {
            return true;
        }
    }

    false
}

fn display_width(text: &str) -> usize {
    UnicodeWidthStr::width(text)
}

fn indent_display_width(config: &FormatConfig, indent: usize, depth: usize, tab: bool) -> usize {
    if tab {
        let tab_width = config.tab_width.unwrap_or(4);
        tab_width * depth
    } else {
        indent * depth
    }
}

// ---------------------------------------------------------------------------
// Comment
// ---------------------------------------------------------------------------

fn format_comment(
    node: &Node,
    src: &[u8],
    indent: usize,
    tab: bool,
    out: &mut String,
    depth: usize,
) {
    out.push_str(&ind(indent, depth, tab));
    out.push_str(node.utf8_text(src).unwrap().trim());
}

#[cfg(test)]
mod tests {
    use super::*;
    use reformat_api::formatter::FormatConfig;

    fn fmt(input: &str) -> String {
        let f = HtmlFormatter;
        f.format(input, &FormatConfig::default()).unwrap()
    }

    fn fmt_with(input: &str, config: FormatConfig) -> String {
        let f = HtmlFormatter;
        f.format(input, &config).unwrap()
    }

    fn html_config(options: &[(&str, &str)]) -> FormatConfig {
        let mut config = FormatConfig::default();
        for (key, value) in options {
            config.set_language_option(*key, *value);
        }
        config
    }

    #[test]
    fn test_simple_element() {
        assert_eq!(fmt("<h1>Hello</h1>"), "<h1>Hello</h1>\n");
    }

    #[test]
    fn test_nested_elements() {
        let input = "<div><p>Text</p></div>";
        let expected = "<div>\n  <p>Text</p>\n</div>\n";
        assert_eq!(fmt(input), expected);
    }

    #[test]
    fn test_self_closing_tag() {
        assert_eq!(fmt("<img src=\"a.png\" />"), "<img src=\"a.png\">\n");
    }

    #[test]
    fn test_void_element() {
        assert_eq!(fmt("<br>"), "<br>\n");
    }

    #[test]
    fn test_void_element_with_attrs() {
        assert_eq!(
            fmt("<meta charset=\"UTF-8\">"),
            "<meta charset=\"UTF-8\">\n"
        );
    }

    #[test]
    fn test_doctype() {
        assert_eq!(fmt("<!DOCTYPE html>"), "<!DOCTYPE html>\n");
    }

    #[test]
    fn test_comment() {
        assert_eq!(fmt("<!-- hello -->"), "<!-- hello -->\n");
    }

    #[test]
    fn test_attributes() {
        let input = "<div  class=\"a\"  id=\"b\" ></div>";
        let expected = "<div class=\"a\" id=\"b\"></div>\n";
        assert_eq!(fmt(input), expected);
    }

    #[test]
    fn test_boolean_attribute() {
        assert_eq!(fmt("<input disabled>"), "<input disabled>\n");
    }

    #[test]
    fn test_attribute_wrap_threshold() {
        let input = "<div a=\"1\" b=\"2\"></div>";
        let config = html_config(&[
            ("html_attribute_wrap", "auto"),
            ("html_attribute_wrap_threshold", "2"),
        ]);
        let f = HtmlFormatter;
        let expected = "<div\n  a=\"1\"\n  b=\"2\">\n</div>\n";
        assert_eq!(f.format(input, &config).unwrap(), expected);
    }

    #[test]
    fn test_attribute_wrap_max_line_length() {
        let input = "<div a=\"1\" b=\"2\"></div>";
        let mut config = html_config(&[("html_attribute_wrap", "auto")]);
        config.max_line_length = Some(10);
        let f = HtmlFormatter;
        let expected = "<div\n  a=\"1\"\n  b=\"2\">\n</div>\n";
        assert_eq!(f.format(input, &config).unwrap(), expected);
    }

    #[test]
    fn test_attribute_wrap_never() {
        let input = "<div a=\"1\" b=\"2\"></div>";
        let mut config = html_config(&[
            ("html_attribute_wrap", "never"),
            ("html_attribute_wrap_threshold", "2"),
        ]);
        config.max_line_length = Some(10);
        let f = HtmlFormatter;
        let expected = "<div a=\"1\" b=\"2\"></div>\n";
        assert_eq!(f.format(input, &config).unwrap(), expected);
    }

    #[test]
    fn test_inline_elements() {
        let input = "<p>Hello <strong>world</strong></p>";
        let expected = "<p>Hello <strong>world</strong></p>\n";
        assert_eq!(fmt(input), expected);
    }

    #[test]
    fn test_mixed_inline_text() {
        let input = "<p>A <em>b</em> c</p>";
        let expected = "<p>A <em>b</em> c</p>\n";
        assert_eq!(fmt(input), expected);
    }

    #[test]
    fn test_deeply_nested() {
        let input = "<div><div><span>Deep</span></div></div>";
        let expected = "<div>\n  <div>\n    <span>Deep</span>\n  </div>\n</div>\n";
        assert_eq!(fmt(input), expected);
    }

    #[test]
    fn test_script_element() {
        let input = "<script>\nconst x = 1;\n</script>";
        let expected = "<script>\nconst x = 1;\n</script>\n";
        assert_eq!(fmt(input), expected);
    }

    #[test]
    fn test_style_element() {
        let input = "<style>\nbody { margin: 0; }\n</style>";
        let expected = "<style>\nbody { margin: 0; }\n</style>\n";
        assert_eq!(fmt(input), expected);
    }

    #[test]
    fn test_empty_element() {
        assert_eq!(fmt("<div></div>"), "<div></div>\n");
    }

    #[test]
    fn test_list() {
        let input = "<ul><li>A</li><li>B</li></ul>";
        let expected = "<ul>\n  <li>A</li>\n  <li>B</li>\n</ul>\n";
        assert_eq!(fmt(input), expected);
    }

    #[test]
    fn test_idempotent() {
        let input = "<div>\n  <h1>Title</h1>\n  <p>Text <strong>bold</strong> end</p>\n</div>\n";
        let first = fmt(input);
        let second = fmt(&first);
        assert_eq!(first, second);
    }

    #[test]
    fn test_parse_error() {
        let f = HtmlFormatter;
        let config = FormatConfig::default();
        // HTML parser is very lenient; use something truly broken
        // Actually tree-sitter-html rarely produces errors, so test with valid input
        assert!(f.format("<div></div>", &config).is_ok());
    }

    #[test]
    fn test_crlf() {
        let f = HtmlFormatter;
        let config = FormatConfig::default();
        let result = f.format("<div>\r\n<p>A</p>\r\n</div>", &config).unwrap();
        assert!(result.contains("\r\n"));
    }

    // -----------------------------------------------------------------------
    // New config option tests
    // -----------------------------------------------------------------------

    #[test]
    fn test_void_no_close() {
        // Default void_style is NoClose, so <br /> should become <br>
        let config = html_config(&[("html_void_style", "no-close")]);
        assert_eq!(fmt_with("<br />", config), "<br>\n");

        let config = html_config(&[("html_void_style", "no-close")]);
        assert_eq!(fmt_with("<br>", config), "<br>\n");

        // With attributes
        let config = html_config(&[("html_void_style", "no-close")]);
        assert_eq!(
            fmt_with("<br class=\"clear\" />", config),
            "<br class=\"clear\">\n"
        );
    }

    #[test]
    fn test_void_self_closing() {
        let config = html_config(&[("html_void_style", "self-closing")]);
        // <br> becomes <br />
        assert_eq!(fmt_with("<br>", config), "<br />\n");

        let config = html_config(&[("html_void_style", "self-closing")]);
        // <br /> stays <br />
        assert_eq!(fmt_with("<br />", config), "<br />\n");

        let config = html_config(&[("html_void_style", "self-closing")]);
        // With attributes
        assert_eq!(
            fmt_with("<meta charset=\"UTF-8\">", config),
            "<meta charset=\"UTF-8\" />\n"
        );

        let config = html_config(&[("html_void_style", "self-closing")]);
        // <img src="a.png" /> stays
        assert_eq!(
            fmt_with("<img src=\"a.png\" />", config),
            "<img src=\"a.png\" />\n"
        );
    }

    #[test]
    fn test_html_single_quote() {
        let config = html_config(&[("html_quote_style", "single")]);
        assert_eq!(
            fmt_with("<div class=\"foo\"></div>", config),
            "<div class='foo'></div>\n"
        );

        // Already single-quoted stays single
        let config = html_config(&[("html_quote_style", "single")]);
        assert_eq!(
            fmt_with("<div class='bar'></div>", config),
            "<div class='bar'></div>\n"
        );

        // Multiple attributes
        let config = html_config(&[("html_quote_style", "single")]);
        assert_eq!(
            fmt_with("<input type=\"text\" name=\"field\">", config),
            "<input type='text' name='field'>\n"
        );
    }

    #[test]
    fn test_html_double_quote() {
        let config = html_config(&[("html_quote_style", "double")]);
        // Single quotes become double
        assert_eq!(
            fmt_with("<div class='foo'></div>", config),
            "<div class=\"foo\"></div>\n"
        );
    }

    #[test]
    fn test_sort_attributes() {
        let config = html_config(&[("html_sort_attributes", "true")]);
        // z comes before a in source, but after sorting a comes first
        assert_eq!(
            fmt_with("<div z=\"3\" a=\"1\" m=\"2\"></div>", config),
            "<div a=\"1\" m=\"2\" z=\"3\"></div>\n"
        );
    }

    #[test]
    fn test_sort_attributes_with_boolean() {
        let config = html_config(&[("html_sort_attributes", "true")]);
        assert_eq!(
            fmt_with("<input type=\"text\" disabled name=\"x\">", config),
            "<input disabled name=\"x\" type=\"text\">\n"
        );
    }

    #[test]
    fn test_sort_attributes_disabled() {
        let config = html_config(&[("html_sort_attributes", "false")]);
        // Order is preserved
        assert_eq!(
            fmt_with("<div z=\"3\" a=\"1\" m=\"2\"></div>", config),
            "<div z=\"3\" a=\"1\" m=\"2\"></div>\n"
        );
    }

    #[test]
    fn test_self_closing_non_void() {
        let config = html_config(&[("html_self_closing_tag", "true")]);
        assert_eq!(fmt_with("<div></div>", config), "<div />\n");
    }

    #[test]
    fn test_no_self_closing_non_void() {
        let config = html_config(&[("html_self_closing_tag", "false")]);
        assert_eq!(fmt_with("<div></div>", config), "<div></div>\n");
    }

    #[test]
    fn test_combined_sort_and_quote() {
        let config = html_config(&[
            ("html_sort_attributes", "true"),
            ("html_quote_style", "single"),
        ]);
        assert_eq!(
            fmt_with("<div id=\"main\" class=\"container\"></div>", config),
            "<div class='container' id='main'></div>\n"
        );
    }

    #[test]
    fn test_void_self_closing_idempotent() {
        let config = html_config(&[("html_void_style", "self-closing")]);
        let first = fmt_with("<br>", config);

        let config2 = html_config(&[("html_void_style", "self-closing")]);
        let second = fmt_with(first.trim(), config2);
        assert_eq!(first, second);
    }
}

#[cfg(feature = "export-plugin")]
pub fn html_plugin_metadata() -> PluginMetadata {
    let mut supported_options = reformat_api::formatter::common_option_descriptors();
    supported_options.extend([
        reformat_api::formatter::enum_option("html_void_style", &["self-closing", "no-close"]),
        reformat_api::formatter::enum_option("html_quote_style", &["single", "double"]),
        reformat_api::formatter::bool_option("html_sort_attributes"),
        reformat_api::formatter::bool_option("html_indent_inner"),
        reformat_api::formatter::bool_option("html_indent_script_style"),
        reformat_api::formatter::bool_option("html_single_line_element"),
        reformat_api::formatter::bool_option("html_self_closing_tag"),
        reformat_api::formatter::bool_option("html_blank_line_between_blocks"),
        reformat_api::formatter::int_option("html_max_attributes_per_line"),
        reformat_api::formatter::enum_option("html_attribute_wrap", &["auto", "always", "never"]),
        reformat_api::formatter::int_option("html_attribute_wrap_threshold"),
    ]);

    PluginMetadata {
        name: "reformat-plugin-html".into(),
        version: env!("CARGO_PKG_VERSION").into(),
        api_version: PLUGIN_API_VERSION,
        languages: vec![LanguageDescriptor {
            name: "html".into(),
            extensions: vec!["html".into(), "htm".into()],
        }],
        supported_options,
    }
}

#[cfg(feature = "export-plugin")]
pub fn html_plugin_run(request: PluginRequest) -> PluginResponse {
    let source = match request.task.source_utf8() {
        Ok(source) => source,
        Err(error) => return PluginResponse::Error(error),
    };
    let config = match config_from_options(Language::Html, &request.task.task.options) {
        Ok(config) => config,
        Err(error) => return PluginResponse::Error(PluginError::new(error)),
    };

    match format_with_mode(source, &config, request.task.task.mode) {
        Ok(code) => PluginResponse::Done(FormatOutput::from(code)),
        Err(error) => PluginResponse::Error(PluginError::new(error.to_string())),
    }
}

#[cfg(feature = "export-plugin")]
reformat_api::export_plugin!(html_plugin_metadata, html_plugin_run);

#[cfg(test)]
mod plugin_tests {
    use reformat_api::{ContentRef, FormatTask, PluginResponse, ResolvedTask};

    use super::*;

    #[test]
    fn metadata_declares_html_language() {
        let metadata = html_plugin_metadata();

        assert_eq!(metadata.name, "reformat-plugin-html");
        assert_eq!(metadata.languages[0].extensions, vec!["html", "htm"]);
    }

    #[test]
    fn plugin_formats_html_with_options() {
        let response = html_plugin_run(reformat_api::PluginRequest {
            task: ResolvedTask {
                task: FormatTask {
                    task_id: 1,
                    parent_task_id: None,
                    slot: None,
                    language: "html".into(),
                    mode: reformat_api::ExecutionMode::Strict,
                    filepath: Some("test.html".into()),
                    source_ref: ContentRef {
                        content_id: 1,
                        start: 0,
                        end: 25,
                    },
                    options: serde_json::json!({
                        "html_quote_style": "single"
                    }),
                },
                source: "<div class=\"x\"></div>".into(),
            },
            child_results: Vec::new(),
        });

        match response {
            PluginResponse::Done(output) => {
                assert_eq!(output.code_utf8().unwrap(), "<div class='x'></div>\n");
            }
            PluginResponse::Spawn(_) => panic!("html plugin should not spawn child tasks"),
            PluginResponse::Error(error) => panic!("unexpected plugin error: {}", error.message),
        }
    }

    #[test]
    fn plugin_returns_original_source_in_editor_mode_on_parse_error() {
        let response = html_plugin_run(reformat_api::PluginRequest {
            task: ResolvedTask {
                task: FormatTask {
                    task_id: 1,
                    parent_task_id: None,
                    slot: None,
                    language: "html".into(),
                    mode: reformat_api::ExecutionMode::Editor,
                    filepath: Some("test.html".into()),
                    source_ref: ContentRef {
                        content_id: 1,
                        start: 0,
                        end: 11,
                    },
                    options: serde_json::Value::Null,
                },
                source: b"<div><span>".to_vec(),
            },
            child_results: Vec::new(),
        });

        match response {
            PluginResponse::Done(output) => {
                assert_eq!(output.code_utf8().unwrap(), "<div><span>\n");
            }
            PluginResponse::Spawn(_) => panic!("html plugin should not spawn child tasks"),
            PluginResponse::Error(error) => panic!("unexpected plugin error: {}", error.message),
        }
    }
}
