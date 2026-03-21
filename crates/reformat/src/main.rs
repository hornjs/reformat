use std::{
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, anyhow};
use clap::Parser;
use reformat_api::{ExecutionMode, UnknownPluginOptionMode, sanitize_plugin_options};
use reformat_config::{
    PROJECT_PLUGIN_MANIFEST, WasmHostConfig, load_format_config, load_host_config_for_path,
};
use reformat_host::{PluginRegistry, TaskCenter, TaskCenterSettings};

#[derive(Parser)]
#[command(name = "reformat")]
#[command(about = "A wasm-plugin-based code formatter")]
struct Cli {
    /// Files to format
    #[arg(required_unless_present = "stdin", num_args = 1..)]
    paths: Vec<PathBuf>,

    /// Read input from stdin
    #[arg(long)]
    stdin: bool,

    /// File path used to determine language when reading from stdin
    #[arg(long)]
    stdin_filepath: Option<PathBuf>,

    /// Explicit language name override
    #[arg(long)]
    language: Option<String>,

    /// Write output back to file
    #[arg(short, long)]
    write: bool,

    /// Plugin manifest file
    #[arg(long)]
    plugin_manifest: Option<PathBuf>,

    /// Additional plugin directory
    #[arg(long)]
    plugin_dir: Vec<PathBuf>,

    /// Print resolved runtime and plugin config instead of formatting
    #[arg(long)]
    show_runtime_config: bool,

    /// Treat unknown plugin options from .reformat as errors instead of warnings
    #[arg(long)]
    strict_config: bool,

    /// Use editor-friendly formatting behavior for incomplete input
    #[arg(long)]
    editor: bool,
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    let (registry, settings) = load_runtime(&cli)?;
    if cli.show_runtime_config {
        print_runtime_config(&cli, &registry, &settings)?;
        return Ok(());
    }

    validate_resolved_config(&cli, &registry)?;

    let task_center = TaskCenter::new_with_settings_and_option_resolver(
        registry,
        settings,
        |language, filepath| {
            let Some(filepath) = filepath else {
                return Ok(serde_json::Value::Null);
            };

            Ok(load_format_config(Path::new(filepath), language)?
                .plugin_options_for_language(language))
        },
    )?;

    if cli.stdin {
        let source = read_stdin()?;
        let filepath = cli.stdin_filepath.clone();
        let language = language_for_input(
            task_center.registry(),
            cli.language.clone(),
            filepath.as_deref(),
        )?;
        let output = task_center.run_root(
            language,
            source,
            filepath.as_ref().map(|path| path.display().to_string()),
            serde_json::Value::Null,
            execution_mode(&cli),
        )?;

        io::stdout().write_all(&output.code)?;
        return Ok(());
    }

    let input_paths = collect_input_paths(&cli.paths, task_center.registry())?;

    for path in &input_paths {
        let source = fs::read_to_string(path)
            .with_context(|| format!("failed to read {}", path.display()))?;
        let language =
            language_for_input(task_center.registry(), cli.language.clone(), Some(path))?;
        let output = task_center.run_root(
            language,
            source,
            Some(path.display().to_string()),
            serde_json::Value::Null,
            execution_mode(&cli),
        )?;

        if cli.write {
            fs::write(path, output.code)
                .with_context(|| format!("failed to write {}", path.display()))?;
        } else {
            if input_paths.len() > 1 {
                println!("==> {} <==", path.display());
            }
            io::stdout().write_all(&output.code)?;
            if !output.code.ends_with(b"\n") {
                println!();
            }
        }
    }

    Ok(())
}

fn print_runtime_config(
    cli: &Cli,
    registry: &PluginRegistry,
    settings: &TaskCenterSettings,
) -> Result<()> {
    let inputs = if cli.stdin {
        vec![cli.stdin_filepath.clone()]
    } else {
        collect_input_paths(&cli.paths, registry)?
            .into_iter()
            .map(Some)
            .collect()
    };

    let files = inputs
        .into_iter()
        .map(|path| {
            let language = language_for_input(registry, cli.language.clone(), path.as_deref())?;
            let host_config = path
                .as_deref()
                .map(load_host_config_for_path)
                .transpose()?
                .unwrap_or_default();
            let (plugin_options, warnings) = path
                .as_deref()
                .map(|path| resolve_plugin_options_for_cli(cli, registry, path, &language))
                .transpose()?
                .unwrap_or((serde_json::Value::Null, Vec::new()));
            let plugin_metadata = registry.metadata_for_language(&language);

            Ok(serde_json::json!({
                "filepath": path.as_ref().map(|path| path.display().to_string()),
                "language": language,
                "execution_mode": execution_mode(cli),
                "host_config": host_config_json(&host_config),
                "plugin_options": plugin_options,
                "warnings": warnings,
                "plugin_metadata": plugin_metadata.as_ref().map(plugin_metadata_json),
            }))
        })
        .collect::<Result<Vec<_>>>()?;

    let report = serde_json::json!({
        "runtime_settings": runtime_settings_json(settings),
        "execution_mode": execution_mode(cli),
        "files": files,
    });

    println!(
        "{}",
        serde_json::to_string_pretty(&report).context("failed to encode runtime config report")?
    );
    Ok(())
}

