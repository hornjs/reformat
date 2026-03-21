use anyhow::{Result, anyhow};

use reformat_api::formatter::config_from_options;
use reformat_api::formatter::{FormatConfig, Formatter, Language, LineEnding};
use reformat_api::{
    ExecutionMode, FormatOutput, LanguageDescriptor, PLUGIN_API_VERSION, PluginError,
    PluginMetadata, PluginRequest, PluginResponse,
};

pub struct IniFormatter;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum IniCommentStyle {
    Semicolon,
    Hash,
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

fn parse_usize_option(config: &FormatConfig, key: &str) -> Option<usize> {
    config
        .language_option(key)
        .and_then(|value| value.parse().ok())
}

#[derive(Debug, PartialEq, Clone)]
enum IniLine<'a> {
    Blank,
    Comment(&'a str),
    Section(&'a str),
    Setting(&'a str, &'a str),
    Invalid(&'a str),
}

fn parse_line(line: &str) -> IniLine<'_> {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return IniLine::Blank;
    }
    if trimmed.starts_with(';') || trimmed.starts_with('#') {
        return IniLine::Comment(trimmed);
    }
    if trimmed.starts_with('[') {
        if let Some(end) = trimmed.find(']') {
            let name = &trimmed[1..end];
            return IniLine::Section(name);
        }
        return IniLine::Invalid(line);
    }
    if let Some(eq_pos) = trimmed.find('=') {
        let key = trimmed[..eq_pos].trim();
        let value = trimmed[eq_pos + 1..].trim();
        return IniLine::Setting(key, value);
    }
    IniLine::Invalid(line)
}

/// A section is a group of lines: an optional section header followed by
/// comments and settings that belong to it.
struct Section<'a> {
    /// The section name, or None for global (top-level) entries.
    name: Option<&'a str>,
    /// Lines belonging to this section (comments and settings, no blanks).
    lines: Vec<IniLine<'a>>,
}

/// Group parsed lines into sections. Global entries (before any [section])
/// go into a section with name=None.
fn group_into_sections<'a>(parsed: &[IniLine<'a>]) -> Vec<Section<'a>> {
    let mut sections: Vec<Section<'a>> = Vec::new();
    let mut current = Section {
        name: None,
        lines: Vec::new(),
    };

    for line in parsed {
        match line {
            IniLine::Blank => {}
            IniLine::Section(name) => {
                // Push the current section and start a new one
                sections.push(current);
                current = Section {
                    name: Some(name),
                    lines: Vec::new(),
                };
            }
            other => {
                current.lines.push(other.clone());
            }
        }
    }
    sections.push(current);
    sections
}

impl Formatter for IniFormatter {
    fn format(&self, source: &str, config: &FormatConfig) -> Result<String> {
        format_with_mode(source, config, ExecutionMode::Strict)
    }
}

