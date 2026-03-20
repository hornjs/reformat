use reformat_api::formatter::{FormatConfig, IndentStyle, Language, LineEnding};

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
