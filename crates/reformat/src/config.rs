use std::path::{Path, PathBuf};

use reformat_core::formatter::{FormatConfig, IndentStyle, LineEnding};

struct ReformatFile {
    #[cfg_attr(not(test), allow(dead_code))]
    root: bool,
    sections: Vec<Section>,
}

struct Section {
    pattern: String,
    properties: Vec<(String, String)>,
}

// ---------------------------------------------------------------------------
// Public API
// ---------------------------------------------------------------------------

pub fn load_config(file_path: &Path) -> FormatConfig {
    let abs_path = std::fs::canonicalize(file_path).unwrap_or_else(|_| file_path.to_path_buf());
    let file_name = abs_path.file_name().and_then(|n| n.to_str()).unwrap_or("");

    let config_files = find_config_files(&abs_path);
    let mut config = FormatConfig::default();

    // config_files is ordered from farthest to closest
    for config_path in &config_files {
        if let Ok(rf) = parse_file(config_path) {
            let rel_path = relative_to_config_dir(&abs_path, config_path);
            for section in &rf.sections {
                if matches_glob(&rel_path, file_name, &section.pattern) {
                    let section_config = apply_properties(&section.properties);
                    config.merge(&section_config);
                }
            }
        }
    }

    config
}

pub fn load_config_from_str(file_path: &Path, config_path: &Path, content: &str) -> FormatConfig {
    let abs_path = std::fs::canonicalize(file_path).unwrap_or_else(|_| file_path.to_path_buf());
    let file_name = abs_path.file_name().and_then(|n| n.to_str()).unwrap_or("");
    let mut config = FormatConfig::default();
    let rf = parse_content(content);
    let rel_path = relative_to_config_dir(&abs_path, config_path);

    for section in &rf.sections {
        if matches_glob(&rel_path, file_name, &section.pattern) {
            let section_config = apply_properties(&section.properties);
            config.merge(&section_config);
        }
    }

    config
}

// ---------------------------------------------------------------------------
// File discovery
// ---------------------------------------------------------------------------

fn find_config_files(abs_path: &Path) -> Vec<PathBuf> {
    let mut configs = Vec::new();
    let mut current = abs_path.parent();

    while let Some(dir) = current {
        let config_path = dir.join(".reformat");
        if config_path.is_file() {
            configs.push(config_path);
            // Check root
            if let Ok(content) = std::fs::read_to_string(configs.last().unwrap()) {
                if is_root(&content) {
                    break;
                }
            }
        }
        current = dir.parent();
    }

    // Reverse: farthest first, closest last (closest wins on merge)
    configs.reverse();
    configs
}

fn is_root(content: &str) -> bool {
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('#') || trimmed.starts_with(';') || trimmed.is_empty() {
            continue;
        }
        // Stop at first section
        if trimmed.starts_with('[') {
            return false;
        }
        if let Some(eq) = trimmed.find('=') {
            let key = trimmed[..eq].trim();
            let value = trimmed[eq + 1..].trim();
            if key == "root" && value == "true" {
                return true;
            }
        }
    }
    false
}

fn relative_to_config_dir(abs_path: &Path, config_path: &Path) -> String {
    if let Some(config_dir) = config_path.parent() {
        if let Ok(rel) = abs_path.strip_prefix(config_dir) {
            return rel.to_string_lossy().replace('\\', "/");
        }
    }
    abs_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_string()
}

// ---------------------------------------------------------------------------
// INI parser
// ---------------------------------------------------------------------------

fn parse_file(path: &Path) -> Result<ReformatFile, ()> {
    let content = std::fs::read_to_string(path).map_err(|_| ())?;
    Ok(parse_content(&content))
}

fn parse_content(content: &str) -> ReformatFile {
    let mut root = false;
    let mut sections = Vec::new();
    let mut current: Option<Section> = None;

    for line in content.lines() {
        let trimmed = line.trim();

        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with(';') {
            continue;
        }

        // Section header
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            if let Some(s) = current.take() {
                sections.push(s);
            }
            let pattern = trimmed[1..trimmed.len() - 1].trim().to_string();
            current = Some(Section {
                pattern,
                properties: Vec::new(),
            });
            continue;
        }

        // key = value
        if let Some(eq) = trimmed.find('=') {
            let key = trimmed[..eq].trim().to_lowercase();
            let value = trimmed[eq + 1..].trim().to_lowercase();

            if current.is_none() {
                // Top-level property
                if key == "root" && value == "true" {
                    root = true;
                }
            } else if let Some(ref mut s) = current {
                s.properties.push((key, value));
            }
        }
    }

    if let Some(s) = current {
        sections.push(s);
    }

    ReformatFile { root, sections }
}

// ---------------------------------------------------------------------------
// Property mapping
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PropertyMetadata {
    pub section: &'static str,
    pub key: &'static str,
    pub value_doc: &'static str,
}

struct PropertySpec {
    metadata: PropertyMetadata,
    apply: fn(&str, &mut FormatConfig),
}

const COMMON_PROPERTY_SPECS: &[PropertySpec] = &[
    PropertySpec { metadata: PropertyMetadata { section: "通用", key: "indent_style", value_doc: "`space` | `tab`" }, apply: apply_indent_style },
    PropertySpec { metadata: PropertyMetadata { section: "通用", key: "indent_size", value_doc: "数字" }, apply: apply_indent_size },
    PropertySpec { metadata: PropertyMetadata { section: "通用", key: "tab_width", value_doc: "数字" }, apply: apply_tab_width },
    PropertySpec { metadata: PropertyMetadata { section: "通用", key: "end_of_line", value_doc: "`lf` | `crlf`" }, apply: apply_end_of_line },
    PropertySpec { metadata: PropertyMetadata { section: "通用", key: "trim_trailing_whitespace", value_doc: "`true` | `false`" }, apply: apply_trim_trailing_whitespace },
    PropertySpec { metadata: PropertyMetadata { section: "通用", key: "insert_final_newline", value_doc: "`true` | `false`" }, apply: apply_insert_final_newline },
    PropertySpec { metadata: PropertyMetadata { section: "通用", key: "max_line_length", value_doc: "数字 | `off`" }, apply: apply_max_line_length },
];

const ECMA_PROPERTY_SPECS: &[PropertySpec] = &[
    PropertySpec { metadata: PropertyMetadata { section: "JavaScript / TypeScript", key: "semicolons", value_doc: "`true` | `false`" }, apply: apply_semicolons },
    PropertySpec { metadata: PropertyMetadata { section: "JavaScript / TypeScript", key: "quote_style", value_doc: "`single` | `double`" }, apply: apply_quote_style },
    PropertySpec { metadata: PropertyMetadata { section: "JavaScript / TypeScript", key: "trailing_comma", value_doc: "`true` | `false` | `none` | `es5` | `all`" }, apply: apply_trailing_comma },
    PropertySpec { metadata: PropertyMetadata { section: "JavaScript / TypeScript", key: "arrow_parens", value_doc: "`true` | `false` | `always` | `avoid`" }, apply: apply_arrow_parens },
    PropertySpec { metadata: PropertyMetadata { section: "JavaScript / TypeScript", key: "jsx_bracket_same_line", value_doc: "`true` | `false`" }, apply: apply_jsx_bracket_same_line },
    PropertySpec { metadata: PropertyMetadata { section: "JavaScript / TypeScript", key: "bracket_spacing", value_doc: "`true` | `false`" }, apply: apply_bracket_spacing },
    PropertySpec { metadata: PropertyMetadata { section: "JavaScript / TypeScript", key: "object_curly_newline", value_doc: "`true` | `false`" }, apply: apply_object_curly_newline },
    PropertySpec { metadata: PropertyMetadata { section: "JavaScript / TypeScript", key: "array_bracket_newline", value_doc: "`true` | `false`" }, apply: apply_array_bracket_newline },
    PropertySpec { metadata: PropertyMetadata { section: "JavaScript / TypeScript", key: "quote_props", value_doc: "`as-needed` | `consistent` | `preserve`" }, apply: apply_quote_props },
    PropertySpec { metadata: PropertyMetadata { section: "JavaScript / TypeScript", key: "single_attribute_per_line", value_doc: "`true` | `false`" }, apply: apply_single_attribute_per_line },
    PropertySpec { metadata: PropertyMetadata { section: "JavaScript / TypeScript", key: "operator_linebreak", value_doc: "`before` | `after`" }, apply: apply_operator_linebreak },
    PropertySpec { metadata: PropertyMetadata { section: "JavaScript / TypeScript", key: "brace_style", value_doc: "`same-line` | `same_line` | `1tbs` | `next-line` | `next_line` | `allman` | `stroustrup`" }, apply: apply_brace_style },
    PropertySpec { metadata: PropertyMetadata { section: "JavaScript / TypeScript", key: "type_annotation_spacing", value_doc: "`true` | `false`" }, apply: apply_type_annotation_spacing },
];