fn format_with_mode(source: &str, config: &FormatConfig, mode: ExecutionMode) -> Result<String> {
        let nl = resolve_line_ending(config, source.as_bytes());

        // Extract INI-specific config with defaults
        let space_around_equals =
            parse_bool_option(config, "ini_space_around_equals").unwrap_or(true);
        let sort_sections = parse_bool_option(config, "ini_sort_sections").unwrap_or(false);
        let sort_keys = parse_bool_option(config, "ini_sort_keys").unwrap_or(false);
        let blank_lines_between =
            parse_usize_option(config, "ini_blank_lines_between_sections").unwrap_or(1);
        let _comment_style = match config.language_option("ini_comment_style") {
            Some("hash") => IniCommentStyle::Hash,
            _ => IniCommentStyle::Semicolon,
        };

        // Split by lines, preserving CRLF handling
        let lines: Vec<&str> = if source.contains("\r\n") {
            source.split("\r\n").collect()
        } else {
            source.split('\n').collect()
        };

        // Parse all lines
        let parsed: Vec<IniLine> = lines.iter().map(|l| parse_line(l)).collect();

        // Check for invalid lines
        for p in &parsed {
            if let IniLine::Invalid(line) = p {
                if mode == ExecutionMode::Editor {
                    continue;
                }
                return Err(anyhow!("INI contains syntax errors: {:?}", line));
            }
        }

        // Group into sections
        let mut sections = group_into_sections(&parsed);

        // Sort sections if requested (global section stays first)
        if sort_sections
            && sections.len() > 1
            && !sections
                .iter()
                .any(|section| section.lines.iter().any(|line| matches!(line, IniLine::Invalid(_))))
        {
            // The first section is always the global section (name=None).
            // Sort only the named sections (index 1..).
            sections[1..].sort_by(|a, b| {
                let a_name = a.name.unwrap_or("");
                let b_name = b.name.unwrap_or("");
                a_name.cmp(b_name)
            });
        }

        // Sort keys within sections if requested
        if sort_keys {
            for section in &mut sections {
                if section
                    .lines
                    .iter()
                    .any(|line| matches!(line, IniLine::Invalid(_)))
                {
                    continue;
                }

                // Partition lines into comments-at-top and settings
                // We keep leading comments in their original position,
                // and sort only the Setting lines among themselves.
                // Simple approach: stable sort where comments keep position
                // relative to each other, settings get sorted.
                let mut settings: Vec<&IniLine> = section
                    .lines
                    .iter()
                    .filter(|l| matches!(l, IniLine::Setting(_, _)))
                    .collect();
                settings.sort_by(|a, b| {
                    if let (IniLine::Setting(ka, _), IniLine::Setting(kb, _)) = (a, b) {
                        ka.cmp(kb)
                    } else {
                        std::cmp::Ordering::Equal
                    }
                });

                // Rebuild: comments first (in order), then sorted settings
                let comments: Vec<IniLine> = section
                    .lines
                    .iter()
                    .filter(|l| matches!(l, IniLine::Comment(_)))
                    .cloned()
                    .collect();
                let sorted_settings: Vec<IniLine> = settings.into_iter().cloned().collect();

                let mut new_lines = Vec::new();
                new_lines.extend(comments);
                new_lines.extend(sorted_settings);
                section.lines = new_lines;
            }
        }

        // Build output
        let eq_str = if space_around_equals { " = " } else { "=" };

        let mut output = String::with_capacity(source.len());
        let mut prev_section_had_content = false;

        for section in &sections {
            let section_has_content = section.name.is_some() || !section.lines.is_empty();

            if !section_has_content {
                continue;
            }

            // Add blank lines between sections
            if prev_section_had_content && section_has_content {
                for _ in 0..blank_lines_between {
                    output.push_str(nl.as_str());
                }
            }

            // Write section header
            if let Some(name) = section.name {
                output.push('[');
                output.push_str(name);
                output.push(']');
                output.push_str(nl.as_str());
            }

            // Write section lines
            for line in &section.lines {
                match line {
                    IniLine::Comment(text) => {
                        output.push_str(text);
                        output.push_str(nl.as_str());
                    }
                    IniLine::Setting(key, value) => {
                        output.push_str(key);
                        output.push_str(eq_str);
                        output.push_str(value);
                        output.push_str(nl.as_str());
                    }
                    IniLine::Invalid(text) => {
                        output.push_str(text);
                        output.push_str(nl.as_str());
                    }
                    IniLine::Blank | IniLine::Section(_) => {}
                }
            }

            prev_section_had_content = true;
        }

        if !output.ends_with(nl.as_str()) {
            output.push_str(nl.as_str());
        }
        Ok(output)
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use reformat_api::{ExecutionMode, formatter::FormatConfig};

    fn fmt(input: &str) -> String {
        let f = IniFormatter;
        let config = FormatConfig::default();
        f.format(input, &config).unwrap()
    }

    fn fmt_editor(input: &str) -> String {
        format_with_mode(input, &FormatConfig::default(), ExecutionMode::Editor).unwrap()
    }

    // --- Simple key-value pairs ---

    #[test]
    fn test_simple_setting() {
        assert_eq!(fmt("key = value"), "key = value\n");
    }

    #[test]
    fn test_spacing_around_equals() {
        assert_eq!(fmt("key=value"), "key = value\n");
    }

    #[test]
    fn test_extra_spacing() {
        assert_eq!(fmt("key  =   value"), "key = value\n");
    }

    // --- Sections ---

    #[test]
    fn test_section() {
        let input = "[section]\nkey = value";
        let expected = "[section]\nkey = value\n";
        assert_eq!(fmt(input), expected);
    }

    #[test]
    fn test_section_multiple_settings() {
        let input = "[server]\nhost = localhost\nport = 8080";
        let expected = "[server]\nhost = localhost\nport = 8080\n";
        assert_eq!(fmt(input), expected);
    }

    #[test]
    fn test_empty_section() {
        let input = "[empty]";
        let expected = "[empty]\n";
        assert_eq!(fmt(input), expected);
    }

    #[test]
    fn test_section_name_with_spaces() {
        let input = "[section with spaces]\nkey = value";
        let expected = "[section with spaces]\nkey = value\n";
        assert_eq!(fmt(input), expected);
    }

    // --- Blank lines between sections ---

    #[test]
    fn test_blank_line_between_sections() {
        let input = "[section1]\nkey1 = value1\n[section2]\nkey2 = value2";
        let expected = "[section1]\nkey1 = value1\n\n[section2]\nkey2 = value2\n";
        assert_eq!(fmt(input), expected);
    }

    #[test]
    fn test_blank_line_before_section_after_global() {
        let input = "global = value\n[section]\nkey = value";
        let expected = "global = value\n\n[section]\nkey = value\n";
        assert_eq!(fmt(input), expected);
    }

    // --- Comments ---

    #[test]
    fn test_semicolon_comment() {
        let input = "; This is a comment\nkey = value";
        let expected = "; This is a comment\nkey = value\n";
        assert_eq!(fmt(input), expected);
    }

    #[test]
    fn test_hash_comment() {
        let input = "# This is a comment\nkey = value";
        let expected = "# This is a comment\nkey = value\n";
        assert_eq!(fmt(input), expected);
    }

    #[test]
    fn test_inline_comment_preserved() {
        let input = "[section]\nkey = value  ; inline comment";
        let expected = "[section]\nkey = value  ; inline comment\n";
        assert_eq!(fmt(input), expected);
    }

    // --- Global settings + sections ---

    #[test]
    fn test_global_and_sections() {
        let input = "global_key = global_value\n[section]\nkey = value";
        let expected = "global_key = global_value\n\n[section]\nkey = value\n";
        assert_eq!(fmt(input), expected);
    }

    // --- Parse error ---

    #[test]
    fn test_parse_error() {
        let f = IniFormatter;
        let config = FormatConfig::default();
        assert!(f.format("[invalid section", &config).is_err());
    }

    #[test]
    fn test_editor_mode_preserves_invalid_suffix() {
        let input = "key=value\n[invalid section";
        assert_eq!(fmt_editor(input), "key = value\n[invalid section\n");
    }

    // --- Idempotent ---

    #[test]
    fn test_idempotent() {
        let input =
            "; config\nglobal=1\n[section1]\nhost=localhost\nport=8080\n[section2]\nenabled=true";
        let first = fmt(input);
        let second = fmt(&first);
        assert_eq!(first, second);
    }

    // --- CRLF ---

    #[test]
    fn test_crlf() {
        let f = IniFormatter;
        let config = FormatConfig::default();
        let result = f.format("[section]\r\nkey = value\r\n", &config).unwrap();
        assert!(result.contains("\r\n"));
    }

    // --- Config: line_ending ---

    fn fmt_with(config: FormatConfig, input: &str) -> String {
        let f = IniFormatter;
        f.format(input, &config).unwrap()
    }

    fn ini_config(options: &[(&str, &str)]) -> FormatConfig {
        let mut config = FormatConfig::default();
        for (key, value) in options {
            config.set_language_option(*key, *value);
        }
        config
    }

    #[test]
    fn test_config_line_ending_crlf() {
        let config = FormatConfig {
            line_ending: Some(reformat_api::formatter::LineEnding::CrLf),
            ..FormatConfig::default()
        };
        let result = fmt_with(config, "[section]\nkey = value");
        assert_eq!(result, "[section]\r\nkey = value\r\n");
    }

    #[test]
    fn test_config_line_ending_lf_override() {
        let config = FormatConfig {
            line_ending: Some(reformat_api::formatter::LineEnding::Lf),
            ..FormatConfig::default()
        };
        let result = fmt_with(config, "[section]\r\nkey = value\r\n");
        assert!(!result.contains("\r\n"));
        assert!(result.contains('\n'));
    }

    // --- New config tests ---

    #[test]
    fn test_ini_no_space_around_equals() {
        let config = ini_config(&[("ini_space_around_equals", "false")]);
        let result = fmt_with(config, "key = value");
        assert_eq!(result, "key=value\n");
    }

    #[test]
    fn test_ini_sort_sections() {
        let config = ini_config(&[("ini_sort_sections", "true")]);
        let input = "[b]\nkey_b = 1\n[a]\nkey_a = 2";
        let result = fmt_with(config, input);
        assert_eq!(result, "[a]\nkey_a = 2\n\n[b]\nkey_b = 1\n");
    }

    #[test]
    fn test_ini_sort_keys() {
        let config = ini_config(&[("ini_sort_keys", "true")]);
        let input = "[section]\nb = 2\na = 1";
        let result = fmt_with(config, input);
        assert_eq!(result, "[section]\na = 1\nb = 2\n");
    }

    #[test]
    fn test_ini_blank_lines_between_sections_2() {
        let config = ini_config(&[("ini_blank_lines_between_sections", "2")]);
        let input = "[section1]\nkey1 = value1\n[section2]\nkey2 = value2";
        let result = fmt_with(config, input);
        assert_eq!(
            result,
            "[section1]\nkey1 = value1\n\n\n[section2]\nkey2 = value2\n"
        );
    }
}