fn validate_resolved_config(cli: &Cli, registry: &PluginRegistry) -> Result<()> {
    if cli.stdin {
        if let Some(path) = cli.stdin_filepath.as_deref() {
            let language = language_for_input(registry, cli.language.clone(), Some(path))?;
            let _ = resolve_plugin_options_for_cli(cli, registry, path, &language)?;
        }
        return Ok(());
    }

    for path in collect_input_paths(&cli.paths, registry)? {
        let language = language_for_input(registry, cli.language.clone(), Some(&path))?;
        let _ = resolve_plugin_options_for_cli(cli, registry, &path, &language)?;
    }

    Ok(())
}

fn resolve_plugin_options_for_cli(
    cli: &Cli,
    registry: &PluginRegistry,
    path: &Path,
    language: &str,
) -> Result<(serde_json::Value, Vec<String>)> {
    let resolved = load_format_config(path, language)?;
    let options = resolved.plugin_options_for_language(language);
    let origins = resolved.plugin_option_origins_for_language(language);
    let metadata = registry
        .metadata_for_language(language)
        .ok_or_else(|| anyhow!("no plugin registered for language {}", language))?;
    let mode = if cli.strict_config {
        UnknownPluginOptionMode::Error
    } else {
        UnknownPluginOptionMode::Warn
    };
    let (sanitized, warnings) = sanitize_plugin_options(&metadata, &options, mode)
        .with_context(|| format!("invalid .reformat options for language `{language}`"))?;
    let warnings = warnings
        .into_iter()
        .map(|warning| {
            let value_suffix = options
                .as_object()
                .and_then(|object| object.get(&warning.key))
                .and_then(|value| value.as_str())
                .map(|value| format!(" (value: `{value}`)"))
                .unwrap_or_default();
            if let Some(origin) = origins.get(&warning.key) {
                let config_path = if origin.config_path.as_os_str().is_empty() {
                    ".reformat".to_string()
                } else {
                    origin.config_path.display().to_string()
                };
                format!(
                    "{} [{}]: {}{}",
                    config_path, origin.pattern, warning.message, value_suffix
                )
            } else {
                format!("{}{}", warning.message, value_suffix)
            }
        })
        .collect::<Vec<_>>();

    for warning in &warnings {
        if !cli.show_runtime_config {
            eprintln!("warning: {warning}");
        }
    }

    Ok((sanitized, warnings))
}

fn runtime_settings_json(settings: &TaskCenterSettings) -> serde_json::Value {
    serde_json::json!({
        "parallelism": settings.parallelism,
        "timeout_ms": settings.timeout_ms,
        "cache_dir": settings.cache_dir.as_ref().map(|path| path.display().to_string()),
    })
}

fn execution_mode(cli: &Cli) -> ExecutionMode {
    if cli.editor {
        ExecutionMode::Editor
    } else {
        ExecutionMode::Strict
    }
}

fn host_config_json(config: &WasmHostConfig) -> serde_json::Value {
    serde_json::json!({
        "plugin_dirs": config
            .plugin_dirs
            .iter()
            .map(|path| path.display().to_string())
            .collect::<Vec<_>>(),
        "plugin_files": config
            .plugin_files
            .iter()
            .map(|path| path.display().to_string())
            .collect::<Vec<_>>(),
        "parallelism": config.parallelism,
        "timeout_ms": config.timeout_ms,
        "cache_dir": config.cache_dir.as_ref().map(|path| path.display().to_string()),
    })
}

fn plugin_metadata_json(metadata: &reformat_api::PluginMetadata) -> serde_json::Value {
    serde_json::json!({
        "name": metadata.name,
        "version": metadata.version,
        "api_version": metadata.api_version,
        "languages": metadata.languages.iter().map(|language| serde_json::json!({
            "name": language.name,
            "extensions": language.extensions,
        })).collect::<Vec<_>>(),
        "supported_options": metadata.supported_options.iter().map(|option| serde_json::json!({
            "key": option.key,
            "value_type": option.value_type,
            "accepted_values": option.accepted_values,
        })).collect::<Vec<_>>(),
    })
}