const CSS_PROPERTY_SPECS: &[PropertySpec] = &[
    PropertySpec { metadata: PropertyMetadata { section: "CSS / SCSS / LESS", key: "property_sort", value_doc: "`alphabetical`" }, apply: apply_property_sort },
    PropertySpec { metadata: PropertyMetadata { section: "CSS / SCSS / LESS", key: "selector_combinator_spacing", value_doc: "`always` | `never`" }, apply: apply_selector_combinator_spacing },
    PropertySpec { metadata: PropertyMetadata { section: "CSS / SCSS / LESS", key: "color_case", value_doc: "`lower` | `upper`" }, apply: apply_color_case },
    PropertySpec { metadata: PropertyMetadata { section: "CSS / SCSS / LESS", key: "hex_short", value_doc: "`true` | `false`" }, apply: apply_hex_short },
    PropertySpec { metadata: PropertyMetadata { section: "CSS / SCSS / LESS", key: "newline_between_rules", value_doc: "`true` | `false`" }, apply: apply_newline_between_rules },
    PropertySpec { metadata: PropertyMetadata { section: "CSS / SCSS / LESS", key: "declaration_colon_space", value_doc: "`true` | `false`" }, apply: apply_css_declaration_colon_space },
    PropertySpec { metadata: PropertyMetadata { section: "CSS / SCSS / LESS", key: "single_line_rule", value_doc: "`true` | `false`" }, apply: apply_css_single_line_rule },
    PropertySpec { metadata: PropertyMetadata { section: "CSS / SCSS / LESS", key: "selector_list_newline", value_doc: "`true` | `false`" }, apply: apply_css_selector_list_newline },
    PropertySpec { metadata: PropertyMetadata { section: "CSS / SCSS / LESS", key: "value_list_newline", value_doc: "`true` | `false`" }, apply: apply_css_value_list_newline },
    PropertySpec { metadata: PropertyMetadata { section: "CSS / SCSS / LESS", key: "function_parentheses_space", value_doc: "`true` | `false`" }, apply: apply_css_function_parentheses_space },
    PropertySpec { metadata: PropertyMetadata { section: "CSS / SCSS / LESS", key: "css_quote_style", value_doc: "`single` | `double`" }, apply: apply_css_quote_style },
    PropertySpec { metadata: PropertyMetadata { section: "CSS / SCSS / LESS", key: "no_eol_semicolon", value_doc: "`true` | `false`" }, apply: apply_css_no_eol_semicolon },
    PropertySpec { metadata: PropertyMetadata { section: "CSS / SCSS / LESS", key: "color_function_notation", value_doc: "`modern` | `legacy`" }, apply: apply_css_color_function_notation },
    PropertySpec { metadata: PropertyMetadata { section: "CSS / SCSS / LESS", key: "shorthand_property", value_doc: "`true` | `false`" }, apply: apply_css_shorthand_property },
];

const HTML_PROPERTY_SPECS: &[PropertySpec] = &[
    PropertySpec { metadata: PropertyMetadata { section: "HTML", key: "html_attribute_wrap", value_doc: "`auto` | `always` | `never`" }, apply: apply_html_attribute_wrap },
    PropertySpec { metadata: PropertyMetadata { section: "HTML", key: "html_attribute_wrap_threshold", value_doc: "数字" }, apply: apply_html_attribute_wrap_threshold },
    PropertySpec { metadata: PropertyMetadata { section: "HTML", key: "html_void_style", value_doc: "`self-closing` | `self_closing` | `no-close` | `no_close`" }, apply: apply_html_void_style },
    PropertySpec { metadata: PropertyMetadata { section: "HTML", key: "html_quote_style", value_doc: "`single` | `double`" }, apply: apply_html_quote_style },
    PropertySpec { metadata: PropertyMetadata { section: "HTML", key: "html_indent_inner", value_doc: "`true` | `false`" }, apply: apply_html_indent_inner },
    PropertySpec { metadata: PropertyMetadata { section: "HTML", key: "html_indent_script_style", value_doc: "`true` | `false`" }, apply: apply_html_indent_script_style },
    PropertySpec { metadata: PropertyMetadata { section: "HTML", key: "html_single_line_element", value_doc: "`true` | `false`" }, apply: apply_html_single_line_element },
    PropertySpec { metadata: PropertyMetadata { section: "HTML", key: "html_sort_attributes", value_doc: "`true` | `false`" }, apply: apply_html_sort_attributes },
    PropertySpec { metadata: PropertyMetadata { section: "HTML", key: "html_self_closing_tag", value_doc: "`true` | `false`" }, apply: apply_html_self_closing_tag },
    PropertySpec { metadata: PropertyMetadata { section: "HTML", key: "html_blank_line_between_blocks", value_doc: "`true` | `false`" }, apply: apply_html_blank_line_between_blocks },
    PropertySpec { metadata: PropertyMetadata { section: "HTML", key: "html_max_attributes_per_line", value_doc: "数字" }, apply: apply_html_max_attributes_per_line },
];

const JSON_PROPERTY_SPECS: &[PropertySpec] = &[
    PropertySpec { metadata: PropertyMetadata { section: "JSON", key: "json_trailing_comma", value_doc: "`true` | `false`" }, apply: apply_json_trailing_comma },
    PropertySpec { metadata: PropertyMetadata { section: "JSON", key: "json_sort_keys", value_doc: "`true` | `false`" }, apply: apply_json_sort_keys },
    PropertySpec { metadata: PropertyMetadata { section: "JSON", key: "json_single_line_threshold", value_doc: "数字" }, apply: apply_json_single_line_threshold },
];

const YAML_PROPERTY_SPECS: &[PropertySpec] = &[
    PropertySpec { metadata: PropertyMetadata { section: "YAML", key: "yaml_quote_style", value_doc: "`preserve` | `single` | `double` | `plain`" }, apply: apply_yaml_quote_style },
    PropertySpec { metadata: PropertyMetadata { section: "YAML", key: "yaml_bracket_spacing", value_doc: "`true` | `false`" }, apply: apply_yaml_bracket_spacing },
    PropertySpec { metadata: PropertyMetadata { section: "YAML", key: "yaml_trailing_comma", value_doc: "`true` | `false`" }, apply: apply_yaml_trailing_comma },
    PropertySpec { metadata: PropertyMetadata { section: "YAML", key: "yaml_sort_keys", value_doc: "`true` | `false`" }, apply: apply_yaml_sort_keys },
    PropertySpec { metadata: PropertyMetadata { section: "YAML", key: "yaml_flow_sequence", value_doc: "`true` | `false`" }, apply: apply_yaml_flow_sequence },
    PropertySpec { metadata: PropertyMetadata { section: "YAML", key: "yaml_flow_mapping", value_doc: "`true` | `false`" }, apply: apply_yaml_flow_mapping },
    PropertySpec { metadata: PropertyMetadata { section: "YAML", key: "yaml_document_start", value_doc: "`true` | `false`" }, apply: apply_yaml_document_start },
    PropertySpec { metadata: PropertyMetadata { section: "YAML", key: "yaml_document_end", value_doc: "`true` | `false`" }, apply: apply_yaml_document_end },
];

const TOML_PROPERTY_SPECS: &[PropertySpec] = &[
    PropertySpec { metadata: PropertyMetadata { section: "TOML", key: "toml_trailing_comma", value_doc: "`true` | `false`" }, apply: apply_toml_trailing_comma },
    PropertySpec { metadata: PropertyMetadata { section: "TOML", key: "toml_sort_keys", value_doc: "`true` | `false`" }, apply: apply_toml_sort_keys },
    PropertySpec { metadata: PropertyMetadata { section: "TOML", key: "toml_inline_table_expand", value_doc: "`true` | `false`" }, apply: apply_toml_inline_table_expand },
    PropertySpec { metadata: PropertyMetadata { section: "TOML", key: "toml_array_auto_expand", value_doc: "`true` | `false`" }, apply: apply_toml_array_auto_expand },
    PropertySpec { metadata: PropertyMetadata { section: "TOML", key: "toml_array_auto_collapse", value_doc: "`true` | `false`" }, apply: apply_toml_array_auto_collapse },
    PropertySpec { metadata: PropertyMetadata { section: "TOML", key: "toml_compact_arrays", value_doc: "`true` | `false`" }, apply: apply_toml_compact_arrays },
    PropertySpec { metadata: PropertyMetadata { section: "TOML", key: "toml_blank_lines_between_tables", value_doc: "`true` | `false`" }, apply: apply_toml_blank_lines_between_tables },
];