pub fn ini_plugin_metadata() -> PluginMetadata {
    let mut supported_options = reformat_api::formatter::common_option_descriptors();
    supported_options.extend([
        reformat_api::formatter::bool_option("ini_space_around_equals"),
        reformat_api::formatter::bool_option("ini_sort_sections"),
        reformat_api::formatter::bool_option("ini_sort_keys"),
        reformat_api::formatter::int_option("ini_blank_lines_between_sections"),
        reformat_api::formatter::enum_option("ini_comment_style", &["semicolon", "hash"]),
    ]);

    PluginMetadata {
        name: "reformat-plugin-ini".into(),
        version: env!("CARGO_PKG_VERSION").into(),
        api_version: PLUGIN_API_VERSION,
        languages: vec![LanguageDescriptor {
            name: "ini".into(),
            extensions: vec!["ini".into()],
        }],
        supported_options,
    }
}

pub fn ini_plugin_run(request: PluginRequest) -> PluginResponse {
    let source = match request.task.source_utf8() {
        Ok(source) => source,
        Err(error) => return PluginResponse::Error(error),
    };
    let config = match config_from_options(Language::Ini, &request.task.task.options) {
        Ok(config) => config,
        Err(error) => return PluginResponse::Error(PluginError::new(error)),
    };

    match format_with_mode(source, &config, request.task.task.mode) {
        Ok(code) => PluginResponse::Done(FormatOutput::from(code)),
        Err(error) => PluginResponse::Error(PluginError::new(error.to_string())),
    }
}

