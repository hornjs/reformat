pub mod config;

use anyhow::{Result, anyhow};
use std::path::{Path, PathBuf};

use reformat_core::formatter::{
    FormatConfig, Formatter, Language, LineEnding,
};
use reformat_lang_css::CssFormatter;
use reformat_lang_html::HtmlFormatter;
use reformat_lang_ini::IniFormatter;
use reformat_lang_javascript::JavaScriptFormatter;
use reformat_lang_json::{Json5Formatter, JsonFormatter, JsoncFormatter};
use reformat_lang_less::LessFormatter;
use reformat_lang_python::PythonFormatter;
use reformat_lang_scss::ScssFormatter;
use reformat_lang_toml::TomlFormatter;
use reformat_lang_typescript::TypeScriptFormatter;
use reformat_lang_vue::VueFormatter;
use reformat_lang_xml::XmlFormatter;
use reformat_lang_yaml::YamlFormatter;

pub const SUPPORTED_EXTENSIONS: &[&str] = &[
    "json", "json5", "jsonc", "css", "js", "mjs", "cjs", "jsx", "ts", "tsx", "flow", "toml", "yaml", "yml",
    "ini", "py", "scss", "less", "html", "htm", "xml", "vue",
];

#[derive(Default)]
pub struct FormatRequest {
    pub filepath: Option<PathBuf>,
    pub ext: Option<String>,
    pub config_path: Option<PathBuf>,
    pub config_contents: Option<String>,
    pub config_overrides: FormatConfig,
}

pub fn normalize_ext(ext: &str) -> String {
    ext.trim_start_matches('.').to_string()
}

pub fn formatter_for_ext(ext: &str) -> Result<Box<dyn Formatter>> {
    match ext {
        "json" => Ok(Box::new(JsonFormatter)),
        "json5" => Ok(Box::new(Json5Formatter)),
        "jsonc" => Ok(Box::new(JsoncFormatter)),
        "css" => Ok(Box::new(CssFormatter)),
        "js" | "mjs" | "cjs" | "jsx" => Ok(Box::new(JavaScriptFormatter)),
        "ts" | "tsx" | "flow" => Ok(Box::new(TypeScriptFormatter)),
        "toml" => Ok(Box::new(TomlFormatter)),
        "yaml" | "yml" => Ok(Box::new(YamlFormatter)),
        "ini" => Ok(Box::new(IniFormatter)),
        "py" => Ok(Box::new(PythonFormatter)),
        "scss" => Ok(Box::new(ScssFormatter)),
        "less" => Ok(Box::new(LessFormatter)),
        "html" | "htm" => Ok(Box::new(HtmlFormatter)),
        "xml" => Ok(Box::new(XmlFormatter)),
        "vue" => Ok(Box::new(VueFormatter)),
        _ => Err(anyhow!("No formatter available for extension: {}", ext)),
    }
}

pub fn post_process(mut output: String, config: &FormatConfig, nl: &str) -> String {
    if config.trim_trailing_whitespace.unwrap_or(true) {
        output = output
            .split(nl)
            .map(|line| line.trim_end())
            .collect::<Vec<_>>()
            .join(nl);
    }

    let insert = config.insert_final_newline.unwrap_or(true);
    if insert && !output.is_empty() && !output.ends_with(nl) {
        output.push_str(nl);
    } else if !insert {
        while output.ends_with(nl) {
            output.truncate(output.len() - nl.len());
        }
    }

    output
}

pub fn format_source(source: &str, request: &FormatRequest) -> Result<String> {
    let ext = determine_ext(request)?;
    let formatter = formatter_for_ext(&ext)?;

    let mut format_config = Language::from_ext(&ext)
        .map(|language| language.defaults())
        .unwrap_or_default();

    if let (Some(filepath), Some(config_path), Some(config_contents)) = (
        request.filepath.as_deref(),
        request.config_path.as_deref(),
        request.config_contents.as_deref(),
    ) {
        let file_config = config::load_config_from_str(filepath, config_path, config_contents);
        format_config.merge(&file_config);
    } else if let Some(filepath) = request.filepath.as_deref() {
        let file_config = config::load_config(filepath);
        format_config.merge(&file_config);
    }

    format_config.merge(&request.config_overrides);

    let formatted = formatter.format(source, &format_config)?;
    let nl = format_config.line_ending.unwrap_or(LineEnding::Lf).as_str();
    Ok(post_process(formatted, &format_config, nl))
}

fn determine_ext(request: &FormatRequest) -> Result<String> {
    if let Some(filepath) = request.filepath.as_deref() {
        let ext = filepath
            .extension()
            .and_then(|value| value.to_str())
            .map(normalize_ext)
            .ok_or_else(|| anyhow!("Cannot determine file extension from filepath"))?;
        if ext.is_empty() {
            return Err(anyhow!("Cannot determine file extension from filepath"));
        }
        return Ok(ext);
    }

    if let Some(ext) = request.ext.as_deref() {
        let ext = normalize_ext(ext);
        if ext.is_empty() {
            return Err(anyhow!("Extension cannot be empty"));
        }
        return Ok(ext);
    }

    Err(anyhow!("filepath or ext is required"))
}

pub fn is_supported_ext(ext: &str) -> bool {
    SUPPORTED_EXTENSIONS.contains(&ext)
}

pub fn load_single_config_for_file(file_path: &Path, config_path: &Path, content: &str) -> FormatConfig {
    config::load_config_from_str(file_path, config_path, content)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_format_source_with_ext() {
        let request = FormatRequest {
            ext: Some("json".to_string()),
            ..FormatRequest::default()
        };
        let output = format_source("{\"b\":2,\"a\":1}", &request).unwrap();
        assert_eq!(output, "{\n  \"b\": 2,\n  \"a\": 1\n}\n");
    }

    #[test]
    fn test_format_source_with_json5_ext() {
        let request = FormatRequest {
            ext: Some("json5".to_string()),
            ..FormatRequest::default()
        };
        let output = format_source("{foo:'ok',}", &request).unwrap();
        assert_eq!(output, "{\n  foo: 'ok'\n}\n");
    }

    #[test]
    fn test_format_source_with_jsonc_ext() {
        let request = FormatRequest {
            ext: Some("jsonc".to_string()),
            ..FormatRequest::default()
        };
        let output = format_source("{\"foo\": 1, // note\n \"bar\": 2}", &request).unwrap();
        assert_eq!(output, "{\n  \"foo\": 1,\n  // note\n  \"bar\": 2\n}\n");
    }

    #[test]
    fn test_format_source_with_config_contents() {
        let request = FormatRequest {
            filepath: Some(PathBuf::from("example.ts")),
            config_path: Some(PathBuf::from(".reformat")),
            config_contents: Some("[**/*.ts]\nquote_style = single\n".to_string()),
            ..FormatRequest::default()
        };
        let output = format_source("const x=\"ok\";", &request).unwrap();
        assert_eq!(output, "const x = 'ok';\n");
    }
}
