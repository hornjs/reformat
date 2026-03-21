use anyhow::{Result, anyhow};
use tree_sitter::{Node, Parser};

use reformat_api::formatter::config_from_options;
use reformat_api::formatter::{FormatConfig, Formatter, IndentStyle, Language, LineEnding};
use reformat_api::{
    ExecutionMode, FormatOutput, LanguageDescriptor, PLUGIN_API_VERSION, PluginError,
    PluginMetadata, PluginRequest, PluginResponse,
};
use reformat_plugin_css::CssFormatter;
use reformat_plugin_html::HtmlFormatter;
use reformat_plugin_javascript::JavaScriptFormatter;
use reformat_plugin_less::LessFormatter;
use reformat_plugin_scss::ScssFormatter;
use reformat_plugin_typescript::TypeScriptFormatter;

pub struct VueFormatter;

unsafe extern "C" {
    fn tree_sitter_vue() -> tree_sitter::Language;
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum VueComponentOrder {
    TemplateFirst,
    ScriptFirst,
}

struct VueFormatOptions {
    indent_script_and_style: bool,
    component_order: Option<VueComponentOrder>,
    block_spacing: bool,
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

fn resolve_options(config: &FormatConfig) -> VueFormatOptions {
    let component_order = match config.language_option("vue_component_order") {
        Some("template-first") => Some(VueComponentOrder::TemplateFirst),
        Some("script-first") => Some(VueComponentOrder::ScriptFirst),
        _ => None,
    };

    VueFormatOptions {
        indent_script_and_style: parse_bool_option(config, "vue_indent_script_and_style")
            .unwrap_or(false),
        component_order,
        block_spacing: parse_bool_option(config, "vue_block_spacing").unwrap_or(true),
    }
}

/// Represents a top-level block in a Vue SFC.
struct SfcBlock {
    /// The original block text from the source file.
    raw: String,
    /// The full start tag text, e.g. `<script setup lang="ts">`
    start_tag: String,
    /// The full end tag text, e.g. `</script>`
    end_tag: String,
    /// The raw content between start and end tags
    content: String,
    /// The kind: template, script, style, or other
    kind: BlockKind,
    /// Language attribute value (e.g. "ts" for lang="ts")
    lang: Option<String>,
}

#[derive(PartialEq)]
enum BlockKind {
    Template,
    Script,
    Style,
    Other,
}

impl Formatter for VueFormatter {
    fn format(&self, source: &str, config: &FormatConfig) -> Result<String> {
        format_with_mode(source, config, ExecutionMode::Strict)
    }
}

fn format_with_mode(source: &str, config: &FormatConfig, mode: ExecutionMode) -> Result<String> {
    let mut parser = Parser::new();
    let language = unsafe { tree_sitter_vue() };
    parser.set_language(&language)?;
    let tree = parser
        .parse(source, None)
        .ok_or_else(|| anyhow!("Failed to parse Vue SFC"))?;
    let root = tree.root_node();

    let nl = resolve_line_ending(config, source.as_bytes());
    let options = resolve_options(config);
    let blocks = order_blocks(extract_blocks(&root, source.as_bytes()), &options);

    if blocks.is_empty() {
        if mode == ExecutionMode::Editor {
            let mut output = source.to_string();
            if !output.ends_with(nl.as_str()) {
                output.push_str(nl.as_str());
            }
            return Ok(output);
        }
        return Err(anyhow!("Vue SFC contains no recognizable blocks"));
    }

    let mut output = String::with_capacity(source.len());

    for (i, block) in blocks.iter().enumerate() {
        if i > 0 && options.block_spacing {
            output.push_str(nl.as_str());
        }

        let formatted_content = match format_block_content(block, config, &options, nl) {
            Ok(formatted) => formatted,
            Err(error) => {
                if mode == ExecutionMode::Editor {
                    output.push_str(&block.raw);
                    if !block.raw.ends_with(nl.as_str()) {
                        output.push_str(nl.as_str());
                    }
                    continue;
                }
                return Err(error);
            }
        };

        output.push_str(&block.start_tag);
        output.push_str(nl.as_str());

        if !formatted_content.trim().is_empty() {
            output.push_str(&formatted_content);
            if !output.ends_with(nl.as_str()) {
                output.push_str(nl.as_str());
            }
        }

        output.push_str(&block.end_tag);
        output.push_str(nl.as_str());
    }

    Ok(output)
}

fn order_blocks(mut blocks: Vec<SfcBlock>, options: &VueFormatOptions) -> Vec<SfcBlock> {
    match options.component_order {
        Some(VueComponentOrder::TemplateFirst) => {
            blocks.sort_by_key(|block| match block.kind {
                BlockKind::Template => 0,
                BlockKind::Script => 1,
                _ => 2,
            });
        }
        Some(VueComponentOrder::ScriptFirst) => {
            blocks.sort_by_key(|block| match block.kind {
                BlockKind::Script => 0,
                BlockKind::Template => 1,
                _ => 2,
            });
        }
        None => {}
    }

    blocks
}

/// Extract top-level SFC blocks from the parsed document.
fn extract_blocks(root: &Node, src: &[u8]) -> Vec<SfcBlock> {
    let mut blocks = Vec::new();
    let mut cursor = root.walk();

    for child in root.children(&mut cursor) {
        if !child.is_named() {
            continue;
        }

        match child.kind() {
            "template_element" => {
                blocks.push(extract_element_block(&child, src, BlockKind::Template))
            }
            "element" => blocks.push(extract_element_block(&child, src, BlockKind::Other)),
            "script_element" => {
                let start_tag = get_start_tag_text(&child, src);
                let end_tag = get_end_tag_text(&child, src);
                let lang = get_lang_attribute(&child, src);
                let content = get_raw_text(&child, src);
                blocks.push(SfcBlock {
                    raw: child.utf8_text(src).unwrap().to_string(),
                    start_tag,
                    end_tag,
                    content,
                    kind: BlockKind::Script,
                    lang,
                });
            }
            "style_element" => {
                let start_tag = get_start_tag_text(&child, src);
                let end_tag = get_end_tag_text(&child, src);
                let content = get_raw_text(&child, src);
                let lang = get_lang_attribute(&child, src);
                blocks.push(SfcBlock {
                    raw: child.utf8_text(src).unwrap().to_string(),
                    start_tag,
                    end_tag,
                    content,
                    kind: BlockKind::Style,
                    lang,
                });
            }
            _ => {}
        }
    }

    blocks
}

fn extract_element_block(node: &Node, src: &[u8], kind: BlockKind) -> SfcBlock {
    SfcBlock {
        raw: node.utf8_text(src).unwrap().to_string(),
        start_tag: get_start_tag_text(node, src),
        end_tag: get_end_tag_text(node, src),
        content: get_element_inner_html(node, src),
        kind,
        lang: get_lang_attribute(node, src),
    }
}

fn get_start_tag_text<'a>(node: &Node, src: &'a [u8]) -> String {
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if child.kind() == "start_tag" {
            return child.utf8_text(src).unwrap().to_string();
        }
    }
    String::new()
}