const PYTHON_PROPERTY_SPECS: &[PropertySpec] = &[
    PropertySpec { metadata: PropertyMetadata { section: "Python", key: "python_quote_style", value_doc: "`single` | `double`" }, apply: apply_python_quote_style },
    PropertySpec { metadata: PropertyMetadata { section: "Python", key: "python_trailing_comma", value_doc: "`true` | `false`" }, apply: apply_python_trailing_comma },
    PropertySpec { metadata: PropertyMetadata { section: "Python", key: "python_magic_trailing_comma", value_doc: "`true` | `false`" }, apply: apply_python_magic_trailing_comma },
    PropertySpec { metadata: PropertyMetadata { section: "Python", key: "python_blank_lines_after_imports", value_doc: "数字" }, apply: apply_python_blank_lines_after_imports },
    PropertySpec { metadata: PropertyMetadata { section: "Python", key: "python_blank_lines_between_methods", value_doc: "数字" }, apply: apply_python_blank_lines_between_methods },
    PropertySpec { metadata: PropertyMetadata { section: "Python", key: "python_blank_lines_between_top_level", value_doc: "数字" }, apply: apply_python_blank_lines_between_top_level },
];

const INI_PROPERTY_SPECS: &[PropertySpec] = &[
    PropertySpec { metadata: PropertyMetadata { section: "INI", key: "ini_space_around_equals", value_doc: "`true` | `false`" }, apply: apply_ini_space_around_equals },
    PropertySpec { metadata: PropertyMetadata { section: "INI", key: "ini_sort_sections", value_doc: "`true` | `false`" }, apply: apply_ini_sort_sections },
    PropertySpec { metadata: PropertyMetadata { section: "INI", key: "ini_sort_keys", value_doc: "`true` | `false`" }, apply: apply_ini_sort_keys },
    PropertySpec { metadata: PropertyMetadata { section: "INI", key: "ini_blank_lines_between_sections", value_doc: "数字" }, apply: apply_ini_blank_lines_between_sections },
    PropertySpec { metadata: PropertyMetadata { section: "INI", key: "ini_comment_style", value_doc: "`semicolon` | `;` | `hash` | `#`" }, apply: apply_ini_comment_style },
];

const VUE_PROPERTY_SPECS: &[PropertySpec] = &[
    PropertySpec { metadata: PropertyMetadata { section: "Vue", key: "vue_indent_script_and_style", value_doc: "`true` | `false`" }, apply: apply_vue_indent_script_and_style },
    PropertySpec { metadata: PropertyMetadata { section: "Vue", key: "vue_component_order", value_doc: "`template-first` | `script-first`" }, apply: apply_vue_component_order },
    PropertySpec { metadata: PropertyMetadata { section: "Vue", key: "vue_block_spacing", value_doc: "`true` | `false`" }, apply: apply_vue_block_spacing },
];

const PROPERTY_GROUPS: &[&[PropertySpec]] = &[
    COMMON_PROPERTY_SPECS,
    ECMA_PROPERTY_SPECS,
    CSS_PROPERTY_SPECS,
    HTML_PROPERTY_SPECS,
    JSON_PROPERTY_SPECS,
    YAML_PROPERTY_SPECS,
    TOML_PROPERTY_SPECS,
    PYTHON_PROPERTY_SPECS,
    INI_PROPERTY_SPECS,
    VUE_PROPERTY_SPECS,
];

pub fn property_metadata() -> Vec<PropertyMetadata> {
    PROPERTY_GROUPS
        .iter()
        .flat_map(|group| group.iter().map(|spec| spec.metadata))
        .collect()
}

pub fn property_storage_key(key: &str) -> &str {
    match key {
        "declaration_colon_space" => "css_declaration_colon_space",
        "single_line_rule" => "css_single_line_rule",
        "selector_list_newline" => "css_selector_list_newline",
        "value_list_newline" => "css_value_list_newline",
        "function_parentheses_space" => "css_function_paren_space",
        "color_function_notation" => "css_color_function_notation",
        "no_eol_semicolon" => "css_no_eol_semicolon",
        "shorthand_property" => "css_shorthand_property",
        _ => key,
    }
}

pub fn property_cli_flags(key: &str) -> &'static [&'static str] {
    match key {
        "indent_style" => &["indent_style"],
        "indent_size" => &["indent_size"],
        "tab_width" => &["tab_width"],
        "end_of_line" => &["line_ending"],
        "trim_trailing_whitespace" => &["trim_trailing_whitespace", "no_trim_trailing_whitespace"],
        "insert_final_newline" => &["insert_final_newline", "no_insert_final_newline"],
        "max_line_length" => &["max_line_length"],

        "semicolons" => &["semicolons", "no_semicolons"],
        "quote_style" => &["quote_style"],
        "trailing_comma" => &["trailing_comma", "no_trailing_comma"],
        "arrow_parens" => &["arrow_parens", "no_arrow_parens"],
        "jsx_bracket_same_line" => &["jsx_bracket_same_line", "no_jsx_bracket_same_line"],
        "bracket_spacing" => &["bracket_spacing", "no_bracket_spacing"],
        "object_curly_newline" => &["object_curly_newline", "no_object_curly_newline"],
        "array_bracket_newline" => &["array_bracket_newline", "no_array_bracket_newline"],
        "quote_props" => &["quote_props"],
        "single_attribute_per_line" => &["single_attribute_per_line", "no_single_attribute_per_line"],
        "operator_linebreak" => &["operator_linebreak"],
        "brace_style" => &["brace_style"],
        "type_annotation_spacing" => &["type_annotation_spacing", "no_type_annotation_spacing"],

        "property_sort" => &["property_sort"],
        "selector_combinator_spacing" => &["selector_combinator_spacing"],
        "color_case" => &["color_case"],
        "hex_short" => &["hex_short", "no_hex_short"],
        "newline_between_rules" => &["newline_between_rules", "no_newline_between_rules"],
        "declaration_colon_space" => &["declaration_colon_space", "no_declaration_colon_space"],
        "single_line_rule" => &["single_line_rule", "no_single_line_rule"],
        "selector_list_newline" => &["selector_list_newline", "no_selector_list_newline"],
        "value_list_newline" => &["value_list_newline", "no_value_list_newline"],
        "function_parentheses_space" => &["function_parentheses_space", "no_function_parentheses_space"],
        "css_quote_style" => &["css_quote_style"],
        "no_eol_semicolon" => &["no_eol_semicolon", "eol_semicolon"],
        "color_function_notation" => &["color_function_notation"],
        "shorthand_property" => &["shorthand_property", "no_shorthand_property"],

        "json_trailing_comma" => &["json_trailing_comma", "no_json_trailing_comma"],
        "json_sort_keys" => &["json_sort_keys", "no_json_sort_keys"],
        "json_single_line_threshold" => &["json_single_line_threshold"],

        "html_attribute_wrap" => &["html_attribute_wrap"],
        "html_attribute_wrap_threshold" => &["html_attribute_wrap_threshold"],
        "html_void_style" => &["html_void_style"],
        "html_quote_style" => &["html_quote_style"],
        "html_indent_inner" => &["html_indent_inner", "no_html_indent_inner"],
        "html_indent_script_style" => &["html_indent_script_style", "no_html_indent_script_style"],
        "html_single_line_element" => &["html_single_line_element", "no_html_single_line_element"],
        "html_sort_attributes" => &["html_sort_attributes", "no_html_sort_attributes"],
        "html_self_closing_tag" => &["html_self_closing_tag", "no_html_self_closing_tag"],
        "html_blank_line_between_blocks" => &[
            "html_blank_line_between_blocks",
            "no_html_blank_line_between_blocks",
        ],
        "html_max_attributes_per_line" => &["html_max_attributes_per_line"],

        "yaml_quote_style" => &["yaml_quote_style"],
        "yaml_bracket_spacing" => &["yaml_bracket_spacing", "no_yaml_bracket_spacing"],
        "yaml_trailing_comma" => &["yaml_trailing_comma", "no_yaml_trailing_comma"],
        "yaml_sort_keys" => &["yaml_sort_keys", "no_yaml_sort_keys"],
        "yaml_flow_sequence" => &["yaml_flow_sequence", "no_yaml_flow_sequence"],
        "yaml_flow_mapping" => &["yaml_flow_mapping", "no_yaml_flow_mapping"],
        "yaml_document_start" => &["yaml_document_start", "no_yaml_document_start"],
        "yaml_document_end" => &["yaml_document_end", "no_yaml_document_end"],

        "toml_trailing_comma" => &["toml_trailing_comma", "no_toml_trailing_comma"],
        "toml_sort_keys" => &["toml_sort_keys", "no_toml_sort_keys"],
        "toml_inline_table_expand" => &["toml_inline_table_expand", "no_toml_inline_table_expand"],
        "toml_array_auto_expand" => &["toml_array_auto_expand", "no_toml_array_auto_expand"],
        "toml_array_auto_collapse" => &["toml_array_auto_collapse", "no_toml_array_auto_collapse"],
        "toml_compact_arrays" => &["toml_compact_arrays", "no_toml_compact_arrays"],
        "toml_blank_lines_between_tables" => &[
            "toml_blank_lines_between_tables",
            "no_toml_blank_lines_between_tables",
        ],

        "python_quote_style" => &["python_quote_style"],
        "python_trailing_comma" => &["python_trailing_comma", "no_python_trailing_comma"],
        "python_magic_trailing_comma" => &[
            "python_magic_trailing_comma",
            "no_python_magic_trailing_comma",
        ],
        "python_blank_lines_after_imports" => &["python_blank_lines_after_imports"],
        "python_blank_lines_between_methods" => &["python_blank_lines_between_methods"],
        "python_blank_lines_between_top_level" => &["python_blank_lines_between_top_level"],

        "ini_space_around_equals" => &["ini_space_around_equals", "no_ini_space_around_equals"],
        "ini_sort_sections" => &["ini_sort_sections", "no_ini_sort_sections"],
        "ini_sort_keys" => &["ini_sort_keys", "no_ini_sort_keys"],
        "ini_blank_lines_between_sections" => &["ini_blank_lines_between_sections"],
        "ini_comment_style" => &["ini_comment_style"],

        "vue_indent_script_and_style" => &[
            "vue_indent_script_and_style",
            "no_vue_indent_script_and_style",
        ],
        "vue_component_order" => &["vue_component_order"],
        "vue_block_spacing" => &["vue_block_spacing", "no_vue_block_spacing"],
        _ => &[],
    }
}

