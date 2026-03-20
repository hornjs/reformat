use crate::Cli;
use reformat::config;
use reformat_core::formatter::{FormatConfig, IndentStyle, LineEnding};

fn bool_pair(pos: bool, neg: bool) -> Option<bool> {
    if pos {
        Some(true)
    } else if neg {
        Some(false)
    } else {
        None
    }
}

impl Cli {
    pub(crate) fn build_config_overrides(&self) -> FormatConfig {
        let mut config = FormatConfig {
            indent_style: self.indent_style.as_deref().map(|s| match s {
                "tab" => IndentStyle::Tab,
                _ => IndentStyle::Space,
            }),
            indent_size: self.indent_size,
            tab_width: self.tab_width,
            line_ending: self.line_ending.as_deref().map(|s| match s {
                "crlf" => LineEnding::CrLf,
                _ => LineEnding::Lf,
            }),
            trim_trailing_whitespace: bool_pair(
                self.trim_trailing_whitespace,
                self.no_trim_trailing_whitespace,
            ),
            insert_final_newline: bool_pair(
                self.insert_final_newline,
                self.no_insert_final_newline,
            ),
            max_line_length: self
                .max_line_length
                .as_deref()
                .and_then(|s| if s == "off" { None } else { s.parse().ok() }),
            ..FormatConfig::default()
        };

        for metadata in config::property_metadata() {
            if metadata.section == "通用" {
                continue;
            }

            if let Some(value) = self.language_option_override(metadata.key) {
                config.set_language_option(config::property_storage_key(metadata.key), value);
            }
        }

        config
    }

    fn language_option_override(&self, key: &str) -> Option<String> {
        self.ecma_option_override(key)
            .or_else(|| self.css_option_override(key))
            .or_else(|| self.json_option_override(key))
            .or_else(|| self.html_option_override(key))
            .or_else(|| self.yaml_option_override(key))
            .or_else(|| self.toml_option_override(key))
            .or_else(|| self.python_option_override(key))
            .or_else(|| self.ini_option_override(key))
            .or_else(|| self.vue_option_override(key))
    }

    fn ecma_option_override(&self, key: &str) -> Option<String> {
        match key {
            "semicolons" => bool_pair(self.semicolons, self.no_semicolons).map(|v| v.to_string()),
            "quote_style" => self.quote_style.clone(),
            "trailing_comma" => {
                bool_pair(self.trailing_comma, self.no_trailing_comma).map(|v| v.to_string())
            }
            "arrow_parens" => {
                bool_pair(self.arrow_parens, self.no_arrow_parens).map(|v| v.to_string())
            }
            "jsx_bracket_same_line" => bool_pair(
                self.jsx_bracket_same_line,
                self.no_jsx_bracket_same_line,
            )
            .map(|v| v.to_string()),
            "bracket_spacing" => {
                bool_pair(self.bracket_spacing, self.no_bracket_spacing).map(|v| v.to_string())
            }
            "object_curly_newline" => bool_pair(
                self.object_curly_newline,
                self.no_object_curly_newline,
            )
            .map(|v| v.to_string()),
            "array_bracket_newline" => bool_pair(
                self.array_bracket_newline,
                self.no_array_bracket_newline,
            )
            .map(|v| v.to_string()),
            "quote_props" => self.quote_props.clone(),
            "single_attribute_per_line" => bool_pair(
                self.single_attribute_per_line,
                self.no_single_attribute_per_line,
            )
            .map(|v| v.to_string()),
            "operator_linebreak" => self.operator_linebreak.clone(),
            "brace_style" => self.brace_style.clone(),
            "type_annotation_spacing" => bool_pair(
                self.type_annotation_spacing,
                self.no_type_annotation_spacing,
            )
            .map(|v| v.to_string()),
            _ => None,
        }
    }