fn get_end_tag_text<'a>(node: &Node, src: &'a [u8]) -> String {
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if child.kind() == "end_tag" {
            return child.utf8_text(src).unwrap().to_string();
        }
    }
    String::new()
}

fn get_raw_text<'a>(node: &Node, src: &'a [u8]) -> String {
    let mut out = String::new();
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if child.kind() == "raw_text" {
            out.push_str(child.utf8_text(src).unwrap());
        }
    }
    out
}

fn get_element_inner_html<'a>(node: &Node, src: &'a [u8]) -> String {
    // Get the content between start_tag and end_tag
    let mut start_end = 0;
    let mut end_start = node.end_byte();

    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if child.kind() == "start_tag" {
            start_end = child.end_byte();
        } else if child.kind() == "end_tag" {
            end_start = child.start_byte();
        }
    }

    if start_end < end_start {
        String::from_utf8_lossy(&src[start_end..end_start]).to_string()
    } else {
        String::new()
    }
}

fn get_lang_attribute(node: &Node, src: &[u8]) -> Option<String> {
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if child.kind() == "start_tag" {
            let mut tc = child.walk();
            for gc in child.children(&mut tc) {
                if gc.kind() == "attribute" {
                    let mut ac = gc.walk();
                    let mut name: Option<String> = None;
                    let mut value: Option<String> = None;
                    for node in gc.children(&mut ac) {
                        if node.kind() == "attribute_name" {
                            name = Some(node.utf8_text(src).unwrap().to_string());
                        } else if node.kind() == "attribute_value"
                            || node.kind() == "quoted_attribute_value"
                        {
                            let raw = node.utf8_text(src).unwrap();
                            value =
                                Some(raw.trim().trim_matches('"').trim_matches('\'').to_string());
                        }
                    }
                    if name.as_deref() == Some("lang") {
                        if let Some(value) = value {
                            return Some(value);
                        }
                        let attr_text = gc.utf8_text(src).unwrap();
                        if let Some(val) = attr_text.split('=').nth(1) {
                            let val = val.trim().trim_matches('"').trim_matches('\'');
                            if !val.is_empty() {
                                return Some(val.to_string());
                            }
                        }
                    }
                }
            }
        }
    }
    None
}