fn apply_properties(properties: &[(String, String)]) -> FormatConfig {
    let mut config = FormatConfig::default();

    for (key, value) in properties {
        apply_registered_property(key, value, &mut config);
    }

    config
}

fn apply_registered_property(key: &str, value: &str, config: &mut FormatConfig) {
    for group in PROPERTY_GROUPS {
        if let Some(spec) = group.iter().find(|spec| spec.metadata.key == key) {
            (spec.apply)(value, config);
            return;
        }
    }
}

fn set_language_bool(config: &mut FormatConfig, key: &str, value: &str) {
    if let Some(parsed) = parse_bool(value) {
        config.set_language_option(key, parsed.to_string());
    }
}

fn parse_bool(value: &str) -> Option<bool> {
    match value {
        "true" => Some(true),
        "false" => Some(false),
        _ => None,
    }
}

fn set_language_usize(config: &mut FormatConfig, key: &str, value: &str) {
    if let Ok(n) = value.parse::<usize>() {
        config.set_language_option(key, n.to_string());
    }
}

fn set_language_if_allowed(config: &mut FormatConfig, key: &str, value: &str, allowed: &[&str]) {
    if allowed.contains(&value) {
        config.set_language_option(key, value);
    }
}

fn set_language_mapped(config: &mut FormatConfig, key: &str, value: &str, mapped: &[(&str, &str)]) {
    if let Some((_, normalized)) = mapped.iter().find(|(candidate, _)| *candidate == value) {
        config.set_language_option(key, *normalized);
    }
}

fn apply_indent_style(value: &str, config: &mut FormatConfig) {
    config.indent_style = match value {
        "space" => Some(IndentStyle::Space),
        "tab" => Some(IndentStyle::Tab),
        _ => None,
    };
}

fn apply_indent_size(value: &str, config: &mut FormatConfig) {
    if value != "tab" {
        config.indent_size = value.parse::<usize>().ok();
    }
}

fn apply_tab_width(value: &str, config: &mut FormatConfig) {
    config.tab_width = value.parse::<usize>().ok();
}

fn apply_end_of_line(value: &str, config: &mut FormatConfig) {
    config.line_ending = match value {
        "lf" => Some(LineEnding::Lf),
        "crlf" => Some(LineEnding::CrLf),
        _ => None,
    };
}

fn apply_trim_trailing_whitespace(value: &str, config: &mut FormatConfig) {
    config.trim_trailing_whitespace = parse_bool(value);
}

fn apply_insert_final_newline(value: &str, config: &mut FormatConfig) {
    config.insert_final_newline = parse_bool(value);
}

fn apply_max_line_length(value: &str, config: &mut FormatConfig) {
    if value == "off" {
        config.max_line_length = Some(0);
    } else {
        config.max_line_length = value.parse::<usize>().ok();
    }
}

fn apply_semicolons(value: &str, config: &mut FormatConfig) {
    set_language_bool(config, "semicolons", value);
}

fn apply_quote_style(value: &str, config: &mut FormatConfig) {
    set_language_if_allowed(config, "quote_style", value, &["single", "double"]);
}

fn apply_trailing_comma(value: &str, config: &mut FormatConfig) {
    if let Some((_, normalized)) = [("none", "false"), ("es5", "true"), ("all", "true")]
        .iter()
        .find(|(candidate, _)| *candidate == value)
    {
        config.set_language_option("trailing_comma", *normalized);
    } else {
        set_language_bool(config, "trailing_comma", value);
    }
}

fn apply_arrow_parens(value: &str, config: &mut FormatConfig) {
    if let Some((_, normalized)) = [("always", "true"), ("avoid", "false")]
        .iter()
        .find(|(candidate, _)| *candidate == value)
    {
        config.set_language_option("arrow_parens", *normalized);
    } else {
        set_language_bool(config, "arrow_parens", value);
    }
}

fn apply_jsx_bracket_same_line(value: &str, config: &mut FormatConfig) {
    set_language_bool(config, "jsx_bracket_same_line", value);
}

fn apply_bracket_spacing(value: &str, config: &mut FormatConfig) {
    set_language_bool(config, "bracket_spacing", value);
}

fn apply_object_curly_newline(value: &str, config: &mut FormatConfig) {
    set_language_bool(config, "object_curly_newline", value);
}

fn apply_array_bracket_newline(value: &str, config: &mut FormatConfig) {
    set_language_bool(config, "array_bracket_newline", value);
}

fn apply_quote_props(value: &str, config: &mut FormatConfig) {
    set_language_mapped(
        config,
        "quote_props",
        value,
        &[
            ("as-needed", "as-needed"),
            ("as_needed", "as-needed"),
            ("consistent", "consistent"),
            ("preserve", "preserve"),
        ],
    );
}

fn apply_single_attribute_per_line(value: &str, config: &mut FormatConfig) {
    set_language_bool(config, "single_attribute_per_line", value);
}

fn apply_operator_linebreak(value: &str, config: &mut FormatConfig) {
    set_language_if_allowed(config, "operator_linebreak", value, &["before", "after"]);
}

fn apply_brace_style(value: &str, config: &mut FormatConfig) {
    set_language_mapped(
        config,
        "brace_style",
        value,
        &[
            ("same_line", "same-line"),
            ("same-line", "same-line"),
            ("1tbs", "same-line"),
            ("next_line", "next-line"),
            ("next-line", "next-line"),
            ("allman", "next-line"),
            ("stroustrup", "stroustrup"),
        ],
    );
}

fn apply_type_annotation_spacing(value: &str, config: &mut FormatConfig) {
    set_language_bool(config, "type_annotation_spacing", value);
}

