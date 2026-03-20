use anyhow::{Result, anyhow};
use tree_sitter::{Node, Parser};

use reformat_core::formatter::{FormatConfig, Formatter, IndentStyle, LineEnding};

pub struct XmlFormatter;

mod xml_language {
    use tree_sitter::Language;

    unsafe extern "C" {
        fn tree_sitter_xml() -> Language;
    }

    pub fn language() -> Language {
        unsafe { tree_sitter_xml() }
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

fn ind(size: usize, depth: usize, tab: bool) -> String {
    if tab {
        "\t".repeat(depth)
    } else {
        " ".repeat(size * depth)
    }
}

impl Formatter for XmlFormatter {
    fn format(&self, source: &str, config: &FormatConfig) -> Result<String> {
        let mut parser = Parser::new();
        parser.set_language(&xml_language::language())?;
        let tree = parser
            .parse(source, None)
            .ok_or_else(|| anyhow!("Failed to parse XML"))?;
        let root = tree.root_node();

        if root.has_error() {
            return Err(anyhow!("XML contains syntax errors"));
        }

        let indent = resolve_indent(config);
        let nl = resolve_line_ending(config, source.as_bytes());
        let tab = config.indent_style == Some(IndentStyle::Tab);

        let mut output = String::with_capacity(source.len());
        format_document(&root, source.as_bytes(), indent, nl, tab, &mut output);
        if !output.ends_with(nl.as_str()) {
            output.push_str(nl.as_str());
        }
        Ok(output)
    }
}

fn format_document(
    node: &Node,
    src: &[u8],
    indent: usize,
    nl: LineEnding,
    tab: bool,
    out: &mut String,
) {
    let mut cursor = node.walk();
    let children: Vec<Node> = node.named_children(&mut cursor).collect();

    for child in children.iter() {
        format_node(child, src, indent, nl, tab, out, 0);
        if !out.ends_with(nl.as_str()) {
            out.push_str(nl.as_str());
        }
    }
}

fn format_node(
    node: &Node,
    src: &[u8],
    indent: usize,
    nl: LineEnding,
    tab: bool,
    out: &mut String,
    depth: usize,
) {
    match node.kind() {
        "document" => format_document(node, src, indent, nl, tab, out),
        "prolog" | "doctypedecl" | "XMLDecl" | "PI" | "StyleSheetPI" | "XmlModelPI" | "Comment" => {
            out.push_str(&ind(indent, depth, tab));
            out.push_str(node.utf8_text(src).unwrap().trim());
        }
        "element" => format_element(node, src, indent, nl, tab, out, depth),
        "content" => format_content(node, src, indent, nl, tab, out, depth),
        "CDSect" | "CharData" | "CData" | "EntityRef" | "CharRef" => {
            out.push_str(node.utf8_text(src).unwrap());
        }
        _ => {
            out.push_str(node.utf8_text(src).unwrap().trim());
        }
    }
}

fn format_element(
    node: &Node,
    src: &[u8],
    indent: usize,
    nl: LineEnding,
    tab: bool,
    out: &mut String,
    depth: usize,
) {
    let mut cursor = node.walk();
    let children: Vec<Node> = node.named_children(&mut cursor).collect();

    if let Some(empty) = children.iter().find(|child| child.kind() == "EmptyElemTag") {
        out.push_str(&ind(indent, depth, tab));
        out.push_str(&format_tag(empty, src, true));
        return;
    }

    let start = children.iter().find(|child| child.kind() == "STag");
    let content = children.iter().find(|child| child.kind() == "content");
    let end = children.iter().find(|child| child.kind() == "ETag");

    let Some(start) = start else {
        out.push_str(&ind(indent, depth, tab));
        out.push_str(node.utf8_text(src).unwrap().trim());
        return;
    };

    let Some(end) = end else {
        out.push_str(&ind(indent, depth, tab));
        out.push_str(node.utf8_text(src).unwrap().trim());
        return;
    };

    let start_tag = format_tag(start, src, false);
    let end_tag = end.utf8_text(src).unwrap().trim().to_string();

    if let Some(content) = content {
        if let Some(inline) = try_inline_content(content, src) {
            out.push_str(&ind(indent, depth, tab));
            out.push_str(&start_tag);
            out.push_str(&inline);
            out.push_str(&end_tag);
            return;
        }

        out.push_str(&ind(indent, depth, tab));
        out.push_str(&start_tag);
        out.push_str(nl.as_str());
        format_content(content, src, indent, nl, tab, out, depth + 1);
        if !out.ends_with(nl.as_str()) {
            out.push_str(nl.as_str());
        }
        out.push_str(&ind(indent, depth, tab));
        out.push_str(&end_tag);
        return;
    }

    out.push_str(&ind(indent, depth, tab));
    out.push_str(&start_tag);
    out.push_str(&end_tag);
}

fn format_content(
    node: &Node,
    src: &[u8],
    indent: usize,
    nl: LineEnding,
    tab: bool,
    out: &mut String,
    depth: usize,
) {
    let mut cursor = node.walk();
    let children: Vec<Node> = node.named_children(&mut cursor).collect();
    let significant: Vec<Node> = children
        .into_iter()
        .filter(|child| !(child.kind() == "CharData" && child.utf8_text(src).unwrap().trim().is_empty()))
        .collect();

    for (index, child) in significant.iter().enumerate() {
        match child.kind() {
            "element" | "Comment" | "PI" | "StyleSheetPI" | "XmlModelPI" => {
                format_node(child, src, indent, nl, tab, out, depth);
            }
            "CDSect" => {
                out.push_str(&ind(indent, depth, tab));
                out.push_str(child.utf8_text(src).unwrap().trim());
            }
            "CharData" | "EntityRef" | "CharRef" => {
                out.push_str(&ind(indent, depth, tab));
                out.push_str(child.utf8_text(src).unwrap().trim());
            }
            _ => {
                out.push_str(&ind(indent, depth, tab));
                out.push_str(child.utf8_text(src).unwrap().trim());
            }
        }
        if index + 1 < significant.len() {
            out.push_str(nl.as_str());
        }
    }
}

fn try_inline_content(node: &Node, src: &[u8]) -> Option<String> {
    let mut cursor = node.walk();
    let children: Vec<Node> = node.named_children(&mut cursor).collect();
    let significant: Vec<Node> = children
        .into_iter()
        .filter(|child| !(child.kind() == "CharData" && child.utf8_text(src).unwrap().trim().is_empty()))
        .collect();

    if significant.is_empty() {
        return Some(String::new());
    }

    if significant.len() != 1 {
        return None;
    }

    let child = significant[0];
    match child.kind() {
        "CharData" | "EntityRef" | "CharRef" => Some(child.utf8_text(src).unwrap().trim().to_string()),
        "CDSect" => Some(child.utf8_text(src).unwrap().trim().to_string()),
        _ => None,
    }
}

fn format_tag(node: &Node, src: &[u8], self_closing: bool) -> String {
    let mut cursor = node.walk();
    let children: Vec<Node> = node.named_children(&mut cursor).collect();
    let mut parts = Vec::new();
    let mut name = String::new();

    for child in children {
        match child.kind() {
            "Name" if name.is_empty() => {
                name = child.utf8_text(src).unwrap().to_string();
            }
            "Attribute" => {
                parts.push(child.utf8_text(src).unwrap().trim().to_string());
            }
            _ => {}
        }
    }

    let attrs = if parts.is_empty() {
        String::new()
    } else {
        format!(" {}", parts.join(" "))
    };

    if self_closing {
        format!("<{}{attrs}/>", name)
    } else {
        format!("<{}{attrs}>", name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use reformat_core::formatter::{FormatConfig, Formatter};

    fn fmt(input: &str) -> String {
        XmlFormatter.format(input, &FormatConfig::default()).unwrap()
    }

    #[test]
    fn test_simple_element() {
        assert_eq!(fmt("<root><item>x</item></root>"), "<root>\n  <item>x</item>\n</root>\n");
    }

    #[test]
    fn test_self_closing_element() {
        assert_eq!(fmt("<root><empty/></root>"), "<root>\n  <empty/>\n</root>\n");
    }

    #[test]
    fn test_xml_declaration_and_doctype() {
        let input = "<?xml version=\"1.0\"?>\n<!DOCTYPE note>\n<note><to>Tove</to></note>";
        let expected = "<?xml version=\"1.0\"?>\n<!DOCTYPE note>\n<note>\n  <to>Tove</to>\n</note>\n";
        assert_eq!(fmt(input), expected);
    }

    #[test]
    fn test_cdata() {
        let input = "<root><![CDATA[x < y && z]]></root>";
        let expected = "<root><![CDATA[x < y && z]]></root>\n";
        assert_eq!(fmt(input), expected);
    }

    #[test]
    fn test_comment() {
        let input = "<root><!-- note --><item>x</item></root>";
        let expected = "<root>\n  <!-- note -->\n  <item>x</item>\n</root>\n";
        assert_eq!(fmt(input), expected);
    }
}