/// Format the content of a block using the appropriate formatter.
fn format_block_content(
    block: &SfcBlock,
    config: &FormatConfig,
    options: &VueFormatOptions,
    nl: LineEnding,
) -> Result<String> {
    match block.kind {
        BlockKind::Template => {
            if let Some(lang) = block.lang.as_deref() {
                if lang != "html" {
                    return Ok(block.content.clone());
                }
            }
            let html_formatter = HtmlFormatter;
            let content = block.content.trim();
            if content.is_empty() {
                return Ok(String::new());
            }
            let formatted = html_formatter.format(content, config)?;
            let indent = config.indent_size.unwrap_or(2);
            let tab = config.indent_style == Some(IndentStyle::Tab);
            let prefix = if tab {
                "\t".to_string()
            } else {
                " ".repeat(indent)
            };
            let nl_str = nl.as_str();
            let mut indented = String::new();
            for line in formatted.trim_end().lines() {
                if line.trim().is_empty() {
                    indented.push_str(nl_str);
                } else {
                    indented.push_str(&prefix);
                    indented.push_str(line);
                    indented.push_str(nl_str);
                }
            }
            Ok(indented)
        }
        BlockKind::Script => {
            let content = block.content.trim();
            if content.is_empty() {
                return Ok(String::new());
            }
            let is_ts = block
                .lang
                .as_deref()
                .map(|l| l == "ts" || l == "tsx")
                .unwrap_or(false);
            let formatted = if is_ts {
                let formatter = TypeScriptFormatter;
                formatter.format(content, config)
            } else {
                let formatter = JavaScriptFormatter;
                formatter.format(content, config)
            }?;
            Ok(apply_optional_block_indent(formatted, options, nl))
        }
        BlockKind::Style => {
            let content = block.content.trim();
            if content.is_empty() {
                return Ok(String::new());
            }
            let formatted = match block.lang.as_deref() {
                Some("scss") | Some("sass") => {
                    let formatter = ScssFormatter;
                    formatter.format(content, config)
                }
                Some("less") => {
                    let formatter = LessFormatter;
                    formatter.format(content, config)
                }
                _ => {
                    let formatter = CssFormatter;
                    formatter.format(content, config)
                }
            }?;
            Ok(apply_optional_block_indent(formatted, options, nl))
        }
        BlockKind::Other => {
            // Preserve original content
            Ok(block.content.clone())
        }
    }
}

fn apply_optional_block_indent(
    formatted: String,
    options: &VueFormatOptions,
    nl: LineEnding,
) -> String {
    if !options.indent_script_and_style {
        return formatted;
    }

    let prefix = "  ";
    let nl_str = nl.as_str();
    let mut indented = String::new();
    for line in formatted.trim_end().lines() {
        if line.trim().is_empty() {
            indented.push_str(nl_str);
        } else {
            indented.push_str(prefix);
            indented.push_str(line);
            indented.push_str(nl_str);
        }
    }
    indented
}