fn collect_input_paths(paths: &[PathBuf], registry: &PluginRegistry) -> Result<Vec<PathBuf>> {
    let mut collected = Vec::new();

    for path in paths {
        if path.is_file() {
            if is_supported_input_path(path, registry) {
                collected.push(path.clone());
            }
            continue;
        }

        if path.is_dir() {
            collect_dir_paths(path, &mut collected, registry)?;
            continue;
        }

        return Err(anyhow!("path does not exist: {}", path.display()));
    }

    if collected.is_empty() {
        return Err(anyhow!("no supported input files found"));
    }

    collected.sort();
    collected.dedup();

    Ok(collected)
}

fn collect_dir_paths(
    dir: &Path,
    collected: &mut Vec<PathBuf>,
    registry: &PluginRegistry,
) -> Result<()> {
    for entry in
        fs::read_dir(dir).with_context(|| format!("failed to read directory {}", dir.display()))?
    {
        let entry = entry.with_context(|| format!("failed to read entry in {}", dir.display()))?;
        let path = entry.path();

        if path.is_dir() {
            collect_dir_paths(&path, collected, registry)?;
        } else if path.is_file() && is_supported_input_path(&path, registry) {
            collected.push(path);
        }
    }

    Ok(())
}

fn is_supported_input_path(path: &Path, registry: &PluginRegistry) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .map(|ext| registry.supports_extension(ext))
        .unwrap_or(false)
}

fn load_runtime(cli: &Cli) -> Result<(PluginRegistry, TaskCenterSettings)> {
    let mut registry = PluginRegistry::default();
    let mut config = WasmHostConfig::default();

    if let Some(manifest) = manifest_path(cli)? {
        config.merge(WasmHostConfig::load_project_manifest(manifest)?);
    }

    for dir in &cli.plugin_dir {
        config.plugin_dirs.push(dir.clone());
    }

    if config.plugin_dirs.is_empty() && config.plugin_files.is_empty() {
        if let Ok(defaults) = WasmHostConfig::with_default_plugin_dir() {
            config.merge(defaults);
        }
    }

    if let Some(config_path) = host_config_lookup_path(cli) {
        config.merge(load_host_config_for_path(&config_path)?);
    }

    registry.load_host_config(&config)?;

    let settings = TaskCenterSettings {
        parallelism: config.parallelism,
        timeout_ms: config.timeout_ms,
        cache_dir: config.cache_dir,
    };

    Ok((registry, settings))
}

fn manifest_path(cli: &Cli) -> Result<Option<PathBuf>> {
    if let Some(path) = &cli.plugin_manifest {
        return Ok(Some(path.clone()));
    }

    let search_base = if cli.stdin {
        cli.stdin_filepath
            .as_ref()
            .and_then(|path| path.parent().map(Path::to_path_buf))
    } else {
        cli.paths
            .first()
            .and_then(|path| path.parent().map(Path::to_path_buf))
    };

    let Some(base) = search_base else {
        return Ok(None);
    };
    let manifest = base.join(PROJECT_PLUGIN_MANIFEST);

    if manifest.exists() {
        Ok(Some(manifest))
    } else {
        Ok(None)
    }
}

fn host_config_lookup_path(cli: &Cli) -> Option<PathBuf> {
    if cli.stdin {
        return cli.stdin_filepath.clone();
    }

    cli.paths.first().cloned()
}

fn language_for_input(
    registry: &PluginRegistry,
    explicit: Option<String>,
    path: Option<&Path>,
) -> Result<String> {
    if let Some(language) = explicit {
        return Ok(language);
    }

    let ext = path
        .and_then(|path| path.extension())
        .and_then(|ext| ext.to_str())
        .ok_or_else(|| anyhow!("language is required when file extension is unavailable"))?;

    registry
        .language_for_extension(ext)
        .map(str::to_string)
        .ok_or_else(|| anyhow!("unsupported plugin language for extension .{ext}"))
}

fn read_stdin() -> Result<String> {
    let mut input = String::new();
    io::stdin()
        .read_to_string(&mut input)
        .context("failed to read stdin")?;
    Ok(input)
}

#[cfg(test)]
mod tests {
    use super::*;
    use reformat_api::{
        LanguageDescriptor, PLUGIN_API_VERSION, Plugin, PluginMetadata, PluginOptionDescriptor,
        PluginOptionType, PluginRequest, PluginResponse,
    };
    use std::sync::atomic::{AtomicUsize, Ordering};