fn apply_property_sort(value: &str, config: &mut FormatConfig) {
    if value == "alphabetical" {
        config.set_language_option("property_sort", "alphabetical");
    }
}

fn apply_selector_combinator_spacing(value: &str, config: &mut FormatConfig) {
    set_language_if_allowed(config, "selector_combinator_spacing", value, &["always", "never"]);
}

fn apply_color_case(value: &str, config: &mut FormatConfig) {
    set_language_if_allowed(config, "color_case", value, &["lower", "upper"]);
}

fn apply_hex_short(value: &str, config: &mut FormatConfig) {
    set_language_bool(config, "hex_short", value);
}

fn apply_newline_between_rules(value: &str, config: &mut FormatConfig) {
    set_language_bool(config, "newline_between_rules", value);
}

fn apply_css_declaration_colon_space(value: &str, config: &mut FormatConfig) {
    set_language_bool(config, "css_declaration_colon_space", value);
}

fn apply_css_single_line_rule(value: &str, config: &mut FormatConfig) {
    set_language_bool(config, "css_single_line_rule", value);
}

fn apply_css_selector_list_newline(value: &str, config: &mut FormatConfig) {
    set_language_bool(config, "css_selector_list_newline", value);
}

fn apply_css_value_list_newline(value: &str, config: &mut FormatConfig) {
    set_language_bool(config, "css_value_list_newline", value);
}

fn apply_css_function_parentheses_space(value: &str, config: &mut FormatConfig) {
    set_language_bool(config, "css_function_paren_space", value);
}

fn apply_css_quote_style(value: &str, config: &mut FormatConfig) {
    set_language_if_allowed(config, "css_quote_style", value, &["single", "double"]);
}

fn apply_css_no_eol_semicolon(value: &str, config: &mut FormatConfig) {
    set_language_bool(config, "css_no_eol_semicolon", value);
}

fn apply_css_color_function_notation(value: &str, config: &mut FormatConfig) {
    set_language_if_allowed(config, "css_color_function_notation", value, &["modern", "legacy"]);
}

fn apply_css_shorthand_property(value: &str, config: &mut FormatConfig) {
    set_language_bool(config, "css_shorthand_property", value);
}

fn apply_html_attribute_wrap(value: &str, config: &mut FormatConfig) {
    set_language_if_allowed(config, "html_attribute_wrap", value, &["auto", "always", "never"]);
}

fn apply_html_attribute_wrap_threshold(value: &str, config: &mut FormatConfig) {
    set_language_usize(config, "html_attribute_wrap_threshold", value);
}

fn apply_json_trailing_comma(value: &str, config: &mut FormatConfig) {
    set_language_bool(config, "json_trailing_comma", value);
}

fn apply_json_sort_keys(value: &str, config: &mut FormatConfig) {
    set_language_bool(config, "json_sort_keys", value);
}

fn apply_json_single_line_threshold(value: &str, config: &mut FormatConfig) {
    set_language_usize(config, "json_single_line_threshold", value);
}

fn apply_html_void_style(value: &str, config: &mut FormatConfig) {
    set_language_mapped(
        config,
        "html_void_style",
        value,
        &[("self-closing", "self-closing"), ("self_closing", "self-closing"), ("no-close", "no-close"), ("no_close", "no-close")],
    );
}

fn apply_html_quote_style(value: &str, config: &mut FormatConfig) {
    set_language_if_allowed(config, "html_quote_style", value, &["single", "double"]);
}

fn apply_html_indent_inner(value: &str, config: &mut FormatConfig) {
    set_language_bool(config, "html_indent_inner", value);
}

fn apply_html_indent_script_style(value: &str, config: &mut FormatConfig) {
    set_language_bool(config, "html_indent_script_style", value);
}

fn apply_html_single_line_element(value: &str, config: &mut FormatConfig) {
    set_language_bool(config, "html_single_line_element", value);
}

fn apply_html_sort_attributes(value: &str, config: &mut FormatConfig) {
    set_language_bool(config, "html_sort_attributes", value);
}

fn apply_html_self_closing_tag(value: &str, config: &mut FormatConfig) {
    set_language_bool(config, "html_self_closing_tag", value);
}

fn apply_html_blank_line_between_blocks(value: &str, config: &mut FormatConfig) {
    set_language_bool(config, "html_blank_line_between_blocks", value);
}

fn apply_html_max_attributes_per_line(value: &str, config: &mut FormatConfig) {
    set_language_usize(config, "html_max_attributes_per_line", value);
}

fn apply_yaml_quote_style(value: &str, config: &mut FormatConfig) {
    set_language_if_allowed(config, "yaml_quote_style", value, &["preserve", "single", "double", "plain"]);
}

fn apply_yaml_bracket_spacing(value: &str, config: &mut FormatConfig) {
    set_language_bool(config, "yaml_bracket_spacing", value);
}

fn apply_yaml_trailing_comma(value: &str, config: &mut FormatConfig) {
    set_language_bool(config, "yaml_trailing_comma", value);
}

fn apply_yaml_sort_keys(value: &str, config: &mut FormatConfig) {
    set_language_bool(config, "yaml_sort_keys", value);
}

fn apply_yaml_flow_sequence(value: &str, config: &mut FormatConfig) {
    set_language_bool(config, "yaml_flow_sequence", value);
}

fn apply_yaml_flow_mapping(value: &str, config: &mut FormatConfig) {
    set_language_bool(config, "yaml_flow_mapping", value);
}

fn apply_yaml_document_start(value: &str, config: &mut FormatConfig) {
    set_language_bool(config, "yaml_document_start", value);
}

fn apply_yaml_document_end(value: &str, config: &mut FormatConfig) {
    set_language_bool(config, "yaml_document_end", value);
}

fn apply_toml_trailing_comma(value: &str, config: &mut FormatConfig) {
    set_language_bool(config, "toml_trailing_comma", value);
}

fn apply_toml_sort_keys(value: &str, config: &mut FormatConfig) {
    set_language_bool(config, "toml_sort_keys", value);
}

fn apply_toml_inline_table_expand(value: &str, config: &mut FormatConfig) {
    set_language_bool(config, "toml_inline_table_expand", value);
}

fn apply_toml_array_auto_expand(value: &str, config: &mut FormatConfig) {
    set_language_bool(config, "toml_array_auto_expand", value);
}

fn apply_toml_array_auto_collapse(value: &str, config: &mut FormatConfig) {
    set_language_bool(config, "toml_array_auto_collapse", value);
}

fn apply_toml_compact_arrays(value: &str, config: &mut FormatConfig) {
    set_language_bool(config, "toml_compact_arrays", value);
}

fn apply_toml_blank_lines_between_tables(value: &str, config: &mut FormatConfig) {
    set_language_bool(config, "toml_blank_lines_between_tables", value);
}

fn apply_python_quote_style(value: &str, config: &mut FormatConfig) {
    set_language_if_allowed(config, "python_quote_style", value, &["single", "double"]);
}

fn apply_python_trailing_comma(value: &str, config: &mut FormatConfig) {
    set_language_bool(config, "python_trailing_comma", value);
}

fn apply_python_magic_trailing_comma(value: &str, config: &mut FormatConfig) {
    set_language_bool(config, "python_magic_trailing_comma", value);
}

fn apply_python_blank_lines_after_imports(value: &str, config: &mut FormatConfig) {
    set_language_usize(config, "python_blank_lines_after_imports", value);
}

fn apply_python_blank_lines_between_methods(value: &str, config: &mut FormatConfig) {
    set_language_usize(config, "python_blank_lines_between_methods", value);
}

fn apply_python_blank_lines_between_top_level(value: &str, config: &mut FormatConfig) {
    set_language_usize(config, "python_blank_lines_between_top_level", value);
}

fn apply_ini_space_around_equals(value: &str, config: &mut FormatConfig) {
    set_language_bool(config, "ini_space_around_equals", value);
}

fn apply_ini_sort_sections(value: &str, config: &mut FormatConfig) {
    set_language_bool(config, "ini_sort_sections", value);
}

fn apply_ini_sort_keys(value: &str, config: &mut FormatConfig) {
    set_language_bool(config, "ini_sort_keys", value);
}

fn apply_ini_blank_lines_between_sections(value: &str, config: &mut FormatConfig) {
    set_language_usize(config, "ini_blank_lines_between_sections", value);
}

