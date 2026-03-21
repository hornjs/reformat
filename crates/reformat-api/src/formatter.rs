use std::collections::BTreeMap;

use anyhow::Result;

use crate::{PluginOptionDescriptor, PluginOptionType};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineEnding {
    Lf,
    CrLf,
}

impl LineEnding {
    pub fn as_str(&self) -> &'static str {
        match self {
            LineEnding::Lf => "\n",
            LineEnding::CrLf => "\r\n",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuoteStyle {
    Single,
    Double,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IndentStyle {
    Space,
    Tab,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PropertySort {
    Alphabetical,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CombinatorSpacing {
    Always,
    Never,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColorCase {
    Lower,
    Upper,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColorFunctionNotation {
    Modern,
    Legacy,
}

#[derive(Default)]
pub struct FormatConfig {
    pub indent_size: Option<usize>,
    pub indent_style: Option<IndentStyle>,
    pub tab_width: Option<usize>,
    pub line_ending: Option<LineEnding>,
    pub trim_trailing_whitespace: Option<bool>,
    pub insert_final_newline: Option<bool>,
    pub max_line_length: Option<usize>,
    pub language_options: BTreeMap<String, String>,
}

macro_rules! merge_field {
    ($self:ident, $other:ident, $($field:ident),+ $(,)?) => {
        $(
            if $other.$field.is_some() {
                $self.$field = $other.$field;
            }
        )+
    };
}

impl FormatConfig {
    pub fn merge(&mut self, other: &FormatConfig) {
        merge_field!(
            self,
            other,
            indent_size,
            indent_style,
            tab_width,
            line_ending,
            trim_trailing_whitespace,
            insert_final_newline,
            max_line_length,
        );

        for (key, value) in &other.language_options {
            self.language_options.insert(key.clone(), value.clone());
        }
    }

    pub fn set_language_option<K, V>(&mut self, key: K, value: V)
    where
        K: Into<String>,
        V: Into<String>,
    {
        self.language_options.insert(key.into(), value.into());
    }

    pub fn language_option(&self, key: &str) -> Option<&str> {
        self.language_options.get(key).map(String::as_str)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Language {
    JavaScript,
    TypeScript,
    Json,
    Css,
    Scss,
    Less,
    Yaml,
    Toml,
    Ini,
    Python,
    Html,
    Vue,
}

impl Language {
    pub fn from_ext(ext: &str) -> Option<Language> {
        match ext {
            "js" | "mjs" | "cjs" | "jsx" => Some(Language::JavaScript),
            "ts" | "tsx" | "flow" => Some(Language::TypeScript),
            "json" | "json5" | "jsonc" => Some(Language::Json),
            "css" => Some(Language::Css),
            "scss" => Some(Language::Scss),
            "less" => Some(Language::Less),
            "yaml" | "yml" => Some(Language::Yaml),
            "toml" => Some(Language::Toml),
            "ini" => Some(Language::Ini),
            "py" => Some(Language::Python),
            "html" | "htm" | "xml" => Some(Language::Html),
            "vue" => Some(Language::Vue),
            _ => None,
        }
    }

    pub fn defaults(&self) -> FormatConfig {
        match self {
            Language::JavaScript | Language::TypeScript => FormatConfig {
                indent_size: Some(2),
                indent_style: Some(IndentStyle::Space),
                trim_trailing_whitespace: Some(true),
                insert_final_newline: Some(true),
                ..FormatConfig::default()
            },
            Language::Python => FormatConfig {
                indent_size: Some(4),
                indent_style: Some(IndentStyle::Space),
                max_line_length: Some(88),
                trim_trailing_whitespace: Some(true),
                insert_final_newline: Some(true),
                ..FormatConfig::default()
            },
            Language::Ini => FormatConfig {
                trim_trailing_whitespace: Some(true),
                insert_final_newline: Some(true),
                ..FormatConfig::default()
            },
            Language::Toml => FormatConfig {
                indent_size: Some(2),
                indent_style: Some(IndentStyle::Space),
                trim_trailing_whitespace: Some(true),
                insert_final_newline: Some(true),
                ..FormatConfig::default()
            },
            _ => FormatConfig {
                indent_size: Some(2),
                indent_style: Some(IndentStyle::Space),
                trim_trailing_whitespace: Some(true),
                insert_final_newline: Some(true),
                ..FormatConfig::default()
            },
        }
    }
}

pub trait Formatter {
    fn format(&self, source: &str, config: &FormatConfig) -> Result<String>;
}

pub fn common_option_descriptors() -> Vec<PluginOptionDescriptor> {
    vec![
        int_option("indent_size"),
        enum_option("indent_style", &["space", "tab"]),
        int_option("tab_width"),
        enum_option("end_of_line", &["lf", "crlf"]),
        bool_option("trim_trailing_whitespace"),
        bool_option("insert_final_newline"),
        int_option("max_line_length"),
    ]
}

pub fn string_option(key: &str) -> PluginOptionDescriptor {
    PluginOptionDescriptor {
        key: key.into(),
        value_type: PluginOptionType::String,
        accepted_values: Vec::new(),
    }
}

pub fn bool_option(key: &str) -> PluginOptionDescriptor {
    PluginOptionDescriptor {
        key: key.into(),
        value_type: PluginOptionType::Boolean,
        accepted_values: Vec::new(),
    }
}

pub fn int_option(key: &str) -> PluginOptionDescriptor {
    PluginOptionDescriptor {
        key: key.into(),
        value_type: PluginOptionType::Integer,
        accepted_values: Vec::new(),
    }
}

pub fn enum_option(key: &str, values: &[&str]) -> PluginOptionDescriptor {
    PluginOptionDescriptor {
        key: key.into(),
        value_type: PluginOptionType::Enum,
        accepted_values: values.iter().map(|value| (*value).to_string()).collect(),
    }
}

pub fn config_from_options(
    language: Language,
    options: &serde_json::Value,
) -> Result<FormatConfig, String> {
    let mut config = language.defaults();

    let Some(options) = options.as_object() else {
        return Ok(config);
    };

    for (key, value) in options {
        let value = value
            .as_str()
            .ok_or_else(|| format!("plugin option `{key}` must be a string"))?;

        match key.as_str() {
            "indent_size" => {
                config.indent_size = Some(parse_usize(key, value)?);
            }
            "indent_style" => {
                config.indent_style = Some(match value {
                    "space" => IndentStyle::Space,
                    "tab" => IndentStyle::Tab,
                    _ => return Err(format!("invalid value for `{key}`: `{value}`")),
                });
            }
            "tab_width" => {
                config.tab_width = Some(parse_usize(key, value)?);
            }
            "end_of_line" => {
                config.line_ending = Some(match value {
                    "lf" => LineEnding::Lf,
                    "crlf" => LineEnding::CrLf,
                    _ => return Err(format!("invalid value for `{key}`: `{value}`")),
                });
            }
            "trim_trailing_whitespace" => {
                config.trim_trailing_whitespace = Some(parse_bool(key, value)?);
            }
            "insert_final_newline" => {
                config.insert_final_newline = Some(parse_bool(key, value)?);
            }
            "max_line_length" => {
                config.max_line_length = Some(parse_usize(key, value)?);
            }
            _ => {
                config.set_language_option(key.clone(), value.to_string());
            }
        }
    }

    Ok(config)
}

fn parse_bool(key: &str, value: &str) -> Result<bool, String> {
    match value {
        "true" => Ok(true),
        "false" => Ok(false),
        _ => Err(format!("invalid boolean value for `{key}`: `{value}`")),
    }
}

fn parse_usize(key: &str, value: &str) -> Result<usize, String> {
    value
        .parse()
        .map_err(|_| format!("invalid numeric value for `{key}`: `{value}`"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_language_from_ext() {
        assert_eq!(Language::from_ext("js"), Some(Language::JavaScript));
        assert_eq!(Language::from_ext("mjs"), Some(Language::JavaScript));
        assert_eq!(Language::from_ext("cjs"), Some(Language::JavaScript));
        assert_eq!(Language::from_ext("jsx"), Some(Language::JavaScript));
        assert_eq!(Language::from_ext("ts"), Some(Language::TypeScript));
        assert_eq!(Language::from_ext("tsx"), Some(Language::TypeScript));
        assert_eq!(Language::from_ext("flow"), Some(Language::TypeScript));
        assert_eq!(Language::from_ext("json"), Some(Language::Json));
        assert_eq!(Language::from_ext("json5"), Some(Language::Json));
        assert_eq!(Language::from_ext("css"), Some(Language::Css));
        assert_eq!(Language::from_ext("scss"), Some(Language::Scss));
        assert_eq!(Language::from_ext("less"), Some(Language::Less));
        assert_eq!(Language::from_ext("yaml"), Some(Language::Yaml));
        assert_eq!(Language::from_ext("yml"), Some(Language::Yaml));
        assert_eq!(Language::from_ext("toml"), Some(Language::Toml));
        assert_eq!(Language::from_ext("ini"), Some(Language::Ini));
        assert_eq!(Language::from_ext("py"), Some(Language::Python));
        assert_eq!(Language::from_ext("html"), Some(Language::Html));
        assert_eq!(Language::from_ext("htm"), Some(Language::Html));
        assert_eq!(Language::from_ext("vue"), Some(Language::Vue));
        assert_eq!(Language::from_ext("unknown"), None);
    }

    #[test]
    fn test_language_defaults_javascript() {
        let d = Language::JavaScript.defaults();
        assert_eq!(d.indent_size, Some(2));
        assert_eq!(d.indent_style, Some(IndentStyle::Space));
        assert_eq!(d.trim_trailing_whitespace, Some(true));
        assert_eq!(d.insert_final_newline, Some(true));
    }

    #[test]
    fn test_language_defaults_python() {
        let d = Language::Python.defaults();
        assert_eq!(d.indent_size, Some(4));
        assert_eq!(d.indent_style, Some(IndentStyle::Space));
        assert_eq!(d.max_line_length, Some(88));
    }

    #[test]
    fn test_language_defaults_css() {
        let d = Language::Css.defaults();
        assert_eq!(d.indent_size, Some(2));
    }

    #[test]
    fn test_language_defaults_ini() {
        let d = Language::Ini.defaults();
        assert_eq!(d.indent_size, None);
        assert_eq!(d.indent_style, None);
        assert_eq!(d.trim_trailing_whitespace, Some(true));
        assert_eq!(d.insert_final_newline, Some(true));
    }

    #[test]
    fn test_language_defaults_toml() {
        let d = Language::Toml.defaults();
        assert_eq!(d.indent_size, Some(2));
    }

    #[test]
    fn test_merge_chain() {
        let mut config = Language::Python.defaults();
        assert_eq!(config.indent_size, Some(4));

        let file_config = FormatConfig {
            indent_size: Some(2),
            ..FormatConfig::default()
        };
        config.merge(&file_config);
        assert_eq!(config.indent_size, Some(2));
        assert_eq!(config.indent_style, Some(IndentStyle::Space));

        let cli_config = FormatConfig {
            indent_size: Some(8),
            ..FormatConfig::default()
        };
        config.merge(&cli_config);
        assert_eq!(config.indent_size, Some(8));
    }

    #[test]
    fn test_merge_new_fields() {
        let mut base = FormatConfig::default();
        base.set_language_option("bracket_spacing", "true");
        base.set_language_option("yaml_sort_keys", "false");

        let mut other = FormatConfig::default();
        other.set_language_option("bracket_spacing", "false");
        other.set_language_option("json_sort_keys", "true");
        base.merge(&other);
        assert_eq!(base.language_option("bracket_spacing"), Some("false"));
        assert_eq!(base.language_option("json_sort_keys"), Some("true"));
        assert_eq!(base.language_option("yaml_sort_keys"), Some("false"));
    }

    #[test]
    fn config_from_options_applies_common_and_language_keys() {
        let config = config_from_options(
            Language::Json,
            &serde_json::json!({
                "indent_size": "4",
                "json_sort_keys": "true"
            }),
        )
        .unwrap();

        assert_eq!(config.indent_size, Some(4));
        assert_eq!(config.language_option("json_sort_keys"), Some("true"));
    }
}