    static TEMP_DIR_COUNTER: AtomicUsize = AtomicUsize::new(0);

    struct TestPlugin {
        language: &'static str,
        extensions: &'static [&'static str],
    }

    impl Plugin for TestPlugin {
        fn metadata(&self) -> PluginMetadata {
            PluginMetadata {
                name: format!("test-{}", self.language),
                version: "0.0.1".into(),
                api_version: PLUGIN_API_VERSION,
                languages: vec![LanguageDescriptor {
                    name: self.language.into(),
                    extensions: self.extensions.iter().map(|ext| (*ext).into()).collect(),
                }],
                supported_options: Vec::new(),
            }
        }

        fn run(&self, _request: PluginRequest) -> PluginResponse {
            PluginResponse::Error(reformat_api::PluginError::new("not used"))
        }
    }

    fn test_registry() -> PluginRegistry {
        let mut registry = PluginRegistry::default();
        registry.register(TestPlugin {
            language: "json",
            extensions: &["json"],
        });
        registry.register(TestPlugin {
            language: "vue",
            extensions: &["vue"],
        });
        registry
    }

    #[test]
    fn language_detection_from_extension() {
        assert_eq!(
            language_for_input(&test_registry(), None, Some(Path::new("a.json"))).unwrap(),
            "json"
        );
        assert_eq!(
            language_for_input(&test_registry(), None, Some(Path::new("a.vue"))).unwrap(),
            "vue"
        );
    }

    #[test]
    fn explicit_language_wins() {
        assert_eq!(
            language_for_input(
                &test_registry(),
                Some("custom".into()),
                Some(Path::new("a.json"))
            )
            .unwrap(),
            "custom"
        );
    }

    #[test]
    fn collect_input_paths_recurses_directories() {
        let temp_dir = unique_temp_dir();
        fs::create_dir_all(temp_dir.join("nested")).unwrap();
        fs::write(temp_dir.join("a.json"), "{}").unwrap();
        fs::write(temp_dir.join("nested/b.vue"), "<template/>").unwrap();
        fs::write(temp_dir.join("nested/c.txt"), "skip").unwrap();

        let paths = collect_input_paths(&[temp_dir.clone()], &test_registry()).unwrap();

        assert_eq!(
            paths,
            vec![temp_dir.join("a.json"), temp_dir.join("nested/b.vue")]
        );
    }

    #[test]
    fn collect_input_paths_rejects_empty_supported_set() {
        let temp_dir = unique_temp_dir();
        fs::create_dir_all(&temp_dir).unwrap();
        fs::write(temp_dir.join("a.txt"), "x").unwrap();

        let error = collect_input_paths(&[temp_dir], &test_registry())
            .unwrap_err()
            .to_string();

        assert!(error.contains("no supported input files found"));
    }

    #[test]
    fn runtime_settings_json_includes_shared_host_keys() {
        let settings = TaskCenterSettings {
            parallelism: Some(4),
            timeout_ms: Some(250),
            cache_dir: Some(PathBuf::from("/tmp/reformat-cache")),
        };

        assert_eq!(
            runtime_settings_json(&settings),
            serde_json::json!({
                "parallelism": 4,
                "timeout_ms": 250,
                "cache_dir": "/tmp/reformat-cache",
            })
        );
    }

    #[test]
    fn plugin_metadata_json_includes_supported_options() {
        let metadata = PluginMetadata {
            name: "test-json".into(),
            version: "0.0.1".into(),
            api_version: PLUGIN_API_VERSION,
            languages: vec![LanguageDescriptor {
                name: "json".into(),
                extensions: vec!["json".into()],
            }],
            supported_options: vec![PluginOptionDescriptor {
                key: "json_sort_keys".into(),
                value_type: PluginOptionType::Boolean,
                accepted_values: Vec::new(),
            }],
        };

        assert_eq!(
            plugin_metadata_json(&metadata),
            serde_json::json!({
                "name": "test-json",
                "version": "0.0.1",
                "api_version": PLUGIN_API_VERSION,
                "languages": [{
                    "name": "json",
                    "extensions": ["json"],
                }],
                "supported_options": [{
                    "key": "json_sort_keys",
                    "value_type": "boolean",
                    "accepted_values": [],
                }],
            })
        );
    }

    fn unique_temp_dir() -> PathBuf {
        let unique = TEMP_DIR_COUNTER.fetch_add(1, Ordering::SeqCst);
        std::env::temp_dir().join(format!("reformat-{}-{unique}", std::process::id()))
    }
}