#[cfg(test)]
mod tests {
    use super::*;
    use reformat_api::formatter::FormatConfig;

    fn fmt(input: &str) -> String {
        let f = VueFormatter;
        f.format(input, &FormatConfig::default()).unwrap()
    }

    #[test]
    fn test_template_only() {
        let input = "<template>\n<div><p>Hello</p></div>\n</template>";
        let result = fmt(input);
        assert!(result.contains("<template>"));
        assert!(result.contains("</template>"));
        assert!(result.contains("<div>"));
        assert!(result.contains("<p>Hello</p>"));
    }

    #[test]
    fn test_script_only() {
        let input = "<script>\nconst   x=1;\n</script>";
        let result = fmt(input);
        assert!(result.contains("<script>"));
        assert!(result.contains("</script>"));
        assert!(result.contains("const x = 1;"));
    }

    #[test]
    fn test_style_only() {
        let input = "<style>\nbody{color:red;}\n</style>";
        let result = fmt(input);
        assert!(result.contains("<style>"));
        assert!(result.contains("</style>"));
        assert!(result.contains("color: red;"));
    }

    #[test]
    fn test_full_sfc() {
        let input = "<template>\n<div>Hello</div>\n</template>\n\n<script>\nconst x = 1;\n</script>\n\n<style>\nbody{color:red;}\n</style>";
        let result = fmt(input);
        assert!(result.contains("<template>"));
        assert!(result.contains("</template>"));
        assert!(result.contains("<script>"));
        assert!(result.contains("</script>"));
        assert!(result.contains("<style>"));
        assert!(result.contains("</style>"));
    }

    #[test]
    fn test_vue_template_syntax() {
        let input =
            "<template>\n<div v-if=\"ready\"><a :[key]=\"url\">{{name}}</a></div>\n</template>";
        let result = fmt(input);
        assert!(result.contains("v-if=\"ready\""));
        assert!(result.contains(":[key]=\"url\""));
        assert!(result.contains("{{name}}"));
    }

    #[test]
    fn test_script_setup_lang_ts() {
        let input = "<script setup lang=\"ts\">\nconst   x:number=1;\n</script>";
        let result = fmt(input);
        assert!(result.contains("<script setup lang=\"ts\">"));
        assert!(result.contains("const x: number = 1;"));
    }

    #[test]
    fn test_style_scoped() {
        let input = "<style scoped>\n.app{padding:20px;}\n</style>";
        let result = fmt(input);
        assert!(result.contains("<style scoped>"));
        assert!(result.contains("padding: 20px;"));
    }

    #[test]
    fn test_block_spacing() {
        let input = "<template>\n<div>A</div>\n</template>\n\n<script>\nconst x = 1;\n</script>";
        let result = fmt(input);
        // Blocks should be separated by blank lines
        assert!(result.contains("</template>\n\n<script>"));
    }

    #[test]
    fn test_template_indentation() {
        let input = "<template>\n<div><p>Text</p></div>\n</template>";
        let result = fmt(input);
        // Template content should be indented
        assert!(result.contains("  <div>"));
    }

    #[test]
    fn test_idempotent() {
        let input =
            "<template>\n  <div>Hello</div>\n</template>\n\n<script>\nconst x = 1;\n</script>\n";
        let first = fmt(input);
        let second = fmt(&first);
        assert_eq!(first, second);
    }

    #[test]
    fn test_crlf() {
        let f = VueFormatter;
        let config = FormatConfig::default();
        let input = "<template>\r\n<div>A</div>\r\n</template>\r\n";
        let result = f.format(input, &config).unwrap();
        assert!(result.contains("\r\n"));
    }

    // --- Config: indent_size ---

    fn fmt_with(config: FormatConfig, input: &str) -> String {
        let f = VueFormatter;
        f.format(input, &config).unwrap()
    }

    fn vue_config(options: &[(&str, &str)]) -> FormatConfig {
        let mut config = FormatConfig::default();
        for (key, value) in options {
            config.set_language_option(*key, *value);
        }
        config
    }