reformat_api::export_plugin!(ini_plugin_metadata, ini_plugin_run);

#[cfg(test)]
mod plugin_tests {
    use reformat_api::{ContentRef, ExecutionMode, FormatTask, PluginResponse, ResolvedTask};

    use super::*;

    #[test]
    fn metadata_declares_ini_language() {
        let metadata = ini_plugin_metadata();

        assert_eq!(metadata.name, "reformat-plugin-ini");
        assert_eq!(metadata.languages[0].name, "ini");
    }

    #[test]
    fn plugin_formats_ini_with_language_options() {
        let response = ini_plugin_run(reformat_api::PluginRequest {
            task: ResolvedTask {
                task: FormatTask {
                    task_id: 1,
                    parent_task_id: None,
                    slot: None,
                    language: "ini".into(),
                    mode: ExecutionMode::Strict,
                    filepath: Some("test.ini".into()),
                    source_ref: ContentRef {
                        content_id: 1,
                        start: 0,
                        end: 8,
                    },
                    options: serde_json::json!({
                        "ini_space_around_equals": "false"
                    }),
                },
                source: "a = 1".into(),
            },
            child_results: Vec::new(),
        });

        match response {
            PluginResponse::Done(output) => {
                assert_eq!(output.code_utf8().unwrap(), "a=1\n");
            }
            PluginResponse::Spawn(_) => panic!("ini plugin should not spawn child tasks"),
            PluginResponse::Error(error) => panic!("unexpected plugin error: {}", error.message),
        }
    }

    #[test]
    fn plugin_formats_valid_prefix_and_preserves_invalid_suffix_in_editor_mode() {
        let response = ini_plugin_run(reformat_api::PluginRequest {
            task: ResolvedTask {
                task: FormatTask {
                    task_id: 1,
                    parent_task_id: None,
                    slot: None,
                    language: "ini".into(),
                    mode: ExecutionMode::Editor,
                    filepath: Some("test.ini".into()),
                    source_ref: ContentRef {
                        content_id: 1,
                        start: 0,
                        end: 18,
                    },
                    options: serde_json::json!({}),
                },
                source: "key=value\n[broken".into(),
            },
            child_results: Vec::new(),
        });

        match response {
            PluginResponse::Done(output) => {
                assert_eq!(output.code_utf8().unwrap(), "key = value\n[broken\n");
            }
            PluginResponse::Spawn(_) => panic!("ini plugin should not spawn child tasks"),
            PluginResponse::Error(error) => panic!("unexpected plugin error: {}", error.message),
        }
    }
}