fn apply_ini_comment_style(value: &str, config: &mut FormatConfig) {
    set_language_mapped(
        config,
        "ini_comment_style",
        value,
        &[("semicolon", "semicolon"), (";", "semicolon"), ("hash", "hash"), ("#", "hash")],
    );
}

fn apply_vue_indent_script_and_style(value: &str, config: &mut FormatConfig) {
    set_language_bool(config, "vue_indent_script_and_style", value);
}

fn apply_vue_component_order(value: &str, config: &mut FormatConfig) {
    set_language_mapped(
        config,
        "vue_component_order",
        value,
        &[
            ("template-first", "template-first"),
            ("template_first", "template-first"),
            ("script-first", "script-first"),
            ("script_first", "script-first"),
        ],
    );
}

fn apply_vue_block_spacing(value: &str, config: &mut FormatConfig) {
    set_language_bool(config, "vue_block_spacing", value);
}

// ---------------------------------------------------------------------------
// Glob matching
// ---------------------------------------------------------------------------

fn matches_glob(rel_path: &str, file_name: &str, pattern: &str) -> bool {
    // If pattern contains '/', match against relative path from config dir
    // Otherwise match against basename only
    let text = if pattern.contains('/') {
        rel_path
    } else {
        file_name
    };

    // Handle brace expansion
    if let Some(start) = pattern.find('{') {
        if let Some(end) = pattern[start..].find('}') {
            let end = start + end;
            let prefix = &pattern[..start];
            let suffix = &pattern[end + 1..];
            let choices = &pattern[start + 1..end];
            return choices.split(',').any(|choice| {
                let expanded = format!("{}{}{}", prefix, choice.trim(), suffix);
                matches_glob(rel_path, file_name, &expanded)
            });
        }
    }

    let text_chars: Vec<char> = text.chars().collect();
    let pat_chars: Vec<char> = pattern.chars().collect();
    glob_match(&text_chars, 0, &pat_chars, 0)
}