    fn css_option_override(&self, key: &str) -> Option<String> {
        match key {
            "property_sort" => self.property_sort.clone(),
            "selector_combinator_spacing" => self.selector_combinator_spacing.clone(),
            "color_case" => self.color_case.clone(),
            "hex_short" => bool_pair(self.hex_short, self.no_hex_short).map(|v| v.to_string()),
            "newline_between_rules" => bool_pair(
                self.newline_between_rules,
                self.no_newline_between_rules,
            )
            .map(|v| v.to_string()),
            "declaration_colon_space" => bool_pair(
                self.declaration_colon_space,
                self.no_declaration_colon_space,
            )
            .map(|v| v.to_string()),
            "single_line_rule" => {
                bool_pair(self.single_line_rule, self.no_single_line_rule).map(|v| v.to_string())
            }
            "selector_list_newline" => bool_pair(
                self.selector_list_newline,
                self.no_selector_list_newline,
            )
            .map(|v| v.to_string()),
            "value_list_newline" => bool_pair(
                self.value_list_newline,
                self.no_value_list_newline,
            )
            .map(|v| v.to_string()),
            "function_parentheses_space" => bool_pair(
                self.function_parentheses_space,
                self.no_function_parentheses_space,
            )
            .map(|v| v.to_string()),
            "css_quote_style" => self.css_quote_style.clone(),
            "no_eol_semicolon" => {
                bool_pair(self.no_eol_semicolon, self.eol_semicolon).map(|v| v.to_string())
            }
            "color_function_notation" => self.color_function_notation.clone(),
            "shorthand_property" => bool_pair(
                self.shorthand_property,
                self.no_shorthand_property,
            )
            .map(|v| v.to_string()),
            _ => None,
        }
    }

    fn json_option_override(&self, key: &str) -> Option<String> {
        match key {
            "json_trailing_comma" => bool_pair(
                self.json_trailing_comma,
                self.no_json_trailing_comma,
            )
            .map(|v| v.to_string()),
            "json_sort_keys" => {
                bool_pair(self.json_sort_keys, self.no_json_sort_keys).map(|v| v.to_string())
            }
            "json_single_line_threshold" => self.json_single_line_threshold.map(|v| v.to_string()),
            _ => None,
        }
    }

    fn html_option_override(&self, key: &str) -> Option<String> {
        match key {
            "html_attribute_wrap" => self.html_attribute_wrap.clone(),
            "html_attribute_wrap_threshold" => {
                self.html_attribute_wrap_threshold.map(|v| v.to_string())
            }
            "html_void_style" => self.html_void_style.clone(),
            "html_quote_style" => self.html_quote_style.clone(),
            "html_indent_inner" => {
                bool_pair(self.html_indent_inner, self.no_html_indent_inner).map(|v| v.to_string())
            }
            "html_indent_script_style" => bool_pair(
                self.html_indent_script_style,
                self.no_html_indent_script_style,
            )
            .map(|v| v.to_string()),
            "html_single_line_element" => bool_pair(
                self.html_single_line_element,
                self.no_html_single_line_element,
            )
            .map(|v| v.to_string()),
            "html_sort_attributes" => bool_pair(
                self.html_sort_attributes,
                self.no_html_sort_attributes,
            )
            .map(|v| v.to_string()),
            "html_self_closing_tag" => bool_pair(
                self.html_self_closing_tag,
                self.no_html_self_closing_tag,
            )
            .map(|v| v.to_string()),
            "html_blank_line_between_blocks" => bool_pair(
                self.html_blank_line_between_blocks,
                self.no_html_blank_line_between_blocks,
            )
            .map(|v| v.to_string()),
            "html_max_attributes_per_line" => self.html_max_attributes_per_line.map(|v| v.to_string()),
            _ => None,
        }
    }

    fn yaml_option_override(&self, key: &str) -> Option<String> {
        match key {
            "yaml_quote_style" => self.yaml_quote_style.clone(),
            "yaml_bracket_spacing" => bool_pair(
                self.yaml_bracket_spacing,
                self.no_yaml_bracket_spacing,
            )
            .map(|v| v.to_string()),
            "yaml_trailing_comma" => bool_pair(
                self.yaml_trailing_comma,
                self.no_yaml_trailing_comma,
            )
            .map(|v| v.to_string()),
            "yaml_sort_keys" => {
                bool_pair(self.yaml_sort_keys, self.no_yaml_sort_keys).map(|v| v.to_string())
            }
            "yaml_flow_sequence" => bool_pair(
                self.yaml_flow_sequence,
                self.no_yaml_flow_sequence,
            )
            .map(|v| v.to_string()),
            "yaml_flow_mapping" => bool_pair(
                self.yaml_flow_mapping,
                self.no_yaml_flow_mapping,
            )
            .map(|v| v.to_string()),
            "yaml_document_start" => bool_pair(
                self.yaml_document_start,
                self.no_yaml_document_start,
            )
            .map(|v| v.to_string()),
            "yaml_document_end" => {
                bool_pair(self.yaml_document_end, self.no_yaml_document_end).map(|v| v.to_string())
            }
            _ => None,
        }
    }

