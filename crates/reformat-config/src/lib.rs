use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, anyhow};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

pub const PROJECT_PLUGIN_MANIFEST: &str = "reformat-plugins.json";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct ProjectPluginManifest {
    #[serde(default)]
    pub plugin_dirs: Vec<PathBuf>,
    #[serde(default)]
    pub plugin_files: Vec<PathBuf>,
}

impl ProjectPluginManifest {
    pub fn from_file(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref();
        let contents = fs::read_to_string(path)
            .with_context(|| format!("failed to read plugin manifest {}", path.display()))?;
        let mut manifest: Self = serde_json::from_str(&contents)
            .with_context(|| format!("failed to parse plugin manifest {}", path.display()))?;

        let base_dir = path.parent().unwrap_or_else(|| Path::new("."));
        manifest.plugin_dirs = manifest
            .plugin_dirs
            .into_iter()
            .map(|dir| absolutize_path(base_dir, dir))
            .collect();
        manifest.plugin_files = manifest
            .plugin_files
            .into_iter()
            .map(|file| absolutize_path(base_dir, file))
            .collect();

        Ok(manifest)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct WasmHostConfig {
    pub plugin_dirs: Vec<PathBuf>,
    pub plugin_files: Vec<PathBuf>,
    pub parallelism: Option<usize>,
    pub timeout_ms: Option<u64>,
    pub cache_dir: Option<PathBuf>,
}

impl WasmHostConfig {
    pub fn with_default_plugin_dir() -> Result<Self> {
        Ok(Self {
            plugin_dirs: vec![default_plugin_dir()?],
            plugin_files: Vec::new(),
            parallelism: None,
            timeout_ms: None,
            cache_dir: None,
        })
    }

    pub fn load_project_manifest(path: impl AsRef<Path>) -> Result<Self> {
        let manifest = ProjectPluginManifest::from_file(path)?;
        Ok(Self {
            plugin_dirs: manifest.plugin_dirs,
            plugin_files: manifest.plugin_files,
            parallelism: None,
            timeout_ms: None,
            cache_dir: None,
        })
    }

    pub fn merge(&mut self, other: Self) {
        self.plugin_dirs.extend(other.plugin_dirs);
        self.plugin_files.extend(other.plugin_files);
        if other.parallelism.is_some() {
            self.parallelism = other.parallelism;
        }
        if other.timeout_ms.is_some() {
            self.timeout_ms = other.timeout_ms;
        }
        if other.cache_dir.is_some() {
            self.cache_dir = other.cache_dir;
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct WasmFormatConfig {
    pub common_options: BTreeMap<String, String>,
    pub plugin_options: BTreeMap<String, String>,
    pub common_option_origins: BTreeMap<String, OptionOrigin>,
    pub plugin_option_origins: BTreeMap<String, OptionOrigin>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OptionOrigin {
    pub config_path: PathBuf,
    pub pattern: String,
}

impl WasmFormatConfig {
    pub fn merge(&mut self, other: &Self) {
        for (key, value) in &other.common_options {
            self.common_options.insert(key.clone(), value.clone());
        }
        for (key, value) in &other.plugin_options {
            self.plugin_options.insert(key.clone(), value.clone());
        }
        for (key, origin) in &other.common_option_origins {
            self.common_option_origins
                .insert(key.clone(), origin.clone());
        }
        for (key, origin) in &other.plugin_option_origins {
            self.plugin_option_origins
                .insert(key.clone(), origin.clone());
        }
    }

    pub fn plugin_options_for_language(&self, language: &str) -> Value {
        let prefix = format!("{language}_");
        let mut object = Map::new();

        for (key, value) in &self.common_options {
            object.insert(key.clone(), Value::String(value.clone()));
        }

        for (key, value) in &self.plugin_options {
            if key.starts_with(&prefix) {
                object.insert(key.clone(), Value::String(value.clone()));
            }
        }

        Value::Object(object)
    }

    pub fn plugin_option_origins_for_language(
        &self,
        language: &str,
    ) -> BTreeMap<String, OptionOrigin> {
        let prefix = format!("{language}_");
        let mut origins = BTreeMap::new();

        for (key, origin) in &self.common_option_origins {
            origins.insert(key.clone(), origin.clone());
        }

        for (key, origin) in &self.plugin_option_origins {
            if key.starts_with(&prefix) {
                origins.insert(key.clone(), origin.clone());
            }
        }

        origins
    }
}

pub fn load_format_config(file_path: &Path, language: &str) -> Result<WasmFormatConfig> {
    let abs_path = fs::canonicalize(file_path).unwrap_or_else(|_| file_path.to_path_buf());
    let file_name = abs_path.file_name().and_then(|n| n.to_str()).unwrap_or("");
    let config_files = find_config_files(&abs_path);
    let mut config = WasmFormatConfig::default();

    for config_path in &config_files {
        let rf = parse_file(config_path)?;
        validate_sections(&rf.sections)?;
        let rel_path = relative_to_config_dir(&abs_path, config_path);

        for section in &rf.sections {
            if matches_glob(&rel_path, file_name, &section.pattern) {
                let section_config = apply_properties(
                    &section.properties,
                    config_path.to_path_buf(),
                    section.pattern.clone(),
                )?;
                config.merge(&section_config);
            }
        }
    }

    Ok(WasmFormatConfig {
        common_options: config.common_options,
        common_option_origins: config.common_option_origins,
        plugin_options: config
            .plugin_options
            .into_iter()
            .filter(|(key, _)| key.starts_with(&format!("{language}_")))
            .collect(),
        plugin_option_origins: config
            .plugin_option_origins
            .into_iter()
            .filter(|(key, _)| key.starts_with(&format!("{language}_")))
            .collect(),
    })
}

pub fn load_host_config_for_path(file_path: &Path) -> Result<WasmHostConfig> {
    let abs_path = fs::canonicalize(file_path).unwrap_or_else(|_| file_path.to_path_buf());
    let config_files = find_config_files(&abs_path);
    let mut config = WasmHostConfig::default();

    for config_path in &config_files {
        let mut rf = parse_file(config_path)?;
        validate_sections(&rf.sections)?;
        if let Some(cache_dir) = rf.host_config.cache_dir.take() {
            let base_dir = config_path.parent().unwrap_or_else(|| Path::new("."));
            rf.host_config.cache_dir = Some(absolutize_path(base_dir, cache_dir));
        }
        config.merge(rf.host_config);
    }

    Ok(config)
}

fn validate_sections(sections: &[Section]) -> Result<()> {
    for section in sections {
        let _ = apply_properties(&section.properties, PathBuf::new(), section.pattern.clone())?;
    }

    Ok(())
}

pub fn default_plugin_dir() -> Result<PathBuf> {
    if let Ok(dir) = std::env::var("REFORMAT_PLUGIN_DIR") {
        return Ok(PathBuf::from(dir));
    }

    let home = std::env::var("HOME")
        .context("HOME is not set and REFORMAT_PLUGIN_DIR was not provided")?;

    Ok(PathBuf::from(home).join(".reformat/plugins"))
}

pub fn absolutize_path(base_dir: &Path, path: PathBuf) -> PathBuf {
    if path.is_absolute() {
        path
    } else {
        base_dir.join(path)
    }
}

struct ReformatFile {
    host_config: WasmHostConfig,
    sections: Vec<Section>,
}

struct Section {
    pattern: String,
    properties: Vec<(String, String)>,
}

fn find_config_files(abs_path: &Path) -> Vec<PathBuf> {
    let mut configs = Vec::new();
    let mut current = if abs_path.is_dir() {
        Some(abs_path)
    } else {
        abs_path.parent()
    };

    while let Some(dir) = current {
        let config_path = dir.join(".reformat");
        if config_path.is_file() {
            configs.push(config_path);
            if let Ok(content) = fs::read_to_string(configs.last().unwrap()) {
                if is_root(&content) {
                    break;
                }
            }
        }
        current = dir.parent();
    }

    configs.reverse();
    configs
}

fn is_root(content: &str) -> bool {
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('#') || trimmed.starts_with(';') || trimmed.is_empty() {
            continue;
        }
        if trimmed.starts_with('[') {
            return false;
        }
        if let Some(eq) = trimmed.find('=') {
            let key = trimmed[..eq].trim().to_lowercase();
            let value = trimmed[eq + 1..].trim().to_lowercase();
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

fn parse_file(path: &Path) -> Result<ReformatFile> {
    let content = fs::read_to_string(path)
        .with_context(|| format!("failed to read config file {}", path.display()))?;
    parse_content(&content)
}

fn parse_content(content: &str) -> Result<ReformatFile> {
    let mut host_config = WasmHostConfig::default();
    let mut sections = Vec::new();
    let mut current: Option<Section> = None;

    for line in content.lines() {
        let trimmed = line.trim();

        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with(';') {
            continue;
        }

        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            if let Some(section) = current.take() {
                sections.push(section);
            }
            current = Some(Section {
                pattern: trimmed[1..trimmed.len() - 1].trim().to_string(),
                properties: Vec::new(),
            });
            continue;
        }

        if let Some(eq) = trimmed.find('=') {
            let key = trimmed[..eq].trim().to_lowercase();
            let value = trimmed[eq + 1..].trim().to_string();

            if current.is_none() {
                if key == "root" {
                    continue;
                }
                if apply_host_property(&key, &value, &mut host_config)? {
                    continue;
                }
                if key != "root" {
                    return Err(anyhow!("unsupported top-level key `{key}` in .reformat"));
                }
                continue;
            }

            if let Some(section) = &mut current {
                section.properties.push((key, value));
            }
        }
    }

    if let Some(section) = current {
        sections.push(section);
    }

    Ok(ReformatFile {
        host_config,
        sections,
    })
}

fn apply_host_property(key: &str, value: &str, config: &mut WasmHostConfig) -> Result<bool> {
    match key {
        "wasm_parallelism" => {
            config.parallelism = Some(
                value
                    .parse()
                    .map_err(|_| anyhow!("invalid numeric value for `{key}`: `{value}`"))?,
            );
            Ok(true)
        }
        "wasm_timeout_ms" => {
            config.timeout_ms = Some(
                value
                    .parse()
                    .map_err(|_| anyhow!("invalid numeric value for `{key}`: `{value}`"))?,
            );
            Ok(true)
        }
        "wasm_cache_dir" => {
            config.cache_dir = Some(PathBuf::from(value));
            Ok(true)
        }
        _ => Ok(false),
    }
}

fn apply_properties(
    properties: &[(String, String)],
    config_path: PathBuf,
    pattern: String,
) -> Result<WasmFormatConfig> {
    let mut config = WasmFormatConfig::default();
    let origin = OptionOrigin {
        config_path,
        pattern,
    };

    for (key, value) in properties {
        if is_common_option_key(key) {
            config.common_options.insert(key.clone(), value.clone());
            config
                .common_option_origins
                .insert(key.clone(), origin.clone());
            continue;
        }
        if !is_plugin_option_key(key) {
            return Err(anyhow!(
                "unsupported wasm config key `{key}`; expected a common formatting key or a language-prefixed key like `vue_block_spacing`"
            ));
        }
        config.plugin_options.insert(key.clone(), value.clone());
        config
            .plugin_option_origins
            .insert(key.clone(), origin.clone());
    }

    Ok(config)
}

fn is_common_option_key(key: &str) -> bool {
    const COMMON_KEYS: &[&str] = &[
        "indent_style",
        "indent_size",
        "tab_width",
        "end_of_line",
        "trim_trailing_whitespace",
        "insert_final_newline",
        "max_line_length",
    ];

    COMMON_KEYS.contains(&key)
}

fn is_plugin_option_key(key: &str) -> bool {
    if is_common_option_key(key) {
        return false;
    }

    let Some((prefix, rest)) = key.split_once('_') else {
        return false;
    };

    !prefix.is_empty()
        && !rest.is_empty()
        && prefix
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        && rest
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

fn matches_glob(rel_path: &str, file_name: &str, pattern: &str) -> bool {
    if pattern.contains('/') {
        return glob_match_chars(
            &rel_path.chars().collect::<Vec<_>>(),
            0,
            &pattern.chars().collect::<Vec<_>>(),
            0,
        );
    }

    if glob_match_chars(
        &file_name.chars().collect::<Vec<_>>(),
        0,
        &pattern.chars().collect::<Vec<_>>(),
        0,
    ) {
        return true;
    }

    glob_match_chars(
        &rel_path.chars().collect::<Vec<_>>(),
        0,
        &pattern.chars().collect::<Vec<_>>(),
        0,
    )
}

fn glob_match_chars(text: &[char], ti: usize, pat: &[char], pi: usize) -> bool {
    if pi >= pat.len() {
        return ti >= text.len();
    }

    match pat[pi] {
        '*' => {
            if pi + 1 < pat.len() && pat[pi + 1] == '*' {
                let mut next = pi + 2;
                if next < pat.len() && pat[next] == '/' {
                    next += 1;
                }
                for i in ti..=text.len() {
                    if glob_match_chars(text, i, pat, next) {
                        return true;
                    }
                }
                false
            } else {
                for i in ti..=text.len() {
                    if i > ti && text[i - 1] == '/' {
                        break;
                    }
                    if glob_match_chars(text, i, pat, pi + 1) {
                        return true;
                    }
                }
                false
            }
        }
        '?' => ti < text.len() && text[ti] != '/' && glob_match_chars(text, ti + 1, pat, pi + 1),
        '[' => match_character_class(text, ti, pat, pi),
        '{' => match_brace_group(text, ti, pat, pi),
        ch => ti < text.len() && text[ti] == ch && glob_match_chars(text, ti + 1, pat, pi + 1),
    }
}

fn match_character_class(text: &[char], ti: usize, pat: &[char], pi: usize) -> bool {
    if ti >= text.len() {
        return false;
    }

    let mut i = pi + 1;
    let mut negated = false;
    if i < pat.len() && pat[i] == '!' {
        negated = true;
        i += 1;
    }

    let mut matched = false;
    while i < pat.len() && pat[i] != ']' {
        if i + 2 < pat.len() && pat[i + 1] == '-' && pat[i + 2] != ']' {
            if pat[i] <= text[ti] && text[ti] <= pat[i + 2] {
                matched = true;
            }
            i += 3;
        } else {
            if pat[i] == text[ti] {
                matched = true;
            }
            i += 1;
        }
    }

    if i >= pat.len() || text[ti] == '/' {
        return false;
    }

    (matched != negated) && glob_match_chars(text, ti + 1, pat, i + 1)
}

fn match_brace_group(text: &[char], ti: usize, pat: &[char], pi: usize) -> bool {
    let mut end = pi + 1;
    while end < pat.len() && pat[end] != '}' {
        end += 1;
    }
    if end >= pat.len() {
        return false;
    }

    let body: String = pat[pi + 1..end].iter().collect();
    for option in body.split(',') {
        let mut expanded = Vec::new();
        expanded.extend_from_slice(&pat[..pi]);
        expanded.extend(option.chars());
        expanded.extend_from_slice(&pat[end + 1..]);
        if glob_match_chars(text, ti, &expanded, pi) {
            return true;
        }
    }

    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manifest_resolves_relative_paths() {
        let temp_dir = std::env::temp_dir().join("reformat-config-test");
        fs::create_dir_all(&temp_dir).unwrap();
        let manifest_path = temp_dir.join(PROJECT_PLUGIN_MANIFEST);
        fs::write(
            &manifest_path,
            r#"{
  "plugin_dirs": ["plugins"],
  "plugin_files": ["plugins/a.wasm"]
}"#,
        )
        .unwrap();

        let manifest = ProjectPluginManifest::from_file(&manifest_path).unwrap();

        assert_eq!(manifest.plugin_dirs, vec![temp_dir.join("plugins")]);
        assert_eq!(manifest.plugin_files, vec![temp_dir.join("plugins/a.wasm")]);
    }

    #[test]
    fn load_format_config_inherits_until_root_and_filters_by_language() {
        let temp_dir = std::env::temp_dir().join("reformat-wasm-reformat-config-test");
        let root = temp_dir.join("root");
        let child = root.join("child");
        let nested = child.join("nested");
        fs::create_dir_all(&nested).unwrap();
        fs::write(
            root.join(".reformat"),
            "[*]\nindent_size = 2\njson_sort_keys = false\nvue_block_spacing = false\n",
        )
        .unwrap();
        fs::write(
            child.join(".reformat"),
            "root = true\n[**/*.vue]\nvue_block_spacing = true\nhtml_quote_style = single\n",
        )
        .unwrap();
        let file = nested.join("component.vue");
        fs::write(&file, "<template/>").unwrap();

        let config = load_format_config(&file, "vue").unwrap();

        assert_eq!(
            config.plugin_options,
            BTreeMap::from([("vue_block_spacing".into(), "true".into())])
        );
        assert!(config.common_options.is_empty());
    }

    #[test]
    fn load_format_config_ignores_non_matching_prefixed_section_keys() {
        let temp_dir = std::env::temp_dir().join("reformat-wasm-invalid-config-test");
        fs::create_dir_all(&temp_dir).unwrap();
        let file = temp_dir.join("a.vue");
        let config = temp_dir.join(".reformat");
        fs::write(&file, "<template/>").unwrap();
        fs::write(
            &config,
            "[*.vue]\nunknown_option = 2\nvue_block_spacing = true\n",
        )
        .unwrap();

        let resolved = load_format_config(&file, "vue").unwrap();

        assert_eq!(
            resolved.plugin_options,
            BTreeMap::from([("vue_block_spacing".into(), "true".into())])
        );
    }

    #[test]
    fn load_host_config_for_path_inherits_top_level_host_keys() {
        let temp_dir = std::env::temp_dir().join("reformat-host-config-test");
        let root = temp_dir.join("root");
        let child = root.join("child");
        let nested = child.join("nested");
        fs::create_dir_all(&nested).unwrap();
        fs::write(
            root.join(".reformat"),
            "wasm_parallelism = 4\nwasm_timeout_ms = 1000\n",
        )
        .unwrap();
        fs::write(
            child.join(".reformat"),
            "root = true\nwasm_parallelism = 2\nwasm_timeout_ms = 250\nwasm_cache_dir = .cache/reformat\n[*]\nvue_block_spacing = true\n",
        )
        .unwrap();
        let file = nested.join("component.vue");
        fs::write(&file, "<template/>").unwrap();

        let config = load_host_config_for_path(&file).unwrap();

        assert_eq!(config.parallelism, Some(2));
        assert_eq!(config.timeout_ms, Some(250));
        let cache_dir = config.cache_dir.expect("cache dir should be resolved");
        assert!(cache_dir.ends_with("root/child/.cache/reformat"));
    }

    #[test]
    fn plugin_options_for_language_keeps_full_keys() {
        let config = WasmFormatConfig {
            common_options: BTreeMap::from([("indent_size".into(), "2".into())]),
            plugin_options: BTreeMap::from([
                ("vue_block_spacing".into(), "true".into()),
                ("json_sort_keys".into(), "false".into()),
            ]),
            common_option_origins: BTreeMap::new(),
            plugin_option_origins: BTreeMap::new(),
        };

        assert_eq!(
            config.plugin_options_for_language("vue"),
            serde_json::json!({
                "indent_size": "2",
                "vue_block_spacing": "true"
            })
        );
    }

    #[test]
    fn load_format_config_tracks_option_origin_for_last_matching_section() {
        let temp_dir = std::env::temp_dir().join("reformat-option-origin-test");
        let root = temp_dir.join("root");
        let child = root.join("child");
        fs::create_dir_all(&child).unwrap();

        let root_config = root.join(".reformat");
        fs::write(&root_config, "[**/*.vue]\nvue_block_spacing = false\n").unwrap();

        let child_config = child.join(".reformat");
        fs::write(
            &child_config,
            "root = true\n[component.vue]\nvue_block_spacing = true\n",
        )
        .unwrap();

        let file = child.join("component.vue");
        fs::write(&file, "<template/>").unwrap();

        let resolved = load_format_config(&file, "vue").unwrap();
        let origins = resolved.plugin_option_origins_for_language("vue");
        let origin = origins.get("vue_block_spacing").unwrap();

        assert_eq!(
            fs::canonicalize(&origin.config_path).unwrap(),
            fs::canonicalize(&child_config).unwrap()
        );
        assert_eq!(origin.pattern, "component.vue");
    }
}
