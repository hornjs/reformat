use anyhow::{Result, anyhow};
use tree_sitter::{Node, Parser};

use reformat_api::formatter::config_from_options;
use reformat_api::formatter::{FormatConfig, Formatter, IndentStyle, Language, LineEnding};
use reformat_api::{
    ExecutionMode, FormatOutput, LanguageDescriptor, PLUGIN_API_VERSION, PluginError,
    PluginMetadata,
    PluginRequest, PluginResponse,
};

pub struct YamlFormatter;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum YamlQuoteStyle {
    Preserve,
    Single,
    Double,
    Plain,
}

// ---------------------------------------------------------------------------
// YamlCtx — bundles all resolved YAML config for easy threading
// ---------------------------------------------------------------------------

pub struct YamlCtx {
    pub indent: usize,
    pub nl: LineEnding,
    pub tab: bool,
    pub mode: ExecutionMode,
    pub quote_style: Option<YamlQuoteStyle>,
    pub bracket_spacing: bool,
    pub trailing_comma: bool,
    pub sort_keys: bool,
    pub flow_sequence: bool,
    pub flow_mapping: bool,
    pub document_start: bool,
    pub document_end: bool,
}

impl YamlCtx {
    pub fn from_config(config: &FormatConfig, source: &[u8], mode: ExecutionMode) -> Self {
        Self {
            indent: resolve_indent(config),
            nl: resolve_line_ending(config, source),
            tab: config.indent_style == Some(IndentStyle::Tab),
            mode,
            quote_style: match config.language_option("yaml_quote_style") {
                Some("single") => Some(YamlQuoteStyle::Single),
                Some("double") => Some(YamlQuoteStyle::Double),
                Some("plain") => Some(YamlQuoteStyle::Plain),
                Some("preserve") => Some(YamlQuoteStyle::Preserve),
                _ => None,
            },
            bracket_spacing: parse_bool_option(config, "yaml_bracket_spacing").unwrap_or(false),
            trailing_comma: parse_bool_option(config, "yaml_trailing_comma").unwrap_or(false),
            sort_keys: parse_bool_option(config, "yaml_sort_keys").unwrap_or(false),
            flow_sequence: parse_bool_option(config, "yaml_flow_sequence").unwrap_or(false),
            flow_mapping: parse_bool_option(config, "yaml_flow_mapping").unwrap_or(false),
            document_start: parse_bool_option(config, "yaml_document_start").unwrap_or(false),
            document_end: parse_bool_option(config, "yaml_document_end").unwrap_or(false),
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

fn resolve_indent(config: &FormatConfig) -> usize {
    config.indent_size.unwrap_or(2)
}

fn resolve_line_ending(config: &FormatConfig, source: &[u8]) -> LineEnding {
    config
        .line_ending
        .or_else(|| detect_line_ending(source))
        .unwrap_or(LineEnding::Lf)
}

impl Formatter for YamlFormatter {
    fn format(&self, source: &str, config: &FormatConfig) -> Result<String> {
        format_with_mode(source, config, ExecutionMode::Strict)
    }
}

fn format_with_mode(source: &str, config: &FormatConfig, mode: ExecutionMode) -> Result<String> {
        let mut parser = Parser::new();
        parser.set_language(&tree_sitter_yaml::LANGUAGE.into())?;
        let tree = parser
            .parse(source, None)
            .ok_or_else(|| anyhow!("Failed to parse YAML"))?;
        let root = tree.root_node();

        if root.has_error() && mode == ExecutionMode::Strict {
            return Err(anyhow!("YAML contains syntax errors"));
        }

        let ctx = YamlCtx::from_config(config, source.as_bytes(), mode);

    let mut output = String::with_capacity(source.len());
    format_stream(&root, source.as_bytes(), &ctx, &mut output);
    if mode == ExecutionMode::Editor && root.has_error() && output.trim().is_empty() {
        output = source.to_string();
    }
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

fn should_preserve_raw(node: &Node, ctx: &YamlCtx) -> bool {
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
// Stream (root)
// ---------------------------------------------------------------------------

fn format_stream(node: &Node, src: &[u8], ctx: &YamlCtx, out: &mut String) {
    for i in 0..node.child_count() {
        let child = node.child(i as u32).unwrap();
        if child.is_extra() && child.kind() == "comment" {
            out.push_str(child.utf8_text(src).unwrap().trim());
            out.push_str(ctx.nl.as_str());
        } else if child.kind() == "document" {
            if should_preserve_raw(&child, ctx) {
                push_raw_node(&child, src, out);
                if !out.ends_with(ctx.nl.as_str()) {
                    out.push_str(ctx.nl.as_str());
                }
                continue;
            }
            format_document(&child, src, ctx, out);
        }
    }
}

// ---------------------------------------------------------------------------
// Document
// ---------------------------------------------------------------------------

fn format_document(node: &Node, src: &[u8], ctx: &YamlCtx, out: &mut String) {
    if should_preserve_raw(node, ctx) {
        push_raw_node(node, src, out);
        return;
    }

    // Check if the original document already starts with "---"
    let has_doc_start_marker = (0..node.child_count()).any(|i| {
        let c = node.child(i as u32).unwrap();
        c.kind() == "---"
    });

    // If yaml_document_start is enabled and no marker exists, insert one
    if ctx.document_start && !has_doc_start_marker {
        out.push_str("---");
        out.push_str(ctx.nl.as_str());
    }

    let mut has_content = false;

    for i in 0..node.child_count() {
        let child = node.child(i as u32).unwrap();
        if child.is_extra() && child.kind() == "comment" {
            out.push_str(child.utf8_text(src).unwrap().trim());
            out.push_str(ctx.nl.as_str());
        } else if child.kind() == "---" {
            // Document start marker already in source
            out.push_str("---");
            out.push_str(ctx.nl.as_str());
        } else if child.kind() == "..." {
            // Document end marker already in source
            // Will be handled below
        } else if child.kind() == "block_node" {
            format_block_node(&child, src, ctx, out, 0);
            has_content = true;
        }
    }

    // Check if the original has a "..." end marker
    let has_doc_end_marker = (0..node.child_count()).any(|i| {
        let c = node.child(i as u32).unwrap();
        c.kind() == "..."
    });

    if has_doc_end_marker {
        out.push_str("...");
        out.push_str(ctx.nl.as_str());
    } else if ctx.document_end && has_content {
        out.push_str("...");
        out.push_str(ctx.nl.as_str());
    }
}

// ---------------------------------------------------------------------------
// Block node — dispatches to block_mapping or block_sequence
// ---------------------------------------------------------------------------

fn format_block_node(node: &Node, src: &[u8], ctx: &YamlCtx, out: &mut String, depth: usize) {
    if should_preserve_raw(node, ctx) {
        out.push_str(&ind(ctx.indent, depth, ctx.tab));
        out.push_str(node.utf8_text(src).unwrap().trim());
        out.push_str(ctx.nl.as_str());
        return;
    }

    for i in 0..node.child_count() {
        let child = node.child(i as u32).unwrap();
        if child.is_extra() && child.kind() == "comment" {
            out.push_str(&ind(ctx.indent, depth, ctx.tab));
            out.push_str(child.utf8_text(src).unwrap().trim());
            out.push_str(ctx.nl.as_str());
        } else if child.kind() == "anchor" {
            // Anchor appears before the actual value in a block_node
            // It will be handled by the parent pair formatter
        } else {
            match child.kind() {
                "block_mapping" => format_block_mapping(&child, src, ctx, out, depth),
                "block_sequence" => format_block_sequence(&child, src, ctx, out, depth),
                "block_scalar" => {
                    out.push_str(child.utf8_text(src).unwrap());
                    out.push_str(ctx.nl.as_str());
                }
                _ => {}
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Block mapping (with optional key sorting)
// ---------------------------------------------------------------------------

fn format_block_mapping(node: &Node, src: &[u8], ctx: &YamlCtx, out: &mut String, depth: usize) {
    if ctx.sort_keys {
        format_block_mapping_sorted(node, src, ctx, out, depth);
    } else {
        format_block_mapping_unsorted(node, src, ctx, out, depth);
    }
}

fn format_block_mapping_unsorted(
    node: &Node,
    src: &[u8],
    ctx: &YamlCtx,
    out: &mut String,
    depth: usize,
) {
    for i in 0..node.child_count() {
        let child = node.child(i as u32).unwrap();
        if child.is_extra() && child.kind() == "comment" {
            out.push_str(&ind(ctx.indent, depth, ctx.tab));
            out.push_str(child.utf8_text(src).unwrap().trim());
            out.push_str(ctx.nl.as_str());
        } else if child.kind() == "block_mapping_pair" {
            format_block_mapping_pair(&child, src, ctx, out, depth);
        }
    }
}

/// Collect block_mapping_pair children, sort by key text, then format.
fn format_block_mapping_sorted(
    node: &Node,
    src: &[u8],
    ctx: &YamlCtx,
    out: &mut String,
    depth: usize,
) {
    // Collect all children categorised
    struct Entry<'a> {
        key_text: String,
        node: Node<'a>,
    }

    let mut pairs: Vec<Entry> = Vec::new();
    let mut leading_comments: Vec<Node> = Vec::new();

    for i in 0..node.child_count() {
        let child = node.child(i as u32).unwrap();
        if child.is_extra() && child.kind() == "comment" {
            // Comments before the first pair go first; otherwise attach to next pair
            leading_comments.push(child);
        } else if child.kind() == "block_mapping_pair" {
            let key_text = child
                .child_by_field_name("key")
                .map(|k| k.utf8_text(src).unwrap_or("").trim().to_string())
                .unwrap_or_default();
            // Emit any queued comments first (they stay above whatever pair follows)
            for comment in leading_comments.drain(..) {
                out.push_str(&ind(ctx.indent, depth, ctx.tab));
                out.push_str(comment.utf8_text(src).unwrap().trim());
                out.push_str(ctx.nl.as_str());
            }
            pairs.push(Entry {
                key_text,
                node: child,
            });
        }
    }

    // Flush any trailing comments
    for comment in leading_comments.drain(..) {
        out.push_str(&ind(ctx.indent, depth, ctx.tab));
        out.push_str(comment.utf8_text(src).unwrap().trim());
        out.push_str(ctx.nl.as_str());
    }

    pairs.sort_by(|a, b| a.key_text.cmp(&b.key_text));

    for entry in &pairs {
        format_block_mapping_pair(&entry.node, src, ctx, out, depth);
    }
}

// ---------------------------------------------------------------------------
// Block mapping pair: key: value
// ---------------------------------------------------------------------------

fn format_block_mapping_pair(
    node: &Node,
    src: &[u8],
    ctx: &YamlCtx,
    out: &mut String,
    depth: usize,
) {
    let prefix = ind(ctx.indent, depth, ctx.tab);
    out.push_str(&prefix);

    // Key
    if let Some(key) = node.child_by_field_name("key") {
        format_flow_node(&key, src, ctx, out);
    }
    out.push(':');

    // Value
    if let Some(value) = node.child_by_field_name("value") {
        match value.kind() {
            "block_node" => {
                format_block_node_value(&value, src, ctx, out, depth);
            }
            "flow_node" => {
                out.push(' ');
                format_flow_node(&value, src, ctx, out);
                // Check for inline comment after the value
                format_trailing_comment(node, src, out);
                out.push_str(ctx.nl.as_str());
            }
            _ => {
                out.push(' ');
                out.push_str(value.utf8_text(src).unwrap().trim());
                format_trailing_comment(node, src, out);
                out.push_str(ctx.nl.as_str());
            }
        }
    } else {
        // Empty value: `key:`
        format_trailing_comment(node, src, out);
        out.push_str(ctx.nl.as_str());
    }
}

fn has_child_anchor(node: &Node) -> bool {
    for i in 0..node.child_count() {
        if let Some(child) = node.child(i as u32) {
            if child.kind() == "anchor" {
                return true;
            }
        }
    }
    false
}

fn format_trailing_comment(node: &Node, src: &[u8], out: &mut String) {
    for i in 0..node.child_count() {
        let child = node.child(i as u32).unwrap();
        if child.is_extra() && child.kind() == "comment" {
            out.push_str("  ");
            out.push_str(child.utf8_text(src).unwrap().trim());
        }
    }
}

/// Format a block_node that is the value of a mapping pair.
/// Handles block_scalar on same line, anchor before nested structures, etc.
fn format_block_node_value(
    value: &Node,
    src: &[u8],
    ctx: &YamlCtx,
    out: &mut String,
    depth: usize,
) {
    // Check if block_node contains a block_scalar — output on same line
    let has_block_scalar = (0..value.child_count())
        .any(|j| value.child(j as u32).map_or(false, |c| c.kind() == "block_scalar"));

    if has_block_scalar {
        out.push(' ');
        for j in 0..value.child_count() {
            let vc = value.child(j as u32).unwrap();
            if vc.kind() == "block_scalar" {
                out.push_str(vc.utf8_text(src).unwrap());
                if !out.ends_with(ctx.nl.as_str()) {
                    out.push_str(ctx.nl.as_str());
                }
            } else if vc.kind() == "anchor" {
                out.push_str(vc.utf8_text(src).unwrap());
                out.push(' ');
            }
        }
        return;
    }

    // Check for anchor
    let has_anchor = has_child_anchor(value);
    if has_anchor {
        out.push(' ');
        for j in 0..value.child_count() {
            let vc = value.child(j as u32).unwrap();
            if vc.kind() == "anchor" {
                out.push_str(vc.utf8_text(src).unwrap());
                break;
            }
        }
    }
    out.push_str(ctx.nl.as_str());

    // Format nested structures
    for j in 0..value.child_count() {
        let vc = value.child(j as u32).unwrap();
        if vc.is_extra() && vc.kind() == "comment" {
            out.push_str(&ind(ctx.indent, depth + 1, ctx.tab));
            out.push_str(vc.utf8_text(src).unwrap().trim());
            out.push_str(ctx.nl.as_str());
        } else if vc.kind() == "anchor" {
            // Already handled above
        } else {
            match vc.kind() {
                "block_mapping" => format_block_mapping(&vc, src, ctx, out, depth + 1),
                "block_sequence" => format_block_sequence(&vc, src, ctx, out, depth + 1),
                _ => {}
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Block sequence
// ---------------------------------------------------------------------------

fn format_block_sequence(node: &Node, src: &[u8], ctx: &YamlCtx, out: &mut String, depth: usize) {
    for i in 0..node.child_count() {
        let child = node.child(i as u32).unwrap();
        if child.is_extra() && child.kind() == "comment" {
            out.push_str(&ind(ctx.indent, depth, ctx.tab));
            out.push_str(child.utf8_text(src).unwrap().trim());
            out.push_str(ctx.nl.as_str());
        } else if child.kind() == "block_sequence_item" {
            format_block_sequence_item(&child, src, ctx, out, depth);
        }
    }
}

fn format_block_sequence_item(
    node: &Node,
    src: &[u8],
    ctx: &YamlCtx,
    out: &mut String,
    depth: usize,
) {
    let prefix = ind(ctx.indent, depth, ctx.tab);

    // child(0) = "-", child(1) = value (flow_node or block_node)
    // field_name "value" doesn't work for block_sequence_item in this grammar
    let value = first_named_non_extra(node);
    if let Some(value) = value {
        match value.kind() {
            "flow_node" => {
                out.push_str(&prefix);
                out.push_str("- ");
                format_flow_node(&value, src, ctx, out);
                out.push_str(ctx.nl.as_str());
            }
            "block_node" => {
                let inner = first_named_non_extra(&value);
                match inner.as_ref().map(|n| n.kind()) {
                    Some("block_mapping") => {
                        let mapping = inner.unwrap();
                        let mut first = true;
                        for j in 0..mapping.child_count() {
                            let mc = mapping.child(j as u32).unwrap();
                            if mc.is_extra() && mc.kind() == "comment" {
                                out.push_str(&ind(ctx.indent, depth + 1, ctx.tab));
                                out.push_str(mc.utf8_text(src).unwrap().trim());
                                out.push_str(ctx.nl.as_str());
                            } else if mc.kind() == "block_mapping_pair" {
                                if first {
                                    out.push_str(&prefix);
                                    out.push_str("- ");
                                    format_block_mapping_pair_inline(&mc, src, ctx, out, depth);
                                    first = false;
                                } else {
                                    format_block_mapping_pair(&mc, src, ctx, out, depth + 1);
                                }
                            }
                        }
                    }
                    Some("block_sequence") => {
                        out.push_str(&prefix);
                        out.push_str("-");
                        out.push_str(ctx.nl.as_str());
                        format_block_sequence(&inner.unwrap(), src, ctx, out, depth + 1);
                    }
                    _ => {
                        out.push_str(&prefix);
                        out.push_str("- ");
                        out.push_str(value.utf8_text(src).unwrap().trim());
                        out.push_str(ctx.nl.as_str());
                    }
                }
            }
            _ => {
                out.push_str(&prefix);
                out.push_str("- ");
                out.push_str(value.utf8_text(src).unwrap().trim());
                out.push_str(ctx.nl.as_str());
            }
        }
    } else {
        out.push_str(&prefix);
        out.push_str("-");
        out.push_str(ctx.nl.as_str());
    }
}

/// Like format_block_mapping_pair but without adding the indent prefix
/// (used for the first pair in a sequence item: `- key: value`)
fn format_block_mapping_pair_inline(
    node: &Node,
    src: &[u8],
    ctx: &YamlCtx,
    out: &mut String,
    depth: usize,
) {
    // Key
    if let Some(key) = node.child_by_field_name("key") {
        format_flow_node(&key, src, ctx, out);
    }
    out.push(':');

    // Value
    if let Some(value) = node.child_by_field_name("value") {
        match value.kind() {
            "block_node" => {
                format_block_node_value(&value, src, ctx, out, depth + 1);
            }
            "flow_node" => {
                out.push(' ');
                format_flow_node(&value, src, ctx, out);
                format_trailing_comment(node, src, out);
                out.push_str(ctx.nl.as_str());
            }
            _ => {
                out.push(' ');
                out.push_str(value.utf8_text(src).unwrap().trim());
                format_trailing_comment(node, src, out);
                out.push_str(ctx.nl.as_str());
            }
        }
    } else {
        format_trailing_comment(node, src, out);
        out.push_str(ctx.nl.as_str());
    }
}

fn first_named_non_extra<'a>(node: &'a Node<'a>) -> Option<Node<'a>> {
    for i in 0..node.child_count() {
        let child = node.child(i as u32).unwrap();
        if child.is_named() && !child.is_extra() {
            return Some(child);
        }
    }
    None
}

// ---------------------------------------------------------------------------
// Quote style normalisation helper
// ---------------------------------------------------------------------------

/// Given a scalar node kind and its text, return the text potentially re-quoted
/// according to the configured yaml_quote_style.
fn normalise_quotes(kind: &str, text: &str, ctx: &YamlCtx) -> String {
    let style = match ctx.quote_style {
        None | Some(YamlQuoteStyle::Preserve) => return text.to_string(),
        Some(s) => s,
    };

    match style {
        YamlQuoteStyle::Preserve => text.to_string(),
        YamlQuoteStyle::Double => {
            match kind {
                "single_quote_scalar" => {
                    // 'content' -> "content"
                    let inner = &text[1..text.len() - 1];
                    // Escape any unescaped double quotes in the inner content
                    let escaped = inner.replace('"', "\\\"");
                    format!("\"{}\"", escaped)
                }
                // Don't convert plain scalars — they may be keys or intentionally unquoted
                _ => text.to_string(),
            }
        }
        YamlQuoteStyle::Single => {
            match kind {
                "double_quote_scalar" => {
                    let inner = &text[1..text.len() - 1];
                    // Unescape \" and escape any single quotes
                    let unescaped = inner.replace("\\\"", "\"");
                    let escaped = unescaped.replace('\'', "''");
                    format!("'{}'", escaped)
                }
                // Don't convert plain scalars — they may be keys or intentionally unquoted
                _ => text.to_string(),
            }
        }
        YamlQuoteStyle::Plain => match kind {
            "double_quote_scalar" | "single_quote_scalar" => {
                let inner = &text[1..text.len() - 1];
                inner.to_string()
            }
            _ => text.to_string(),
        },
    }
}

// ---------------------------------------------------------------------------
// Flow node — inline values
// ---------------------------------------------------------------------------

fn format_flow_node(node: &Node, src: &[u8], ctx: &YamlCtx, out: &mut String) {
    // flow_node wraps the actual value
    for i in 0..node.child_count() {
        let child = node.child(i as u32).unwrap();
        if child.is_extra() {
            continue;
        }
        match child.kind() {
            "flow_sequence" => format_flow_sequence(&child, src, ctx, out),
            "flow_mapping" => format_flow_mapping(&child, src, ctx, out),
            "plain_scalar" | "double_quote_scalar" | "single_quote_scalar" => {
                let raw = child.utf8_text(src).unwrap().trim();
                let normalised = normalise_quotes(child.kind(), raw, ctx);
                out.push_str(&normalised);
            }
            "alias" => {
                out.push_str(child.utf8_text(src).unwrap().trim());
            }
            "tag" => {
                out.push_str(child.utf8_text(src).unwrap().trim());
                out.push(' ');
            }
            _ => {
                out.push_str(child.utf8_text(src).unwrap().trim());
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Flow sequence: [a, b, c]
// ---------------------------------------------------------------------------

fn format_flow_sequence(node: &Node, src: &[u8], ctx: &YamlCtx, out: &mut String) {
    out.push('[');

    // Collect items
    let mut items: Vec<String> = Vec::new();
    for i in 0..node.child_count() {
        let child = node.child(i as u32).unwrap();
        if child.is_extra() {
            continue;
        }
        match child.kind() {
            "[" | "]" | "," => {}
            "flow_node" | "flow_pair" => {
                let mut item = String::new();
                format_flow_node(&child, src, ctx, &mut item);
                items.push(item);
            }
            _ => {
                if child.is_named() {
                    items.push(child.utf8_text(src).unwrap().trim().to_string());
                }
            }
        }
    }

    if ctx.bracket_spacing && !items.is_empty() {
        out.push(' ');
    }

    for (idx, item) in items.iter().enumerate() {
        if idx > 0 {
            out.push_str(", ");
        }
        out.push_str(item);
    }

    if ctx.trailing_comma && !items.is_empty() {
        out.push(',');
    }

    if ctx.bracket_spacing && !items.is_empty() {
        out.push(' ');
    }

    out.push(']');
}

// ---------------------------------------------------------------------------
// Flow mapping: {key: value, key2: value2}
// ---------------------------------------------------------------------------

fn format_flow_mapping(node: &Node, src: &[u8], ctx: &YamlCtx, out: &mut String) {
    out.push('{');

    // Collect pairs
    let mut pairs: Vec<String> = Vec::new();
    for i in 0..node.child_count() {
        let child = node.child(i as u32).unwrap();
        if child.is_extra() {
            continue;
        }
        match child.kind() {
            "{" | "}" | "," => {}
            "flow_pair" => {
                let mut pair = String::new();
                format_flow_pair(&child, src, ctx, &mut pair);
                pairs.push(pair);
            }
            _ => {}
        }
    }

    if ctx.bracket_spacing && !pairs.is_empty() {
        out.push(' ');
    }

    for (idx, pair) in pairs.iter().enumerate() {
        if idx > 0 {
            out.push_str(", ");
        }
        out.push_str(pair);
    }

    if ctx.trailing_comma && !pairs.is_empty() {
        out.push(',');
    }

    if ctx.bracket_spacing && !pairs.is_empty() {
        out.push(' ');
    }

    out.push('}');
}

fn format_flow_pair(node: &Node, src: &[u8], ctx: &YamlCtx, out: &mut String) {
    if let Some(key) = node.child_by_field_name("key") {
        format_flow_node(&key, src, ctx, out);
    }
    out.push_str(": ");
    if let Some(value) = node.child_by_field_name("value") {
        format_flow_node(&value, src, ctx, out);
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
        let f = YamlFormatter;
        let config = FormatConfig::default();
        f.format(input, &config).unwrap()
    }

    // --- Simple key-value pairs ---

    #[test]
    fn test_string_value() {
        assert_eq!(fmt("name: \"hello\""), "name: \"hello\"\n");
    }

    #[test]
    fn test_integer_value() {
        assert_eq!(fmt("port: 8080"), "port: 8080\n");
    }

    #[test]
    fn test_float_value() {
        assert_eq!(fmt("pi: 3.14"), "pi: 3.14\n");
    }

    #[test]
    fn test_boolean_value() {
        assert_eq!(fmt("enabled: true"), "enabled: true\n");
    }

    #[test]
    fn test_null_value() {
        assert_eq!(fmt("value: null"), "value: null\n");
    }

    #[test]
    fn test_plain_string() {
        assert_eq!(fmt("name: hello world"), "name: hello world\n");
    }

    // --- Spacing normalization ---

    #[test]
    fn test_spacing_after_colon() {
        assert_eq!(fmt("name:  \"hello\""), "name: \"hello\"\n");
    }

    // --- Nested block mapping ---

    #[test]
    fn test_nested_mapping() {
        let input = "server:\n  host: localhost\n  port: 8080";
        let expected = "server:\n  host: localhost\n  port: 8080\n";
        assert_eq!(fmt(input), expected);
    }

    #[test]
    fn test_deeply_nested() {
        let input = "a:\n  b:\n    c: deep";
        let expected = "a:\n  b:\n    c: deep\n";
        assert_eq!(fmt(input), expected);
    }

    // --- Block sequence ---

    #[test]
    fn test_block_sequence() {
        let input = "items:\n  - first\n  - second\n  - third";
        let expected = "items:\n  - first\n  - second\n  - third\n";
        assert_eq!(fmt(input), expected);
    }

    #[test]
    fn test_sequence_of_mappings() {
        let input = "items:\n  - name: foo\n    value: 1\n  - name: bar\n    value: 2";
        let expected = "items:\n  - name: foo\n    value: 1\n  - name: bar\n    value: 2\n";
        assert_eq!(fmt(input), expected);
    }

    // --- Flow sequence ---

    #[test]
    fn test_flow_sequence() {
        assert_eq!(fmt("tags: [web,api,v2]"), "tags: [web, api, v2]\n");
    }

    #[test]
    fn test_flow_sequence_spacing() {
        assert_eq!(fmt("tags: [web ,  api , v2]"), "tags: [web, api, v2]\n");
    }

    // --- Flow mapping ---

    #[test]
    fn test_flow_mapping() {
        assert_eq!(
            fmt("config: {debug: true,verbose: false}"),
            "config: {debug: true, verbose: false}\n"
        );
    }

    // --- Block scalar ---

    #[test]
    fn test_block_scalar_literal() {
        let input = "desc: |\n  line one\n  line two";
        let expected = "desc: |\n  line one\n  line two\n";
        assert_eq!(fmt(input), expected);
    }

    #[test]
    fn test_block_scalar_folded() {
        let input = "desc: >\n  line one\n  line two";
        let expected = "desc: >\n  line one\n  line two\n";
        assert_eq!(fmt(input), expected);
    }

    // --- Quoted strings ---

    #[test]
    fn test_double_quoted() {
        assert_eq!(fmt("name: \"hello\""), "name: \"hello\"\n");
    }

    #[test]
    fn test_single_quoted() {
        assert_eq!(fmt("name: 'hello'"), "name: 'hello'\n");
    }

    // --- Comments ---

    #[test]
    fn test_top_level_comment() {
        let input = "# comment\nkey: value";
        let expected = "# comment\nkey: value\n";
        assert_eq!(fmt(input), expected);
    }

    // --- Anchors and aliases ---

    #[test]
    fn test_anchor_and_alias() {
        let input = "defaults: &defaults\n  adapter: postgres\nproduction:\n  <<: *defaults";
        let expected = "defaults: &defaults\n  adapter: postgres\nproduction:\n  <<: *defaults\n";
        assert_eq!(fmt(input), expected);
    }

    // --- Empty value ---

    #[test]
    fn test_empty_value() {
        assert_eq!(fmt("empty:"), "empty:\n");
    }

    // --- Multiple pairs ---

    #[test]
    fn test_multiple_pairs() {
        let input = "a: 1\nb: 2\nc: 3";
        let expected = "a: 1\nb: 2\nc: 3\n";
        assert_eq!(fmt(input), expected);
    }

    // --- Parse error ---

    #[test]
    fn test_parse_error() {
        let f = YamlFormatter;
        let config = FormatConfig::default();
        assert!(f.format(":\n  :\n    : [}", &config).is_err());
    }

    // --- Idempotent ---

    #[test]
    fn test_idempotent() {
        let input = "server:\n  host: localhost\n  port: 8080\nitems:\n  - name: foo\n    value: 1\ntags: [web, api, v2]";
        let first = fmt(input);
        let second = fmt(&first);
        assert_eq!(first, second);
    }

    // --- CRLF ---

    #[test]
    fn test_crlf() {
        let f = YamlFormatter;
        let config = FormatConfig::default();
        let result = f.format("name: hello\r\nport: 8080\r\n", &config).unwrap();
        assert!(result.contains("\r\n"));
    }

    // --- Config: indent_size ---

    fn fmt_with(config: FormatConfig, input: &str) -> String {
        let f = YamlFormatter;
        f.format(input, &config).unwrap()
    }

    fn yaml_config(options: &[(&str, &str)]) -> FormatConfig {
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
            fmt_with(config, "server:\n  host: localhost\n  port: 8080"),
            "server:\n    host: localhost\n    port: 8080\n"
        );
    }

    #[test]
    fn test_config_indent_size_4_nested() {
        let config = FormatConfig {
            indent_size: Some(4),
            ..FormatConfig::default()
        };
        assert_eq!(
            fmt_with(config, "a:\n  b:\n    c: deep"),
            "a:\n    b:\n        c: deep\n"
        );
    }

    #[test]
    fn test_config_indent_size_4_sequence() {
        let config = FormatConfig {
            indent_size: Some(4),
            ..FormatConfig::default()
        };
        assert_eq!(
            fmt_with(config, "items:\n  - first\n  - second"),
            "items:\n    - first\n    - second\n"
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
            fmt_with(config, "server:\n  host: localhost\n  port: 8080"),
            "server:\n\thost: localhost\n\tport: 8080\n"
        );
    }

    #[test]
    fn test_config_indent_tab_nested() {
        let config = FormatConfig {
            indent_style: Some(reformat_api::formatter::IndentStyle::Tab),
            ..FormatConfig::default()
        };
        assert_eq!(
            fmt_with(config, "a:\n  b:\n    c: deep"),
            "a:\n\tb:\n\t\tc: deep\n"
        );
    }

    // --- Config: line_ending ---

    #[test]
    fn test_config_line_ending_crlf() {
        let config = FormatConfig {
            line_ending: Some(reformat_api::formatter::LineEnding::CrLf),
            ..FormatConfig::default()
        };
        let result = fmt_with(config, "a: 1\nb: 2");
        assert_eq!(result, "a: 1\r\nb: 2\r\n");
    }

    #[test]
    fn test_config_line_ending_lf_override() {
        let config = FormatConfig {
            line_ending: Some(reformat_api::formatter::LineEnding::Lf),
            ..FormatConfig::default()
        };
        let result = fmt_with(config, "a: 1\r\nb: 2\r\n");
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
            fmt_with(config, "server:\n  host: localhost"),
            "server:\r\n\thost: localhost\r\n"
        );
    }

    // -----------------------------------------------------------------------
    // New feature tests: yaml_sort_keys
    // -----------------------------------------------------------------------

    #[test]
    fn test_yaml_sort_keys() {
        let config = yaml_config(&[("yaml_sort_keys", "true")]);
        let input = "zebra: 1\napple: 2\nmango: 3";
        let expected = "apple: 2\nmango: 3\nzebra: 1\n";
        assert_eq!(fmt_with(config, input), expected);
    }

    #[test]
    fn test_yaml_sort_keys_nested() {
        let config = yaml_config(&[("yaml_sort_keys", "true")]);
        let input = "z:\n  b: 2\n  a: 1\na:\n  d: 4\n  c: 3";
        let expected = "a:\n  c: 3\n  d: 4\nz:\n  a: 1\n  b: 2\n";
        assert_eq!(fmt_with(config, input), expected);
    }

    #[test]
    fn test_yaml_sort_keys_disabled() {
        let config = yaml_config(&[("yaml_sort_keys", "false")]);
        let input = "zebra: 1\napple: 2\nmango: 3";
        let expected = "zebra: 1\napple: 2\nmango: 3\n";
        assert_eq!(fmt_with(config, input), expected);
    }

    // -----------------------------------------------------------------------
    // New feature tests: yaml_document_start
    // -----------------------------------------------------------------------

    #[test]
    fn test_yaml_document_start() {
        let config = yaml_config(&[("yaml_document_start", "true")]);
        let input = "key: value";
        let expected = "---\nkey: value\n";
        assert_eq!(fmt_with(config, input), expected);
    }

    #[test]
    fn test_yaml_document_start_already_present() {
        let config = yaml_config(&[("yaml_document_start", "true")]);
        let input = "---\nkey: value";
        let expected = "---\nkey: value\n";
        assert_eq!(fmt_with(config, input), expected);
    }

    #[test]
    fn test_yaml_document_start_disabled() {
        let config = yaml_config(&[("yaml_document_start", "false")]);
        let input = "key: value";
        let expected = "key: value\n";
        assert_eq!(fmt_with(config, input), expected);
    }

    // -----------------------------------------------------------------------
    // New feature tests: yaml_document_end
    // -----------------------------------------------------------------------

    #[test]
    fn test_yaml_document_end() {
        let config = yaml_config(&[("yaml_document_end", "true")]);
        let input = "key: value";
        let expected = "key: value\n...\n";
        assert_eq!(fmt_with(config, input), expected);
    }

    #[test]
    fn test_yaml_document_start_and_end() {
        let config = yaml_config(&[
            ("yaml_document_start", "true"),
            ("yaml_document_end", "true"),
        ]);
        let input = "key: value";
        let expected = "---\nkey: value\n...\n";
        assert_eq!(fmt_with(config, input), expected);
    }

    // -----------------------------------------------------------------------
    // New feature tests: yaml_bracket_spacing
    // -----------------------------------------------------------------------

    #[test]
    fn test_yaml_bracket_spacing() {
        let config = yaml_config(&[("yaml_bracket_spacing", "true")]);
        let input = "config: {a: 1, b: 2}";
        let expected = "config: { a: 1, b: 2 }\n";
        assert_eq!(fmt_with(config, input), expected);
    }

    #[test]
    fn test_yaml_bracket_spacing_sequence() {
        let config = yaml_config(&[("yaml_bracket_spacing", "true")]);
        let input = "tags: [a, b, c]";
        let expected = "tags: [ a, b, c ]\n";
        assert_eq!(fmt_with(config, input), expected);
    }

    #[test]
    fn test_yaml_bracket_spacing_disabled() {
        let config = yaml_config(&[("yaml_bracket_spacing", "false")]);
        let input = "config: {  a: 1,  b: 2  }";
        let expected = "config: {a: 1, b: 2}\n";
        assert_eq!(fmt_with(config, input), expected);
    }

    #[test]
    fn test_yaml_bracket_spacing_default_no_spaces() {
        // Default (None) should behave like false — no inner spaces
        let input = "config: { a: 1 }";
        let expected = "config: {a: 1}\n";
        assert_eq!(fmt(input), expected);
    }

    // -----------------------------------------------------------------------
    // New feature tests: yaml_trailing_comma
    // -----------------------------------------------------------------------

    #[test]
    fn test_yaml_trailing_comma_flow_sequence() {
        let config = yaml_config(&[("yaml_trailing_comma", "true")]);
        let input = "tags: [a, b]";
        let expected = "tags: [a, b,]\n";
        assert_eq!(fmt_with(config, input), expected);
    }

    #[test]
    fn test_yaml_trailing_comma_flow_mapping() {
        let config = yaml_config(&[("yaml_trailing_comma", "true")]);
        let input = "config: {a: 1}";
        let expected = "config: {a: 1,}\n";
        assert_eq!(fmt_with(config, input), expected);
    }

    #[test]
    fn test_yaml_trailing_comma_disabled() {
        let config = yaml_config(&[("yaml_trailing_comma", "false")]);
        let input = "tags: [a, b]";
        let expected = "tags: [a, b]\n";
        assert_eq!(fmt_with(config, input), expected);
    }

    // -----------------------------------------------------------------------
    // New feature tests: yaml_quote_style
    // -----------------------------------------------------------------------

    #[test]
    fn test_yaml_quote_style_double() {
        let config = yaml_config(&[("yaml_quote_style", "double")]);
        let input = "name: 'hello'";
        let expected = "name: \"hello\"\n";
        assert_eq!(fmt_with(config, input), expected);
    }

    #[test]
    fn test_yaml_quote_style_single() {
        let config = yaml_config(&[("yaml_quote_style", "single")]);
        let input = "name: \"hello\"";
        let expected = "name: 'hello'\n";
        assert_eq!(fmt_with(config, input), expected);
    }

    #[test]
    fn test_yaml_quote_style_preserve() {
        let config = yaml_config(&[("yaml_quote_style", "preserve")]);
        let input = "a: 'single'\nb: \"double\"";
        let expected = "a: 'single'\nb: \"double\"\n";
        assert_eq!(fmt_with(config, input), expected);
    }

    // -----------------------------------------------------------------------
    // Combination tests
    // -----------------------------------------------------------------------

    #[test]
    fn test_yaml_bracket_spacing_with_trailing_comma() {
        let config = yaml_config(&[
            ("yaml_bracket_spacing", "true"),
            ("yaml_trailing_comma", "true"),
        ]);
        let input = "tags: [a, b]";
        let expected = "tags: [ a, b, ]\n";
        assert_eq!(fmt_with(config, input), expected);
    }

    #[test]
    fn test_yaml_sort_keys_with_document_start() {
        let config = yaml_config(&[("yaml_sort_keys", "true"), ("yaml_document_start", "true")]);
        let input = "z: 1\na: 2";
        let expected = "---\na: 2\nz: 1\n";
        assert_eq!(fmt_with(config, input), expected);
    }
}

pub fn yaml_plugin_metadata() -> PluginMetadata {
    let mut supported_options = reformat_api::formatter::common_option_descriptors();
    supported_options.extend([
        reformat_api::formatter::enum_option(
            "yaml_quote_style",
            &["single", "double", "plain", "preserve"],
        ),
        reformat_api::formatter::bool_option("yaml_bracket_spacing"),
        reformat_api::formatter::bool_option("yaml_trailing_comma"),
        reformat_api::formatter::bool_option("yaml_sort_keys"),
        reformat_api::formatter::bool_option("yaml_flow_sequence"),
        reformat_api::formatter::bool_option("yaml_flow_mapping"),
        reformat_api::formatter::bool_option("yaml_document_start"),
        reformat_api::formatter::bool_option("yaml_document_end"),
    ]);

    PluginMetadata {
        name: "reformat-plugin-yaml".into(),
        version: env!("CARGO_PKG_VERSION").into(),
        api_version: PLUGIN_API_VERSION,
        languages: vec![LanguageDescriptor {
            name: "yaml".into(),
            extensions: vec!["yaml".into(), "yml".into()],
        }],
        supported_options,
    }
}

pub fn yaml_plugin_run(request: PluginRequest) -> PluginResponse {
    let source = match request.task.source_utf8() {
        Ok(source) => source,
        Err(error) => return PluginResponse::Error(error),
    };
    let config = match config_from_options(Language::Yaml, &request.task.task.options) {
        Ok(config) => config,
        Err(error) => return PluginResponse::Error(PluginError::new(error)),
    };

    match format_with_mode(source, &config, request.task.task.mode) {
        Ok(code) => PluginResponse::Done(FormatOutput::from(code)),
        Err(error) => PluginResponse::Error(PluginError::new(error.to_string())),
    }
}

reformat_api::export_plugin!(yaml_plugin_metadata, yaml_plugin_run);

#[cfg(test)]
mod plugin_tests {
    use reformat_api::{ContentRef, FormatTask, PluginResponse, ResolvedTask};

    use super::*;

    #[test]
    fn metadata_declares_yaml_language() {
        let metadata = yaml_plugin_metadata();

        assert_eq!(metadata.name, "reformat-plugin-yaml");
        assert_eq!(metadata.languages[0].name, "yaml");
        assert_eq!(metadata.languages[0].extensions, vec!["yaml", "yml"]);
    }

    #[test]
    fn plugin_formats_yaml_with_common_and_language_options() {
        let response = yaml_plugin_run(reformat_api::PluginRequest {
            task: ResolvedTask {
                task: FormatTask {
                    task_id: 1,
                    parent_task_id: None,
                    slot: None,
                    language: "yaml".into(),
                    mode: reformat_api::ExecutionMode::Strict,
                    filepath: Some("test.yaml".into()),
                    source_ref: ContentRef {
                        content_id: 1,
                        start: 0,
                        end: 12,
                    },
                    options: serde_json::json!({
                        "indent_size": "4",
                        "yaml_quote_style": "single"
                    }),
                },
                source: "a:\n  b: \"x\"".into(),
            },
            child_results: Vec::new(),
        });

        match response {
            PluginResponse::Done(output) => {
                assert_eq!(output.code_utf8().unwrap(), "a:\n    b: 'x'\n");
            }
            PluginResponse::Spawn(_) => panic!("yaml plugin should not spawn child tasks"),
            PluginResponse::Error(error) => panic!("unexpected plugin error: {}", error.message),
        }
    }

    #[test]
    fn plugin_formats_valid_prefix_and_preserves_invalid_suffix_in_editor_mode() {
        let response = yaml_plugin_run(reformat_api::PluginRequest {
            task: ResolvedTask {
                task: FormatTask {
                    task_id: 1,
                    parent_task_id: None,
                    slot: None,
                    language: "yaml".into(),
                    mode: reformat_api::ExecutionMode::Editor,
                    filepath: Some("test.yaml".into()),
                    source_ref: ContentRef {
                        content_id: 1,
                        start: 0,
                        end: 10,
                    },
                    options: serde_json::Value::Null,
                },
                source: b"a: {b: [".to_vec(),
            },
            child_results: Vec::new(),
        });

        match response {
            PluginResponse::Done(output) => {
                assert_eq!(output.code_utf8().unwrap(), "a: {b: [\n");
            }
            PluginResponse::Spawn(_) => panic!("yaml plugin should not spawn child tasks"),
            PluginResponse::Error(error) => panic!("unexpected plugin error: {}", error.message),
        }
    }
}