fn glob_match(text: &[char], ti: usize, pat: &[char], pi: usize) -> bool {
    // Both exhausted
    if pi >= pat.len() {
        return ti >= text.len();
    }

    // Pattern not exhausted but text is — remaining must be all *
    if ti >= text.len() {
        let mut p = pi;
        while p < pat.len() {
            if pat[p] != '*' {
                return false;
            }
            p += 1;
        }
        return true;
    }

    match pat[pi] {
        '*' => {
            // Check for **
            if pi + 1 < pat.len() && pat[pi + 1] == '*' {
                // ** matches any character including /
                // Skip additional * chars
                let mut np = pi + 2;
                while np < pat.len() && pat[np] == '*' {
                    np += 1;
                }
                // If ** is followed by /, skip it
                if np < pat.len() && pat[np] == '/' {
                    np += 1;
                }
                // Try matching from every position
                for i in ti..=text.len() {
                    if glob_match(text, i, pat, np) {
                        return true;
                    }
                }
                false
            } else {
                // * matches any character except /
                // Try matching 0 or more non-/ characters
                let mut i = ti;
                loop {
                    if glob_match(text, i, pat, pi + 1) {
                        return true;
                    }
                    if i >= text.len() || text[i] == '/' {
                        break;
                    }
                    i += 1;
                }
                false
            }
        }
        '?' => {
            // Match any single character except /
            if text[ti] != '/' {
                glob_match(text, ti + 1, pat, pi + 1)
            } else {
                false
            }
        }
        '[' => {
            // Find closing ]
            let mut end = pi + 1;
            if end < pat.len() && pat[end] == '!' {
                end += 1;
            }
            while end < pat.len() && pat[end] != ']' {
                end += 1;
            }
            if end >= pat.len() {
                // No closing bracket, treat [ as literal
                return text[ti] == '[' && glob_match(text, ti + 1, pat, pi + 1);
            }

            let negate = pi + 1 < pat.len() && pat[pi + 1] == '!';
            let class_start = if negate { pi + 2 } else { pi + 1 };
            let class = &pat[class_start..end];

            let ch = text[ti];
            let mut matched = false;
            let mut ci = 0;
            while ci < class.len() {
                if ci + 2 < class.len() && class[ci + 1] == '-' {
                    // Range: a-z
                    if ch >= class[ci] && ch <= class[ci + 2] {
                        matched = true;
                    }
                    ci += 3;
                } else {
                    if ch == class[ci] {
                        matched = true;
                    }
                    ci += 1;
                }
            }

            if negate {
                matched = !matched;
            }

            if matched {
                glob_match(text, ti + 1, pat, end + 1)
            } else {
                false
            }
        }
        c => {
            if text[ti] == c {
                glob_match(text, ti + 1, pat, pi + 1)
            } else {
                false
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use reformat_core::formatter::IndentStyle;
    use std::time::{SystemTime, UNIX_EPOCH};
    use std::{fs, path::PathBuf};

    fn make_temp_dir(name: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let mut dir = std::env::temp_dir();
        dir.push(format!("reformat_test_{}_{}", name, nanos));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn configuration_reference_doc() -> String {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .parent()
            .unwrap()
            .to_path_buf();
        fs::read_to_string(root.join("docs/2.reference/02.configuration-reference.md")).unwrap()
    }

    fn cli_source() -> String {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).to_path_buf();
        fs::read_to_string(root.join("src/main.rs")).unwrap()
    }

    // -- Glob matching tests --

    #[test]
    fn test_glob_star() {
        assert!(matches_glob("foo.js", "foo.js", "*.js"));
        assert!(!matches_glob("foo.ts", "foo.ts", "*.js"));
        assert!(matches_glob("bar.js", "bar.js", "*.js"));
    }

    #[test]
    fn test_glob_star_all() {
        assert!(matches_glob("foo.js", "foo.js", "*"));
        assert!(matches_glob("bar.py", "bar.py", "*"));
        assert!(matches_glob("Makefile", "Makefile", "*"));
    }

    #[test]
    fn test_glob_brace() {
        assert!(matches_glob("foo.js", "foo.js", "*.{js,ts}"));
        assert!(matches_glob("foo.ts", "foo.ts", "*.{js,ts}"));
        assert!(!matches_glob("foo.py", "foo.py", "*.{js,ts}"));
        assert!(matches_glob("foo.tsx", "foo.tsx", "*.{js,jsx,ts,tsx}"));
    }

    #[test]
    fn test_glob_question() {
        assert!(matches_glob("a.js", "a.js", "?.js"));
        assert!(!matches_glob("ab.js", "ab.js", "?.js"));
    }

    #[test]
    fn test_glob_bracket() {
        assert!(matches_glob("Makefile", "Makefile", "[Mm]akefile"));
        assert!(matches_glob("makefile", "makefile", "[Mm]akefile"));
        assert!(!matches_glob("Aakefile", "Aakefile", "[Mm]akefile"));
    }

    #[test]
    fn test_glob_negated_bracket() {
        assert!(!matches_glob("1foo", "1foo", "[!0-9]*"));
        assert!(matches_glob("afoo", "afoo", "[!0-9]*"));
    }

    #[test]
    fn test_glob_exact() {
        assert!(matches_glob("Makefile", "Makefile", "Makefile"));
        assert!(!matches_glob("makefile", "makefile", "Makefile"));
    }

    #[test]
    fn test_glob_double_star() {
        assert!(matches_glob("src/foo.js", "foo.js", "src/**/*.js"));
        assert!(matches_glob("src/a/b/foo.js", "foo.js", "src/**/*.js"));
        assert!(!matches_glob("lib/foo.js", "foo.js", "src/**/*.js"));
    }

    // -- Parser tests --

    #[test]
    fn test_parse_basic() {
        let content = "\
root = true

[*]
indent_style = space
indent_size = 2

[*.py]
indent_size = 4
";
        let rf = parse_content(content);
        assert!(rf.root);
        assert_eq!(rf.sections.len(), 2);
        assert_eq!(rf.sections[0].pattern, "*");
        assert_eq!(rf.sections[0].properties.len(), 2);
        assert_eq!(rf.sections[1].pattern, "*.py");
        assert_eq!(rf.sections[1].properties.len(), 1);
    }

    #[test]
    fn test_parse_root() {
        let with_root = "root = true\n[*]\nindent_size = 2\n";
        let without_root = "[*]\nindent_size = 2\n";

        assert!(parse_content(with_root).root);
        assert!(!parse_content(without_root).root);
    }

    #[test]
    fn test_parse_comments() {
        let content = "\
# This is a comment
; This is also a comment
[*]
# Another comment
indent_size = 2
";
        let rf = parse_content(content);
        assert_eq!(rf.sections.len(), 1);
        assert_eq!(rf.sections[0].properties.len(), 1);
    }

    // -- Property mapping tests --

    #[test]
    fn test_property_indent_style() {
        let props = vec![("indent_style".to_string(), "tab".to_string())];
        let config = apply_properties(&props);
        assert_eq!(config.indent_style, Some(IndentStyle::Tab));

        let props = vec![("indent_style".to_string(), "space".to_string())];
        let config = apply_properties(&props);
        assert_eq!(config.indent_style, Some(IndentStyle::Space));
    }

    #[test]
    fn test_property_metadata_is_documented() {
        let doc = configuration_reference_doc();

        for metadata in property_metadata() {
            let section_header = format!("## {}", metadata.section);
            assert!(
                doc.contains(&section_header),
                "missing section header in configuration reference: {}",
                metadata.section
            );

            let entry = format!("- `{}`: {}", metadata.key, metadata.value_doc);
            assert!(
                doc.contains(&entry),
                "missing config reference entry: {}",
                entry
            );
        }
    }

    #[test]
    fn test_property_metadata_is_mapped_to_cli_flags() {
        let cli = cli_source();

        for metadata in property_metadata() {
            let flags = property_cli_flags(metadata.key);
            assert!(
                !flags.is_empty(),
                "missing CLI flag metadata for config key: {}",
                metadata.key
            );

            for flag in flags {
                let field = format!("{flag}:");
                assert!(
                    cli.contains(&field),
                    "missing CLI field for config key {} -> {}",
                    metadata.key,
                    flag
                );
            }
        }
    }

    #[test]
    fn test_property_indent_size() {
        let props = vec![("indent_size".to_string(), "4".to_string())];
        let config = apply_properties(&props);
        assert_eq!(config.indent_size, Some(4));
    }

    #[test]
    fn test_property_end_of_line() {
        let props = vec![("end_of_line".to_string(), "crlf".to_string())];
        let config = apply_properties(&props);
        assert_eq!(config.line_ending, Some(LineEnding::CrLf));

        let props = vec![("end_of_line".to_string(), "lf".to_string())];
        let config = apply_properties(&props);
        assert_eq!(config.line_ending, Some(LineEnding::Lf));
    }

    #[test]
    fn test_property_booleans() {
        let props = vec![("semicolons".to_string(), "false".to_string())];
        let config = apply_properties(&props);
        assert_eq!(config.language_option("semicolons"), Some("false"));

        let props = vec![("trim_trailing_whitespace".to_string(), "true".to_string())];
        let config = apply_properties(&props);
        assert_eq!(config.trim_trailing_whitespace, Some(true));

        let props = vec![("insert_final_newline".to_string(), "false".to_string())];
        let config = apply_properties(&props);
        assert_eq!(config.insert_final_newline, Some(false));
    }

    #[test]
    fn test_property_quote_style() {
        let props = vec![("quote_style".to_string(), "single".to_string())];
        let config = apply_properties(&props);
        assert_eq!(config.language_option("quote_style"), Some("single"));

        let props = vec![("quote_style".to_string(), "double".to_string())];
        let config = apply_properties(&props);
        assert_eq!(config.language_option("quote_style"), Some("double"));
    }

    #[test]
    fn test_property_max_line_length() {
        let props = vec![("max_line_length".to_string(), "80".to_string())];
        let config = apply_properties(&props);
        assert_eq!(config.max_line_length, Some(80));

        let props = vec![("max_line_length".to_string(), "off".to_string())];
        let config = apply_properties(&props);
        assert_eq!(config.max_line_length, Some(0));
    }

    #[test]
    fn test_property_trailing_comma_variants() {
        let props = vec![("trailing_comma".to_string(), "none".to_string())];
        let config = apply_properties(&props);
        assert_eq!(config.language_option("trailing_comma"), Some("false"));

        let props = vec![("trailing_comma".to_string(), "es5".to_string())];
        let config = apply_properties(&props);
        assert_eq!(config.language_option("trailing_comma"), Some("true"));

        let props = vec![("trailing_comma".to_string(), "all".to_string())];
        let config = apply_properties(&props);
        assert_eq!(config.language_option("trailing_comma"), Some("true"));
    }

    #[test]
    fn test_property_arrow_parens_variants() {
        let props = vec![("arrow_parens".to_string(), "always".to_string())];
        let config = apply_properties(&props);
        assert_eq!(config.language_option("arrow_parens"), Some("true"));

        let props = vec![("arrow_parens".to_string(), "avoid".to_string())];
        let config = apply_properties(&props);
        assert_eq!(config.language_option("arrow_parens"), Some("false"));
    }

    #[test]
    fn test_property_jsx_bracket_same_line() {
        let props = vec![("jsx_bracket_same_line".to_string(), "true".to_string())];
        let config = apply_properties(&props);
        assert_eq!(config.language_option("jsx_bracket_same_line"), Some("true"));
    }

    #[test]
    fn test_property_property_sort() {
        let props = vec![("property_sort".to_string(), "alphabetical".to_string())];
        let config = apply_properties(&props);
        assert_eq!(config.language_option("property_sort"), Some("alphabetical"));
    }

    #[test]
    fn test_property_selector_combinator_spacing() {
        let props = vec![(
            "selector_combinator_spacing".to_string(),
            "never".to_string(),
        )];
        let config = apply_properties(&props);
        assert_eq!(config.language_option("selector_combinator_spacing"), Some("never"));
    }

    #[test]
    fn test_property_color_case() {
        let props = vec![("color_case".to_string(), "upper".to_string())];
        let config = apply_properties(&props);
        assert_eq!(config.language_option("color_case"), Some("upper"));
    }

    #[test]
    fn test_property_hex_short() {
        let props = vec![("hex_short".to_string(), "false".to_string())];
        let config = apply_properties(&props);
        assert_eq!(config.language_option("hex_short"), Some("false"));
    }

    #[test]
    fn test_property_newline_between_rules() {
        let props = vec![("newline_between_rules".to_string(), "true".to_string())];
        let config = apply_properties(&props);
        assert_eq!(config.language_option("newline_between_rules"), Some("true"));
    }

    #[test]
    fn test_property_html_attribute_wrap() {
        let props = vec![("html_attribute_wrap".to_string(), "always".to_string())];
        let config = apply_properties(&props);
        assert_eq!(config.language_option("html_attribute_wrap"), Some("always"));
    }

    #[test]
    fn test_property_html_attribute_wrap_threshold() {
        let props = vec![("html_attribute_wrap_threshold".to_string(), "3".to_string())];
        let config = apply_properties(&props);
        assert_eq!(config.language_option("html_attribute_wrap_threshold"), Some("3"));
    }

    // -- Merge tests --

    #[test]
    fn test_config_merge() {
        let mut base = FormatConfig::default();
        base.indent_size = Some(2);
        base.set_language_option("semicolons", "true");

        let other = FormatConfig {
            indent_size: Some(4),
            ..FormatConfig::default()
        };

        base.merge(&other);
        assert_eq!(base.indent_size, Some(4));
        assert_eq!(base.language_option("semicolons"), Some("true")); // Not overridden
    }

    #[test]
    fn test_config_merge_none_no_override() {
        let mut base = FormatConfig::default();
        base.indent_size = Some(2);
        base.set_language_option("quote_style", "single");

        let other = FormatConfig::default(); // All None

        base.merge(&other);
        assert_eq!(base.indent_size, Some(2));
        assert_eq!(base.language_option("quote_style"), Some("single"));
    }

    // -- Section matching tests --

    #[test]
    fn test_section_matching() {
        let content = "\
[*]
indent_size = 2

[*.py]
indent_size = 4

[*.{js,ts}]
semicolons = true
";
        let rf = parse_content(content);

        // Simulate matching for a .py file
        let mut config = FormatConfig::default();
        for section in &rf.sections {
            if matches_glob("test.py", "test.py", &section.pattern) {
                let sc = apply_properties(&section.properties);
                config.merge(&sc);
            }
        }
        assert_eq!(config.indent_size, Some(4)); // [*.py] overrides [*]

        // Simulate matching for a .js file
        let mut config = FormatConfig::default();
        for section in &rf.sections {
            if matches_glob("test.js", "test.js", &section.pattern) {
                let sc = apply_properties(&section.properties);
                config.merge(&sc);
            }
        }
        assert_eq!(config.indent_size, Some(2)); // From [*]
        assert_eq!(config.language_option("semicolons"), Some("true")); // From [*.{js,ts}]
    }

    #[test]
    fn test_values_case_insensitive() {
        let content = "\
[*]
indent_style = SPACE
end_of_line = CRLF
semicolons = TRUE
";
        let rf = parse_content(content);
        let config = apply_properties(&rf.sections[0].properties);
        assert_eq!(config.indent_style, Some(IndentStyle::Space));
        assert_eq!(config.line_ending, Some(LineEnding::CrLf));
        assert_eq!(config.language_option("semicolons"), Some("true"));
    }

    #[test]
    fn test_load_config_merges_near_over_far() {
        let root = make_temp_dir("merge_order");
        let parent = root.join("parent");
        let child = parent.join("child");
        fs::create_dir_all(&child).unwrap();

        fs::write(parent.join(".reformat"), "[*]\nindent_size = 2\n").unwrap();
        fs::write(child.join(".reformat"), "[*.js]\nindent_size = 4\n").unwrap();

        let target = child.join("demo.js");
        fs::write(&target, "const x = 1;").unwrap();

        let config = load_config(&target);
        assert_eq!(config.indent_size, Some(4));
    }

    // -- New config property parsing tests --

    #[test]
    fn test_property_bracket_spacing() {
        let props = vec![("bracket_spacing".to_string(), "false".to_string())];
        let config = apply_properties(&props);
        assert_eq!(config.language_option("bracket_spacing"), Some("false"));
    }

    #[test]
    fn test_property_brace_style() {
        let p = |v: &str| apply_properties(&[("brace_style".to_string(), v.to_string())]).language_option("brace_style").map(str::to_string);
        assert_eq!(p("1tbs"), Some("same-line".to_string()));
        assert_eq!(p("same-line"), Some("same-line".to_string()));
        assert_eq!(p("allman"), Some("next-line".to_string()));
        assert_eq!(p("stroustrup"), Some("stroustrup".to_string()));
    }

    #[test]
    fn test_property_quote_props() {
        let p = |v: &str| apply_properties(&[("quote_props".to_string(), v.to_string())]).language_option("quote_props").map(str::to_string);
        assert_eq!(p("as-needed"), Some("as-needed".to_string()));
        assert_eq!(p("consistent"), Some("consistent".to_string()));
        assert_eq!(p("preserve"), Some("preserve".to_string()));
    }

    #[test]
    fn test_property_operator_linebreak() {
        let p = |v: &str| apply_properties(&[("operator_linebreak".to_string(), v.to_string())]).language_option("operator_linebreak").map(str::to_string);
        assert_eq!(p("before"), Some("before".to_string()));
        assert_eq!(p("after"), Some("after".to_string()));
    }

    #[test]
    fn test_property_type_annotation_spacing() {
        let props = vec![("type_annotation_spacing".to_string(), "false".to_string())];
        let config = apply_properties(&props);
        assert_eq!(config.language_option("type_annotation_spacing"), Some("false"));
    }

    #[test]
    fn test_property_css_new_fields() {
        let props = vec![
            ("declaration_colon_space".to_string(), "false".to_string()),
            ("single_line_rule".to_string(), "true".to_string()),
            ("selector_list_newline".to_string(), "false".to_string()),
            ("color_function_notation".to_string(), "legacy".to_string()),
        ];
        let config = apply_properties(&props);
        assert_eq!(config.language_option("css_declaration_colon_space"), Some("false"));
        assert_eq!(config.language_option("css_single_line_rule"), Some("true"));
        assert_eq!(config.language_option("css_selector_list_newline"), Some("false"));
        assert_eq!(
            config.language_option("css_color_function_notation"),
            Some("legacy")
        );
    }

    #[test]
    fn test_property_json_fields() {
        let props = vec![
            ("json_trailing_comma".to_string(), "true".to_string()),
            ("json_sort_keys".to_string(), "true".to_string()),
            ("json_single_line_threshold".to_string(), "60".to_string()),
        ];
        let config = apply_properties(&props);
        assert_eq!(config.language_option("json_trailing_comma"), Some("true"));
        assert_eq!(config.language_option("json_sort_keys"), Some("true"));
        assert_eq!(config.language_option("json_single_line_threshold"), Some("60"));
    }

    #[test]
    fn test_property_html_new_fields() {
        let props = vec![
            ("html_void_style".to_string(), "no-close".to_string()),
            ("html_quote_style".to_string(), "single".to_string()),
            ("html_sort_attributes".to_string(), "true".to_string()),
        ];
        let config = apply_properties(&props);
        assert_eq!(config.language_option("html_void_style"), Some("no-close"));
        assert_eq!(config.language_option("html_quote_style"), Some("single"));
        assert_eq!(config.language_option("html_sort_attributes"), Some("true"));
    }

    #[test]
    fn test_property_yaml_fields() {
        let props = vec![
            ("yaml_quote_style".to_string(), "double".to_string()),
            ("yaml_sort_keys".to_string(), "true".to_string()),
            ("yaml_document_start".to_string(), "true".to_string()),
        ];
        let config = apply_properties(&props);
        assert_eq!(config.language_option("yaml_quote_style"), Some("double"));
        assert_eq!(config.language_option("yaml_sort_keys"), Some("true"));
        assert_eq!(config.language_option("yaml_document_start"), Some("true"));
    }

    #[test]
    fn test_property_toml_fields() {
        let props = vec![
            ("toml_trailing_comma".to_string(), "false".to_string()),
            ("toml_sort_keys".to_string(), "true".to_string()),
            ("toml_array_auto_expand".to_string(), "false".to_string()),
        ];
        let config = apply_properties(&props);
        assert_eq!(config.language_option("toml_trailing_comma"), Some("false"));
        assert_eq!(config.language_option("toml_sort_keys"), Some("true"));
        assert_eq!(config.language_option("toml_array_auto_expand"), Some("false"));
    }

    #[test]
    fn test_property_python_fields() {
        let props = vec![
            ("python_quote_style".to_string(), "single".to_string()),
            ("python_trailing_comma".to_string(), "false".to_string()),
            (
                "python_blank_lines_after_imports".to_string(),
                "1".to_string(),
            ),
        ];
        let config = apply_properties(&props);
        assert_eq!(config.language_option("python_quote_style"), Some("single"));
        assert_eq!(config.language_option("python_trailing_comma"), Some("false"));
        assert_eq!(
            config.language_option("python_blank_lines_after_imports"),
            Some("1")
        );
    }

    #[test]
    fn test_property_ini_fields() {
        let props = vec![
            ("ini_space_around_equals".to_string(), "false".to_string()),
            ("ini_sort_sections".to_string(), "true".to_string()),
            ("ini_comment_style".to_string(), "#".to_string()),
            (
                "ini_blank_lines_between_sections".to_string(),
                "2".to_string(),
            ),
        ];
        let config = apply_properties(&props);
        assert_eq!(config.language_option("ini_space_around_equals"), Some("false"));
        assert_eq!(config.language_option("ini_sort_sections"), Some("true"));
        assert_eq!(config.language_option("ini_comment_style"), Some("hash"));
        assert_eq!(
            config.language_option("ini_blank_lines_between_sections"),
            Some("2")
        );
    }

    #[test]
    fn test_property_vue_fields() {
        let props = vec![
            (
                "vue_indent_script_and_style".to_string(),
                "true".to_string(),
            ),
            (
                "vue_component_order".to_string(),
                "script-first".to_string(),
            ),
        ];
        let config = apply_properties(&props);
        assert_eq!(
            config.language_option("vue_indent_script_and_style"),
            Some("true")
        );
        assert_eq!(config.language_option("vue_component_order"), Some("script-first"));
    }

    #[test]
    fn test_load_config_respects_root() {
        let root = make_temp_dir("root_stop");
        let parent = root.join("project");
        let child = parent.join("src");
        fs::create_dir_all(&child).unwrap();

        fs::write(root.join(".reformat"), "[*]\nindent_size = 8\n").unwrap();
        fs::write(
            parent.join(".reformat"),
            "root = true\n[*]\nindent_size = 2\n",
        )
        .unwrap();

        let target = child.join("main.js");
        fs::write(&target, "const x = 1;").unwrap();

        let config = load_config(&target);
        assert_eq!(config.indent_size, Some(2));
    }
}