    #[test]
    fn test_config_indent_size_4_script() {
        let config = FormatConfig {
            indent_size: Some(4),
            ..FormatConfig::default()
        };
        let result = fmt_with(config, "<script>\nif(true){x=1}\n</script>");
        assert!(result.contains("    x = 1;"));
    }

    #[test]
    fn test_config_indent_size_4_style() {
        let config = FormatConfig {
            indent_size: Some(4),
            ..FormatConfig::default()
        };
        let result = fmt_with(config, "<style>\nbody{color:red;}\n</style>");
        assert!(result.contains("    color: red;"));
    }

    #[test]
    fn test_config_indent_size_4_template() {
        let config = FormatConfig {
            indent_size: Some(4),
            ..FormatConfig::default()
        };
        let result = fmt_with(config, "<template>\n<div>Hello</div>\n</template>");
        assert!(result.contains("    <div>Hello</div>"));
    }

    // --- Config: indent_style (tab) ---

    #[test]
    fn test_config_indent_tab_script() {
        let config = FormatConfig {
            indent_style: Some(reformat_api::formatter::IndentStyle::Tab),
            ..FormatConfig::default()
        };
        let result = fmt_with(config, "<script>\nif(true){x=1}\n</script>");
        assert!(result.contains("\tx = 1;"));
    }

    #[test]
    fn test_config_indent_tab_template() {
        let config = FormatConfig {
            indent_style: Some(reformat_api::formatter::IndentStyle::Tab),
            ..FormatConfig::default()
        };
        let result = fmt_with(config, "<template>\n<div>Hello</div>\n</template>");
        assert!(result.contains("\t<div>Hello</div>"));
    }

    // --- Config: semicolons (propagated to script) ---

    #[test]
    fn test_config_no_semicolons_script() {
        let config = vue_config(&[("semicolons", "false")]);
        let result = fmt_with(config, "<script>\nconst x = 1;\n</script>");
        assert!(result.contains("const x = 1\n"));
    }

    // --- Config: quote_style (propagated to script) ---

    #[test]
    fn test_config_quote_style_single_script() {
        let config = vue_config(&[("quote_style", "single")]);
        let result = fmt_with(config, "<script>\nconst x = \"hello\";\n</script>");
        assert!(result.contains("const x = 'hello';"));
    }

    // --- Config: line_ending ---

    #[test]
    fn test_config_line_ending_crlf() {
        let config = FormatConfig {
            line_ending: Some(reformat_api::formatter::LineEnding::CrLf),
            ..FormatConfig::default()
        };
        let result = fmt_with(config, "<template>\n<div>A</div>\n</template>");
        assert!(result.contains("\r\n"));
    }
}

pub fn vue_plugin_metadata() -> PluginMetadata {
    let mut supported_options = reformat_api::formatter::common_option_descriptors();
    supported_options.extend([
        reformat_api::formatter::enum_option(
            "vue_component_order",
            &["template-first", "script-first"],
        ),
        reformat_api::formatter::bool_option("vue_indent_script_and_style"),
        reformat_api::formatter::bool_option("vue_block_spacing"),
    ]);

    PluginMetadata {
        name: "reformat-plugin-vue".into(),
        version: env!("CARGO_PKG_VERSION").into(),
        api_version: PLUGIN_API_VERSION,
        languages: vec![LanguageDescriptor {
            name: "vue".into(),
            extensions: vec!["vue".into()],
        }],
        supported_options,
    }
}

pub fn vue_plugin_run(request: PluginRequest) -> PluginResponse {
    let source = match request.task.source_utf8() {
        Ok(source) => source,
        Err(error) => return PluginResponse::Error(error),
    };
    let config = match config_from_options(Language::Vue, &request.task.task.options) {
        Ok(config) => config,
        Err(error) => return PluginResponse::Error(PluginError::new(error)),
    };

    match format_with_mode(source, &config, request.task.task.mode) {
        Ok(code) => PluginResponse::Done(FormatOutput::from(code)),
        Err(error) => PluginResponse::Error(PluginError::new(error.to_string())),
    }
}