    fn toml_option_override(&self, key: &str) -> Option<String> {
        match key {
            "toml_trailing_comma" => bool_pair(
                self.toml_trailing_comma,
                self.no_toml_trailing_comma,
            )
            .map(|v| v.to_string()),
            "toml_sort_keys" => {
                bool_pair(self.toml_sort_keys, self.no_toml_sort_keys).map(|v| v.to_string())
            }
            "toml_inline_table_expand" => bool_pair(
                self.toml_inline_table_expand,
                self.no_toml_inline_table_expand,
            )
            .map(|v| v.to_string()),
            "toml_array_auto_expand" => bool_pair(
                self.toml_array_auto_expand,
                self.no_toml_array_auto_expand,
            )
            .map(|v| v.to_string()),
            "toml_array_auto_collapse" => bool_pair(
                self.toml_array_auto_collapse,
                self.no_toml_array_auto_collapse,
            )
            .map(|v| v.to_string()),
            "toml_compact_arrays" => bool_pair(
                self.toml_compact_arrays,
                self.no_toml_compact_arrays,
            )
            .map(|v| v.to_string()),
            "toml_blank_lines_between_tables" => bool_pair(
                self.toml_blank_lines_between_tables,
                self.no_toml_blank_lines_between_tables,
            )
            .map(|v| v.to_string()),
            _ => None,
        }
    }

    fn python_option_override(&self, key: &str) -> Option<String> {
        match key {
            "python_quote_style" => self.python_quote_style.clone(),
            "python_trailing_comma" => bool_pair(
                self.python_trailing_comma,
                self.no_python_trailing_comma,
            )
            .map(|v| v.to_string()),
            "python_magic_trailing_comma" => bool_pair(
                self.python_magic_trailing_comma,
                self.no_python_magic_trailing_comma,
            )
            .map(|v| v.to_string()),
            "python_blank_lines_after_imports" => {
                self.python_blank_lines_after_imports.map(|v| v.to_string())
            }
            "python_blank_lines_between_methods" => {
                self.python_blank_lines_between_methods.map(|v| v.to_string())
            }
            "python_blank_lines_between_top_level" => {
                self.python_blank_lines_between_top_level.map(|v| v.to_string())
            }
            _ => None,
        }
    }

    fn ini_option_override(&self, key: &str) -> Option<String> {
        match key {
            "ini_space_around_equals" => bool_pair(
                self.ini_space_around_equals,
                self.no_ini_space_around_equals,
            )
            .map(|v| v.to_string()),
            "ini_sort_sections" => {
                bool_pair(self.ini_sort_sections, self.no_ini_sort_sections).map(|v| v.to_string())
            }
            "ini_sort_keys" => {
                bool_pair(self.ini_sort_keys, self.no_ini_sort_keys).map(|v| v.to_string())
            }
            "ini_blank_lines_between_sections" => {
                self.ini_blank_lines_between_sections.map(|v| v.to_string())
            }
            "ini_comment_style" => self.ini_comment_style.clone(),
            _ => None,
        }
    }

    fn vue_option_override(&self, key: &str) -> Option<String> {
        match key {
            "vue_indent_script_and_style" => bool_pair(
                self.vue_indent_script_and_style,
                self.no_vue_indent_script_and_style,
            )
            .map(|v| v.to_string()),
            "vue_component_order" => self.vue_component_order.clone(),
            "vue_block_spacing" => {
                bool_pair(self.vue_block_spacing, self.no_vue_block_spacing).map(|v| v.to_string())
            }
            _ => None,
        }
    }
}