reformat_api::export_plugin!(vue_plugin_metadata, vue_plugin_run);

#[cfg(test)]
mod plugin_tests {
    use reformat_api::{ContentRef, FormatTask, PluginResponse, ResolvedTask};

    use super::*;

    #[test]
    fn metadata_declares_vue_language() {
        let metadata = vue_plugin_metadata();

        assert_eq!(metadata.name, "reformat-plugin-vue");
        assert_eq!(metadata.languages.len(), 1);
        assert_eq!(metadata.languages[0].name, "vue");
    }

    #[test]
    fn plugin_formats_vue_with_common_and_language_options() {
        let response = vue_plugin_run(reformat_api::PluginRequest {
            task: ResolvedTask {
                task: FormatTask {
                    task_id: 1,
                    parent_task_id: None,
                    slot: None,
                    language: "vue".into(),
                    mode: reformat_api::ExecutionMode::Strict,
                    filepath: Some("component.vue".into()),
                    source_ref: ContentRef {
                        content_id: 1,
                        start: 0,
                        end: 43,
                    },
                    options: serde_json::json!({
                        "indent_size": "4",
                        "vue_block_spacing": "false"
                    }),
                },
                source: "<template><div><span /></div></template>".into(),
            },
            child_results: Vec::new(),
        });

        match response {
            PluginResponse::Done(output) => {
                assert_eq!(
                    output.code_utf8().unwrap(),
                    "<template>\n    <div>\n        <span />\n    </div>\n</template>\n"
                );
            }
            PluginResponse::Spawn(_) => panic!("vue plugin should not spawn child tasks"),
            PluginResponse::Error(error) => panic!("unexpected plugin error: {}", error.message),
        }
    }

    #[test]
    fn plugin_returns_original_source_in_editor_mode_on_incomplete_sfc() {
        let response = vue_plugin_run(reformat_api::PluginRequest {
            task: ResolvedTask {
                task: FormatTask {
                    task_id: 1,
                    parent_task_id: None,
                    slot: None,
                    language: "vue".into(),
                    mode: reformat_api::ExecutionMode::Editor,
                    filepath: Some("component.vue".into()),
                    source_ref: ContentRef {
                        content_id: 1,
                        start: 0,
                        end: 19,
                    },
                    options: serde_json::Value::Null,
                },
                source: b"<template><div></template>".to_vec(),
            },
            child_results: Vec::new(),
        });

        match response {
            PluginResponse::Done(output) => {
                assert_eq!(output.code_utf8().unwrap(), "<template><div></template>\n");
            }
            PluginResponse::Spawn(_) => panic!("vue plugin should not spawn child tasks"),
            PluginResponse::Error(error) => panic!("unexpected plugin error: {}", error.message),
        }
    }

    #[test]
    fn plugin_formats_valid_template_and_preserves_invalid_script_block_in_editor_mode() {
        let response = vue_plugin_run(reformat_api::PluginRequest {
            task: ResolvedTask {
                task: FormatTask {
                    task_id: 1,
                    parent_task_id: None,
                    slot: None,
                    language: "vue".into(),
                    mode: reformat_api::ExecutionMode::Editor,
                    filepath: Some("component.vue".into()),
                    source_ref: ContentRef {
                        content_id: 1,
                        start: 0,
                        end: 71,
                    },
                    options: serde_json::Value::Null,
                },
                source: b"<template><div><span /></div></template>\n<script>if (x { y()</script>"
                    .to_vec(),
            },
            child_results: Vec::new(),
        });

        match response {
            PluginResponse::Done(output) => {
                assert_eq!(
                    output.code_utf8().unwrap(),
                    "<template>\n  <div>\n    <span />\n  </div>\n</template>\n\n<script>if (x { y()</script>\n"
                );
            }
            PluginResponse::Spawn(_) => panic!("vue plugin should not spawn child tasks"),
            PluginResponse::Error(error) => panic!("unexpected plugin error: {}", error.message),
        }
    }
}
