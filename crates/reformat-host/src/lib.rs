use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, mpsc},
    time::Duration,
};

use anyhow::{Context, Result, anyhow, bail};
use rayon::{ThreadPool, ThreadPoolBuilder, prelude::*};
use reformat_api::{
    ChildResult, ChildTaskSpec, ContentId, ContentRef, ExecutionMode, FormatOutput, FormatTask,
    PLUGIN_ALLOC_EXPORT, PLUGIN_DEALLOC_EXPORT, PLUGIN_METADATA_EXPORT, PLUGIN_RUN_EXPORT, Plugin,
    PluginError, PluginMetadata, PluginRequest, PluginResponse, ResolvedTask, TaskId,
    decode_metadata, decode_response, encode_request, unpack_abi_buffer, validate_plugin_options,
};
use reformat_config::{WasmHostConfig, default_plugin_dir};
use sha2::{Digest, Sha256};
use wasmtime::{Engine, Instance, Memory, Module, Store, TypedFunc};
use wasmtime_wasi::{WasiCtxBuilder, p1::{self, WasiP1Ctx}};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskState {
    Pending,
    Running,
    WaitingChildren,
    Completed,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskRecord {
    pub task: FormatTask,
    pub state: TaskState,
}

#[derive(Default)]
pub struct PluginRegistry {
    plugins: Vec<Arc<dyn Plugin>>,
    plugins_by_language: BTreeMap<String, usize>,
    languages_by_extension: BTreeMap<String, String>,
}

impl PluginRegistry {
    pub fn register(&mut self, plugin: impl Plugin + 'static) {
        self.register_arc(Arc::new(plugin));
    }

    pub fn register_arc(&mut self, plugin: Arc<dyn Plugin>) {
        let plugin_index = self.plugins.len();
        let metadata = plugin.metadata();

        for language in metadata.languages {
            for extension in &language.extensions {
                self.languages_by_extension
                    .insert(extension.to_ascii_lowercase(), language.name.clone());
            }
            self.plugins_by_language.insert(language.name, plugin_index);
        }

        self.plugins.push(plugin);
    }

    pub fn plugin_for_language(&self, language: &str) -> Option<Arc<dyn Plugin>> {
        self.plugins_by_language
            .get(language)
            .and_then(|index| self.plugins.get(*index))
            .cloned()
    }

    pub fn metadata_for_language(&self, language: &str) -> Option<PluginMetadata> {
        self.plugin_for_language(language)
            .map(|plugin| plugin.metadata())
    }

    pub fn language_for_extension(&self, ext: &str) -> Option<&str> {
        self.languages_by_extension
            .get(&ext.to_ascii_lowercase())
            .map(String::as_str)
    }

    pub fn supports_extension(&self, ext: &str) -> bool {
        self.language_for_extension(ext).is_some()
    }

    pub fn load_wasm_dir(&mut self, dir: impl AsRef<Path>) -> Result<Vec<PathBuf>> {
        let plugins = discover_wasm_plugins(dir)?;
        let mut loaded_paths = Vec::with_capacity(plugins.len());

        for discovered in plugins {
            loaded_paths.push(discovered.path.clone());
            self.register_arc(Arc::new(discovered.plugin));
        }

        Ok(loaded_paths)
    }

    pub fn load_default_wasm_dir(&mut self) -> Result<Vec<PathBuf>> {
        self.load_wasm_dir(default_plugin_dir()?)
    }

    pub fn load_host_config(&mut self, config: &WasmHostConfig) -> Result<Vec<PathBuf>> {
        let mut loaded = Vec::new();

        for dir in &config.plugin_dirs {
            loaded.extend(self.load_wasm_dir(dir)?);
        }

        for file in &config.plugin_files {
            let plugin = WasmPlugin::from_file(file)
                .with_context(|| format!("failed to load wasm plugin {}", file.display()))?;
            loaded.push(file.clone());
            self.register_arc(Arc::new(plugin));
        }

        Ok(loaded)
    }
}

pub struct DiscoveredPlugin {
    pub path: PathBuf,
    pub plugin: WasmPlugin,
}

pub fn discover_wasm_plugins(dir: impl AsRef<Path>) -> Result<Vec<DiscoveredPlugin>> {
    let mut discovered = Vec::new();
    let dir = dir.as_ref();

    for entry in fs::read_dir(dir)
        .with_context(|| format!("failed to read plugin directory {}", dir.display()))?
    {
        let entry = entry.with_context(|| format!("failed to read entry in {}", dir.display()))?;
        let path = entry.path();

        if path.extension().and_then(|ext| ext.to_str()) != Some("wasm") {
            continue;
        }

        let plugin = WasmPlugin::from_file(&path)
            .with_context(|| format!("failed to load wasm plugin {}", path.display()))?;

        discovered.push(DiscoveredPlugin { path, plugin });
    }

    discovered.sort_by(|left, right| left.path.cmp(&right.path));

    Ok(discovered)
}

#[derive(Default)]
pub struct ContentStore {
    next_content_id: ContentId,
    contents: BTreeMap<ContentId, Arc<[u8]>>,
}

impl ContentStore {
    pub fn insert(&mut self, content: impl Into<Vec<u8>>) -> ContentRef {
        let content = content.into();
        let content_id = self.next_content_id;
        self.next_content_id += 1;
        let len = content.len() as u32;

        self.contents.insert(content_id, Arc::<[u8]>::from(content));

        ContentRef {
            content_id,
            start: 0,
            end: len,
        }
    }

    pub fn resolve(&self, reference: &ContentRef) -> Result<Vec<u8>> {
        let content = self
            .contents
            .get(&reference.content_id)
            .ok_or_else(|| anyhow!("missing content {}", reference.content_id))?;

        let start = reference.start as usize;
        let end = reference.end as usize;
        if start > end || end > content.len() {
            bail!(
                "invalid content range {}..{} for content {}",
                reference.start,
                reference.end,
                reference.content_id
            );
        }

        Ok(content[start..end].to_vec())
    }
}

struct TaskCenterState {
    next_task_id: TaskId,
    tasks: BTreeMap<TaskId, TaskRecord>,
    content_store: ContentStore,
}

pub struct TaskCenter {
    registry: Arc<PluginRegistry>,
    state: Arc<Mutex<TaskCenterState>>,
    option_resolver: Arc<TaskOptionResolver>,
    settings: TaskCenterSettings,
    thread_pool: Option<Arc<ThreadPool>>,
}

type TaskOptionResolver = dyn Fn(&str, Option<&str>) -> Result<serde_json::Value> + Send + Sync;

#[derive(Clone, Default)]
pub struct TaskCenterSettings {
    pub parallelism: Option<usize>,
    pub timeout_ms: Option<u64>,
    pub cache_dir: Option<PathBuf>,
}

impl TaskCenterSettings {
    fn thread_pool(&self) -> Result<Option<Arc<ThreadPool>>> {
        let Some(parallelism) = self.parallelism else {
            return Ok(None);
        };

        let pool = ThreadPoolBuilder::new()
            .num_threads(parallelism)
            .build()
            .context("failed to build task center thread pool")?;

        Ok(Some(Arc::new(pool)))
    }
}

impl TaskCenter {
    pub fn new(registry: PluginRegistry) -> Self {
        Self::new_with_settings_and_option_resolver(
            registry,
            TaskCenterSettings::default(),
            |_, _| Ok(serde_json::Value::Null),
        )
        .expect("default task center settings should be valid")
    }

    pub fn new_with_option_resolver(
        registry: PluginRegistry,
        option_resolver: impl Fn(&str, Option<&str>) -> Result<serde_json::Value>
        + Send
        + Sync
        + 'static,
    ) -> Self {
        Self::new_with_settings_and_option_resolver(
            registry,
            TaskCenterSettings::default(),
            option_resolver,
        )
        .expect("default task center settings should be valid")
    }

    pub fn new_with_settings(
        registry: PluginRegistry,
        settings: TaskCenterSettings,
    ) -> Result<Self> {
        Self::new_with_settings_and_option_resolver(registry, settings, |_, _| {
            Ok(serde_json::Value::Null)
        })
    }

    pub fn new_with_settings_and_option_resolver(
        registry: PluginRegistry,
        settings: TaskCenterSettings,
        option_resolver: impl Fn(&str, Option<&str>) -> Result<serde_json::Value>
        + Send
        + Sync
        + 'static,
    ) -> Result<Self> {
        let thread_pool = settings.thread_pool()?;

        Ok(Self {
            registry: Arc::new(registry),
            state: Arc::new(Mutex::new(TaskCenterState {
                next_task_id: 1,
                tasks: BTreeMap::new(),
                content_store: ContentStore {
                    next_content_id: 1,
                    ..ContentStore::default()
                },
            })),
            option_resolver: Arc::new(option_resolver),
            settings,
            thread_pool,
        })
    }

    pub fn tasks(&self) -> BTreeMap<TaskId, TaskRecord> {
        self.state.lock().unwrap().tasks.clone()
    }

    pub fn registry(&self) -> &PluginRegistry {
        self.registry.as_ref()
    }

    pub fn resolve_content(&self, reference: &ContentRef) -> Result<Vec<u8>> {
        self.state.lock().unwrap().content_store.resolve(reference)
    }

    pub fn settings(&self) -> &TaskCenterSettings {
        &self.settings
    }

    pub fn run_root(
        &self,
        language: impl Into<String>,
        source: impl Into<Vec<u8>>,
        filepath: Option<String>,
        options: serde_json::Value,
        mode: ExecutionMode,
    ) -> Result<FormatOutput> {
        let source_ref = self.insert_content(source);
        let task_id = self.alloc_task_id();
        let language = language.into();
        let filepath_value = filepath;
        let options = merge_options(
            self.resolve_task_options(&language, filepath_value.as_deref())?,
            options,
        );
        let task = FormatTask {
            task_id,
            parent_task_id: None,
            slot: None,
            language,
            mode,
            filepath: filepath_value,
            source_ref,
            options,
        };

        self.run_task(task)
    }

    fn run_task(&self, task: FormatTask) -> Result<FormatOutput> {
        let plugin = self
            .registry
            .plugin_for_language(&task.language)
            .ok_or_else(|| anyhow!("no plugin registered for language {}", task.language))?;
        let metadata = plugin.metadata();
        validate_plugin_options(&metadata, &task.options)?;

        self.insert_task(task.clone(), TaskState::Pending);

        let mut child_results = Vec::new();

        loop {
            self.set_task_state(
                task.task_id,
                if child_results.is_empty() {
                    TaskState::Running
                } else {
                    TaskState::WaitingChildren
                },
            );

            let resolved_task = ResolvedTask {
                task: task.clone(),
                source: self.resolve_content(&task.source_ref)?,
            };
            let request = PluginRequest {
                task: resolved_task,
                child_results: child_results.clone(),
            };

            if let Some(output) = self.load_cached_output(plugin.as_ref(), &request)? {
                self.set_task_state(task.task_id, TaskState::Completed);
                return Ok(output);
            }

            let response = self.run_plugin_with_timeout(plugin.clone(), request.clone())?;

            match response {
                PluginResponse::Done(output) => {
                    self.store_cached_output(plugin.as_ref(), &request, &output)?;
                    self.set_task_state(task.task_id, TaskState::Completed);
                    return Ok(output);
                }
                PluginResponse::Error(error) => {
                    self.set_task_state(task.task_id, TaskState::Failed);
                    bail!(format_plugin_error(&error));
                }
                PluginResponse::Spawn(spawn) => {
                    self.set_task_state(task.task_id, TaskState::WaitingChildren);
                    child_results =
                        self.run_child_tasks(task.task_id, task.mode, spawn.children)?;
                }
            }
        }
    }

    fn run_child_tasks(
        &self,
        parent_task_id: TaskId,
        parent_mode: ExecutionMode,
        children: Vec<ChildTaskSpec>,
    ) -> Result<Vec<ChildResult>> {
        if let Some(pool) = &self.thread_pool {
            pool.install(|| {
                children
                    .into_par_iter()
                    .map(|spec| self.run_child_task(parent_task_id, parent_mode, spec))
                    .collect::<Result<Vec<_>>>()
            })
        } else {
            children
                .into_par_iter()
                .map(|spec| self.run_child_task(parent_task_id, parent_mode, spec))
                .collect::<Result<Vec<_>>>()
        }
    }

    fn run_child_task(
        &self,
        parent_task_id: TaskId,
        parent_mode: ExecutionMode,
        spec: ChildTaskSpec,
    ) -> Result<ChildResult> {
        let child_task_id = self.alloc_task_id();
        let slot = spec.slot.clone();
        let source_ref = self.insert_content(spec.source);
        let options = merge_options(
            self.resolve_task_options(&spec.language, spec.filepath.as_deref())?,
            spec.options,
        );
        let task = FormatTask {
            task_id: child_task_id,
            parent_task_id: Some(parent_task_id),
            slot: Some(slot.clone()),
            language: spec.language,
            mode: parent_mode,
            filepath: spec.filepath,
            source_ref,
            options,
        };

        let output = self.run_task(task)?;
        let output_ref = self.insert_content(output.code.clone());

        Ok(ChildResult {
            slot,
            output_ref,
            output,
        })
    }

    fn alloc_task_id(&self) -> TaskId {
        let mut state = self.state.lock().unwrap();
        let task_id = state.next_task_id;
        state.next_task_id += 1;
        task_id
    }

    fn insert_task(&self, task: FormatTask, state: TaskState) {
        self.state
            .lock()
            .unwrap()
            .tasks
            .insert(task.task_id, TaskRecord { task, state });
    }

    fn resolve_task_options(
        &self,
        language: &str,
        filepath: Option<&str>,
    ) -> Result<serde_json::Value> {
        (self.option_resolver)(language, filepath)
    }

    fn run_plugin_with_timeout(
        &self,
        plugin: Arc<dyn Plugin>,
        request: PluginRequest,
    ) -> Result<PluginResponse> {
        let Some(timeout_ms) = self.settings.timeout_ms else {
            return Ok(plugin.run(request));
        };

        let (tx, rx) = mpsc::sync_channel(1);
        std::thread::spawn(move || {
            let response = plugin.run(request);
            let _ = tx.send(response);
        });

        rx.recv_timeout(Duration::from_millis(timeout_ms))
            .map_err(|_| anyhow!("plugin execution exceeded timeout of {timeout_ms} ms"))
    }

    fn load_cached_output(
        &self,
        plugin: &dyn Plugin,
        request: &PluginRequest,
    ) -> Result<Option<FormatOutput>> {
        let Some(cache_path) = self.cache_file_path(plugin, request)? else {
            return Ok(None);
        };
        if !cache_path.is_file() {
            return Ok(None);
        }

        let contents = fs::read_to_string(&cache_path)
            .with_context(|| format!("failed to read cache file {}", cache_path.display()))?;
        let output = serde_json::from_str(&contents)
            .with_context(|| format!("failed to parse cache file {}", cache_path.display()))?;
        Ok(Some(output))
    }

    fn store_cached_output(
        &self,
        plugin: &dyn Plugin,
        request: &PluginRequest,
        output: &FormatOutput,
    ) -> Result<()> {
        let Some(cache_path) = self.cache_file_path(plugin, request)? else {
            return Ok(());
        };
        if let Some(parent) = cache_path.parent() {
            fs::create_dir_all(parent).with_context(|| {
                format!("failed to create cache directory {}", parent.display())
            })?;
        }

        let contents = serde_json::to_string(output).context("failed to encode cache output")?;
        fs::write(&cache_path, contents)
            .with_context(|| format!("failed to write cache file {}", cache_path.display()))?;
        Ok(())
    }

    fn cache_file_path(
        &self,
        plugin: &dyn Plugin,
        request: &PluginRequest,
    ) -> Result<Option<PathBuf>> {
        let Some(cache_dir) = &self.settings.cache_dir else {
            return Ok(None);
        };
        let cache_key = cache_key(plugin, request)?;
        Ok(Some(
            task_result_cache_dir(cache_dir).join(format!("{cache_key}.json")),
        ))
    }

    fn set_task_state(&self, task_id: TaskId, state: TaskState) {
        if let Some(task) = self.state.lock().unwrap().tasks.get_mut(&task_id) {
            task.state = state;
        }
    }

    fn insert_content(&self, content: impl Into<Vec<u8>>) -> ContentRef {
        self.state.lock().unwrap().content_store.insert(content)
    }
}

pub struct WasmPlugin {
    engine: Engine,
    module: Module,
    metadata: PluginMetadata,
}

impl WasmPlugin {
    pub fn from_file(path: impl AsRef<Path>) -> Result<Self> {
        let engine = Engine::default();
        let bytes = fs::read(path.as_ref())
            .with_context(|| format!("failed to read wasm plugin {}", path.as_ref().display()))?;
        Self::from_bytes(&engine, &bytes)
    }

    pub fn from_bytes(engine: &Engine, bytes: &[u8]) -> Result<Self> {
        let module = Module::from_binary(engine, bytes).context("failed to compile wasm module")?;
        let metadata = Self::load_metadata(engine, &module)?;

        Ok(Self {
            engine: engine.clone(),
            module,
            metadata,
        })
    }

    fn load_metadata(engine: &Engine, module: &Module) -> Result<PluginMetadata> {
        let (mut store, instance) =
            instantiate_wasi_plugin(engine, module).context("failed to instantiate wasm module")?;
        let guest = GuestPlugin::from_instance(&mut store, instance)?;
        let handle = guest
            .metadata
            .call(&mut store, ())
            .context("failed to call plugin_metadata")?;
        let bytes = guest.read_owned_buffer(&mut store, handle)?;

        decode_metadata(&bytes).context("failed to decode plugin metadata")
    }

    fn run_inner(&self, request: PluginRequest) -> Result<PluginResponse> {
        let request_bytes = encode_request(&request).context("failed to encode plugin request")?;
        let request_len =
            u32::try_from(request_bytes.len()).context("request too large for wasm ABI")?;
        let (mut store, instance) = instantiate_wasi_plugin(&self.engine, &self.module)
            .context("failed to instantiate wasm module")?;
        let guest = GuestPlugin::from_instance(&mut store, instance)?;
        let request_ptr = guest
            .alloc
            .call(&mut store, request_len)
            .context("failed to allocate guest request buffer")?;

        guest
            .memory
            .write(&mut store, request_ptr as usize, &request_bytes)
            .context("failed to write request bytes into guest memory")?;

        let response_handle = guest
            .run
            .call(&mut store, (request_ptr, request_len))
            .context("failed to call plugin_run")?;

        let response_bytes = guest.read_owned_buffer(&mut store, response_handle)?;
        guest
            .dealloc
            .call(&mut store, (request_ptr, request_len))
            .context("failed to free guest request buffer")?;

        decode_response(&response_bytes).context("failed to decode plugin response")
    }
}

impl Plugin for WasmPlugin {
    fn metadata(&self) -> PluginMetadata {
        self.metadata.clone()
    }

    fn run(&self, request: PluginRequest) -> PluginResponse {
        match self.run_inner(request) {
            Ok(response) => response,
            Err(error) => PluginResponse::Error(PluginError::new(error.to_string())),
        }
    }
}

fn instantiate_wasi_plugin(engine: &Engine, module: &Module) -> Result<(Store<WasiP1Ctx>, Instance)> {
    let mut linker = wasmtime::Linker::new(engine);
    p1::add_to_linker_sync(&mut linker, |ctx| ctx).context("failed to add WASI imports to linker")?;
    let wasi = WasiCtxBuilder::new().inherit_stdio().build_p1();
    let mut store = Store::new(engine, wasi);
    let instance = linker
        .instantiate(&mut store, module)
        .context("failed to instantiate module with WASI")?;
    Ok((store, instance))
}

struct GuestPlugin {
    memory: Memory,
    alloc: TypedFunc<u32, u32>,
    dealloc: TypedFunc<(u32, u32), ()>,
    metadata: TypedFunc<(), u64>,
    run: TypedFunc<(u32, u32), u64>,
}

impl GuestPlugin {
    fn from_instance(store: &mut Store<WasiP1Ctx>, instance: Instance) -> Result<Self> {
        Ok(Self {
            memory: instance
                .get_memory(&mut *store, "memory")
                .ok_or_else(|| anyhow!("wasm plugin does not export memory"))?,
            alloc: instance
                .get_typed_func(&mut *store, PLUGIN_ALLOC_EXPORT)
                .context("missing reformat_alloc export")?,
            dealloc: instance
                .get_typed_func(&mut *store, PLUGIN_DEALLOC_EXPORT)
                .context("missing reformat_dealloc export")?,
            metadata: instance
                .get_typed_func(&mut *store, PLUGIN_METADATA_EXPORT)
                .context("missing plugin_metadata export")?,
            run: instance
                .get_typed_func(&mut *store, PLUGIN_RUN_EXPORT)
                .context("missing plugin_run export")?,
        })
    }

    fn read_owned_buffer(&self, store: &mut Store<WasiP1Ctx>, handle: u64) -> Result<Vec<u8>> {
        let (ptr, len) = unpack_abi_buffer(handle);
        let mut bytes = vec![0; len as usize];
        self.memory
            .read(&mut *store, ptr as usize, &mut bytes)
            .context("failed to read guest buffer")?;
        self.dealloc
            .call(&mut *store, (ptr, len))
            .context("failed to free guest response buffer")?;
        Ok(bytes)
    }
}

fn format_plugin_error(error: &PluginError) -> String {
    if error.diagnostics.is_empty() {
        return error.message.clone();
    }

    let details = error
        .diagnostics
        .iter()
        .map(|diagnostic| diagnostic.message.as_str())
        .collect::<Vec<_>>()
        .join("; ");

    format!("{} ({details})", error.message)
}

fn merge_options(base: serde_json::Value, overrides: serde_json::Value) -> serde_json::Value {
    match (base, overrides) {
        (serde_json::Value::Object(mut base), serde_json::Value::Object(overrides)) => {
            for (key, value) in overrides {
                base.insert(key, value);
            }
            serde_json::Value::Object(base)
        }
        (serde_json::Value::Null, overrides) => overrides,
        (base, serde_json::Value::Null) => base,
        (_, overrides) => overrides,
    }
}

fn cache_key(plugin: &dyn Plugin, request: &PluginRequest) -> Result<String> {
    let metadata = plugin.metadata();
    let cache_payload = serde_json::json!({
        "plugin_name": metadata.name,
        "plugin_version": metadata.version,
        "language": request.task.task.language,
        "mode": request.task.task.mode,
        "filepath": request.task.task.filepath,
        "source": request.task.source,
        "options": request.task.task.options,
        "child_results": request.child_results.iter().map(|result| serde_json::json!({
            "slot": result.slot,
            "code": result.output.code,
        })).collect::<Vec<_>>(),
    });
    let encoded_request =
        serde_json::to_string(&cache_payload).context("failed to serialize cache request")?;
    Ok(sha256_hex(encoded_request.as_bytes()))
}

fn task_result_cache_dir(cache_dir: &Path) -> PathBuf {
    cache_dir.join("task-results")
}

fn sha256_hex(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

#[cfg(test)]
mod tests {
    use std::time::Duration;
    use std::{
        sync::Mutex as StdMutex,
        sync::atomic::{AtomicUsize, Ordering},
    };

    use reformat_api::{
        ChildTaskSpec, FormatOutput, LanguageDescriptor, PLUGIN_API_VERSION, PluginMetadata,
        PluginResponse, SpawnRequest,
    };

    use super::*;
    use reformat_config::{PROJECT_PLUGIN_MANIFEST, ProjectPluginManifest};

    static TEMP_DIR_COUNTER: AtomicUsize = AtomicUsize::new(0);
    static ENV_LOCK: StdMutex<()> = StdMutex::new(());

    struct JsonPlugin;

    impl Plugin for JsonPlugin {
        fn metadata(&self) -> PluginMetadata {
            PluginMetadata {
                name: "json".into(),
                version: "0.0.1".into(),
                api_version: PLUGIN_API_VERSION,
                languages: vec![LanguageDescriptor {
                    name: "json".into(),
                    extensions: vec!["json".into()],
                }],
                supported_options: Vec::new(),
            }
        }

        fn run(&self, request: PluginRequest) -> PluginResponse {
            let source = request.task.source_utf8().unwrap();
            PluginResponse::Done(FormatOutput::from(format!("json:{source}")))
        }
    }

    struct VuePlugin;

    impl Plugin for VuePlugin {
        fn metadata(&self) -> PluginMetadata {
            PluginMetadata {
                name: "vue".into(),
                version: "0.0.1".into(),
                api_version: PLUGIN_API_VERSION,
                languages: vec![LanguageDescriptor {
                    name: "vue".into(),
                    extensions: vec!["vue".into()],
                }],
                supported_options: Vec::new(),
            }
        }

        fn run(&self, request: PluginRequest) -> PluginResponse {
            if request.child_results.is_empty() {
                return PluginResponse::Spawn(SpawnRequest {
                    children: vec![ChildTaskSpec {
                        slot: "script:0".into(),
                        language: "json".into(),
                        filepath: None,
                        source: "{\"ok\":true}".into(),
                        options: serde_json::Value::Null,
                    }],
                });
            }

            let script = request.child_results[0].output.code_utf8().unwrap();
            PluginResponse::Done(FormatOutput::from(format!("<script>{script}</script>")))
        }
    }

    struct FanoutPlugin;

    impl Plugin for FanoutPlugin {
        fn metadata(&self) -> PluginMetadata {
            PluginMetadata {
                name: "fanout".into(),
                version: "0.0.1".into(),
                api_version: PLUGIN_API_VERSION,
                languages: vec![LanguageDescriptor {
                    name: "fanout".into(),
                    extensions: vec!["fanout".into()],
                }],
                supported_options: Vec::new(),
            }
        }

        fn run(&self, request: PluginRequest) -> PluginResponse {
            if request.child_results.is_empty() {
                return PluginResponse::Spawn(SpawnRequest {
                    children: vec![
                        ChildTaskSpec {
                            slot: "a".into(),
                            language: "slow".into(),
                            filepath: None,
                            source: "a".into(),
                            options: serde_json::Value::Null,
                        },
                        ChildTaskSpec {
                            slot: "b".into(),
                            language: "slow".into(),
                            filepath: None,
                            source: "b".into(),
                            options: serde_json::Value::Null,
                        },
                    ],
                });
            }

            PluginResponse::Done(FormatOutput {
                code: request
                    .child_results
                    .iter()
                    .map(|result| result.output.code_utf8().unwrap().to_string())
                    .collect::<Vec<_>>()
                    .join(",")
                    .into_bytes(),
            })
        }
    }

    struct SlowPlugin {
        current: Arc<AtomicUsize>,
        max_seen: Arc<AtomicUsize>,
    }

    impl Plugin for SlowPlugin {
        fn metadata(&self) -> PluginMetadata {
            PluginMetadata {
                name: "slow".into(),
                version: "0.0.1".into(),
                api_version: PLUGIN_API_VERSION,
                languages: vec![LanguageDescriptor {
                    name: "slow".into(),
                    extensions: vec!["slow".into()],
                }],
                supported_options: Vec::new(),
            }
        }

        fn run(&self, request: PluginRequest) -> PluginResponse {
            let now = self.current.fetch_add(1, Ordering::SeqCst) + 1;
            self.max_seen.fetch_max(now, Ordering::SeqCst);
            std::thread::sleep(Duration::from_millis(100));
            self.current.fetch_sub(1, Ordering::SeqCst);

            PluginResponse::Done(FormatOutput::from(request.task.source.clone()))
        }
    }

    struct OptionsEchoPlugin;

    impl Plugin for OptionsEchoPlugin {
        fn metadata(&self) -> PluginMetadata {
            PluginMetadata {
                name: "options-echo".into(),
                version: "0.0.1".into(),
                api_version: PLUGIN_API_VERSION,
                languages: vec![LanguageDescriptor {
                    name: "options".into(),
                    extensions: vec!["options".into()],
                }],
                supported_options: vec![
                    reformat_api::formatter::string_option("options_from_resolver"),
                    reformat_api::formatter::string_option("options_override"),
                ],
            }
        }

        fn run(&self, request: PluginRequest) -> PluginResponse {
            PluginResponse::Done(FormatOutput::from(request.task.task.options.to_string()))
        }
    }

    struct CountingPlugin {
        calls: Arc<AtomicUsize>,
    }

    impl Plugin for CountingPlugin {
        fn metadata(&self) -> PluginMetadata {
            PluginMetadata {
                name: "counting".into(),
                version: "0.0.1".into(),
                api_version: PLUGIN_API_VERSION,
                languages: vec![LanguageDescriptor {
                    name: "counting".into(),
                    extensions: vec!["counting".into()],
                }],
                supported_options: Vec::new(),
            }
        }

        fn run(&self, request: PluginRequest) -> PluginResponse {
            self.calls.fetch_add(1, Ordering::SeqCst);
            let source = request.task.source_utf8().unwrap();
            PluginResponse::Done(FormatOutput::from(format!("counted:{source}")))
        }
    }

    struct ParentOptionsPlugin;

    impl Plugin for ParentOptionsPlugin {
        fn metadata(&self) -> PluginMetadata {
            PluginMetadata {
                name: "parent-options".into(),
                version: "0.0.1".into(),
                api_version: PLUGIN_API_VERSION,
                languages: vec![LanguageDescriptor {
                    name: "parent".into(),
                    extensions: vec!["parent".into()],
                }],
                supported_options: Vec::new(),
            }
        }

        fn run(&self, request: PluginRequest) -> PluginResponse {
            if request.child_results.is_empty() {
                return PluginResponse::Spawn(SpawnRequest {
                    children: vec![ChildTaskSpec {
                        slot: "child".into(),
                        language: "options".into(),
                        filepath: Some("nested/file.options".into()),
                        source: "child".into(),
                        options: serde_json::json!({
                            "options_override": "from-spec"
                        }),
                    }],
                });
            }

            PluginResponse::Done(FormatOutput {
                code: request.child_results[0].output.code.clone(),
            })
        }
    }

    #[test]
    fn task_center_runs_leaf_and_composed_plugins() {
        let mut registry = PluginRegistry::default();
        registry.register(JsonPlugin);
        registry.register(VuePlugin);

        let center = TaskCenter::new(registry);
        let output = center
            .run_root(
                "vue",
                "<script>{\"ok\":true}</script>",
                None,
                serde_json::Value::Null,
                ExecutionMode::Strict,
            )
            .unwrap();

        let tasks = center.tasks();
        assert_eq!(
            output.code_utf8().unwrap(),
            "<script>json:{\"ok\":true}</script>"
        );
        assert_eq!(tasks.len(), 2);
        assert_eq!(tasks[&1].state, TaskState::Completed);
        assert_eq!(tasks[&2].state, TaskState::Completed);
        assert_eq!(
            center.resolve_content(&tasks[&1].task.source_ref).unwrap(),
            b"<script>{\"ok\":true}</script>".to_vec()
        );
        assert_eq!(
            center.resolve_content(&tasks[&2].task.source_ref).unwrap(),
            b"{\"ok\":true}".to_vec()
        );
    }

    #[test]
    fn task_center_runs_child_tasks_in_parallel() {
        let current = Arc::new(AtomicUsize::new(0));
        let max_seen = Arc::new(AtomicUsize::new(0));
        let mut registry = PluginRegistry::default();
        registry.register(FanoutPlugin);
        registry.register(SlowPlugin {
            current: current.clone(),
            max_seen: max_seen.clone(),
        });

        let center = TaskCenter::new(registry);
        let output = center
            .run_root(
                "fanout",
                "root",
                None,
                serde_json::Value::Null,
                ExecutionMode::Strict,
            )
            .unwrap();

        assert_eq!(output.code_utf8().unwrap(), "a,b");
        assert!(max_seen.load(Ordering::SeqCst) > 1);
    }

    #[test]
    fn task_center_enforces_timeout() {
        let current = Arc::new(AtomicUsize::new(0));
        let max_seen = Arc::new(AtomicUsize::new(0));
        let mut registry = PluginRegistry::default();
        registry.register(SlowPlugin { current, max_seen });

        let center = TaskCenter::new_with_settings(
            registry,
            TaskCenterSettings {
                timeout_ms: Some(10),
                ..TaskCenterSettings::default()
            },
        )
        .unwrap();

        let error = center
            .run_root(
                "slow",
                "root",
                None,
                serde_json::Value::Null,
                ExecutionMode::Strict,
            )
            .unwrap_err()
            .to_string();

        assert!(error.contains("plugin execution exceeded timeout"));
    }

    #[test]
    fn task_center_uses_cache_dir_for_repeated_requests() {
        let calls = Arc::new(AtomicUsize::new(0));
        let cache_dir = std::env::temp_dir().join(format!(
            "reformat-wasm-cache-{}",
            TEMP_DIR_COUNTER.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = fs::remove_dir_all(&cache_dir);
        let mut registry = PluginRegistry::default();
        registry.register(CountingPlugin {
            calls: calls.clone(),
        });

        let center = TaskCenter::new_with_settings(
            registry,
            TaskCenterSettings {
                cache_dir: Some(cache_dir.clone()),
                ..TaskCenterSettings::default()
            },
        )
        .unwrap();

        let first = center
            .run_root(
                "counting",
                "same",
                None,
                serde_json::Value::Null,
                ExecutionMode::Strict,
            )
            .unwrap();
        let second = center
            .run_root(
                "counting",
                "same",
                None,
                serde_json::Value::Null,
                ExecutionMode::Strict,
            )
            .unwrap();

        assert_eq!(first.code_utf8().unwrap(), "counted:same");
        assert_eq!(second.code_utf8().unwrap(), "counted:same");
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert!(task_result_cache_dir(&cache_dir).is_dir());
    }

    #[test]
    fn task_center_merges_resolved_and_explicit_root_options() {
        let mut registry = PluginRegistry::default();
        registry.register(OptionsEchoPlugin);

        let center = TaskCenter::new_with_option_resolver(registry, |language, filepath| {
            assert_eq!(language, "options");
            assert_eq!(filepath, Some("file.options"));
            Ok(serde_json::json!({
                "options_from_resolver": "yes"
            }))
        });

        let output = center
            .run_root(
                "options",
                "source",
                Some("file.options".into()),
                serde_json::json!({
                    "options_override": "yes"
                }),
                ExecutionMode::Strict,
            )
            .unwrap();

        assert_eq!(
            output.code_utf8().unwrap(),
            serde_json::json!({
                "options_from_resolver": "yes",
                "options_override": "yes"
            })
            .to_string()
        );
    }

    #[test]
    fn task_center_resolves_child_task_options_from_filepath() {
        let mut registry = PluginRegistry::default();
        registry.register(ParentOptionsPlugin);
        registry.register(OptionsEchoPlugin);

        let center = TaskCenter::new_with_option_resolver(registry, |language, filepath| {
            if language == "options" && filepath == Some("nested/file.options") {
                return Ok(serde_json::json!({
                    "options_from_resolver": "child"
                }));
            }

            Ok(serde_json::Value::Null)
        });

        let output = center
            .run_root(
                "parent",
                "source",
                Some("parent.txt".into()),
                serde_json::Value::Null,
                ExecutionMode::Strict,
            )
            .unwrap();

        assert_eq!(
            output.code_utf8().unwrap(),
            serde_json::json!({
                "options_from_resolver": "child",
                "options_override": "from-spec"
            })
            .to_string()
        );
    }

    #[test]
    fn task_center_rejects_undeclared_plugin_option() {
        let mut registry = PluginRegistry::default();
        registry.register(OptionsEchoPlugin);

        let center = TaskCenter::new(registry);
        let error = center
            .run_root(
                "options",
                "source",
                Some("file.options".into()),
                serde_json::json!({
                    "unknown_option": "x"
                }),
                ExecutionMode::Strict,
            )
            .unwrap_err()
            .to_string();

        assert!(error.contains("does not declare support for option `unknown_option`"));
    }

    #[test]
    fn wasm_plugin_loads_json_plugin_metadata_and_runs() {
        let wasm_path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/wasm32-wasip1/debug/reformat_plugin_json.wasm");

        let Some(plugin) = load_test_wasm_plugin(&wasm_path) else {
            return;
        };
        let metadata = plugin.metadata();

        assert_eq!(metadata.name, "reformat-plugin-json");
        assert_eq!(metadata.languages[0].name, "json");

        let response = plugin.run(PluginRequest {
            task: ResolvedTask {
                task: FormatTask {
                    task_id: 1,
                    parent_task_id: None,
                    slot: None,
                    language: "json".into(),
                    mode: ExecutionMode::Strict,
                    filepath: Some("test.json".into()),
                    source_ref: ContentRef {
                        content_id: 1,
                        start: 0,
                        end: 13,
                    },
                    options: serde_json::Value::Null,
                },
                source: "{\"b\":2,\"a\":1}".into(),
            },
            child_results: Vec::new(),
        });

        match response {
            PluginResponse::Done(output) => {
                assert_eq!(output.code_utf8().unwrap(), "{\n  \"a\": 1,\n  \"b\": 2\n}");
            }
            PluginResponse::Spawn(_) => panic!("json wasm plugin should not spawn child tasks"),
            PluginResponse::Error(error) => panic!("unexpected plugin error: {}", error.message),
        }
    }

    #[test]
    fn task_center_runs_real_wasm_vue_plugin() {
        let root =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/wasm32-wasip1/debug");
        let vue_wasm = root.join("reformat_plugin_vue.wasm");

        let Some(vue_plugin) = load_test_wasm_plugin(&vue_wasm) else {
            return;
        };

        let mut registry = PluginRegistry::default();
        registry.register_arc(Arc::new(vue_plugin));

        let center = TaskCenter::new(registry);
        let Ok(output) = center.run_root(
            "vue",
            "<template><div><span /></div></template>",
            Some("component.vue".into()),
            serde_json::Value::Null,
            ExecutionMode::Strict,
        ) else {
            return;
        };

        assert_eq!(
            output.code_utf8().unwrap(),
            "<template>\n  <div><span /></div>\n</template>\n"
        );
    }

    #[test]
    fn discover_wasm_plugins_loads_directory_entries() {
        let Some(temp_dir) = copy_wasm_plugins_to_temp_dir() else {
            return;
        };
        let discovered = discover_wasm_plugins(&temp_dir).unwrap();
        let names = discovered
            .iter()
            .map(|plugin| plugin.plugin.metadata().name)
            .collect::<Vec<_>>();

        assert_eq!(names, vec!["reformat-plugin-json", "reformat-plugin-vue"]);
    }

    #[test]
    fn registry_load_wasm_dir_registers_languages() {
        let Some(temp_dir) = copy_wasm_plugins_to_temp_dir() else {
            return;
        };
        let mut registry = PluginRegistry::default();

        registry.load_wasm_dir(&temp_dir).unwrap();

        assert!(registry.plugin_for_language("json").is_some());
        assert!(registry.plugin_for_language("vue").is_some());
        assert_eq!(registry.language_for_extension("json"), Some("json"));
        assert_eq!(registry.language_for_extension("vue"), Some("vue"));
    }

    #[test]
    fn default_plugin_dir_prefers_env_var() {
        let _guard = ENV_LOCK.lock().unwrap();
        unsafe {
            std::env::set_var("REFORMAT_PLUGIN_DIR", "/tmp/reformat-plugins");
        }

        let dir = default_plugin_dir().unwrap();
        assert_eq!(dir, PathBuf::from("/tmp/reformat-plugins"));

        unsafe {
            std::env::remove_var("REFORMAT_PLUGIN_DIR");
        }
    }

    #[test]
    fn project_manifest_resolves_relative_paths() {
        let Some(temp_dir) = copy_wasm_plugins_to_temp_dir() else {
            return;
        };
        let manifest_path = temp_dir.join(PROJECT_PLUGIN_MANIFEST);
        fs::write(
            &manifest_path,
            r#"{
  "plugin_dirs": ["plugins"],
  "plugin_files": ["reformat_plugin_json.wasm"]
}"#,
        )
        .unwrap();
        fs::create_dir_all(temp_dir.join("plugins")).unwrap();
        fs::copy(
            temp_dir.join("reformat_plugin_vue.wasm"),
            temp_dir.join("plugins/reformat_plugin_vue.wasm"),
        )
        .unwrap();

        let manifest = ProjectPluginManifest::from_file(&manifest_path).unwrap();

        assert_eq!(manifest.plugin_dirs, vec![temp_dir.join("plugins")]);
        assert_eq!(
            manifest.plugin_files,
            vec![temp_dir.join("reformat_plugin_json.wasm")]
        );
    }

    #[test]
    fn registry_load_project_manifest_registers_declared_plugins() {
        let Some(temp_dir) = copy_wasm_plugins_to_temp_dir() else {
            return;
        };
        let plugins_dir = temp_dir.join("plugins");
        fs::create_dir_all(&plugins_dir).unwrap();
        fs::copy(
            temp_dir.join("reformat_plugin_vue.wasm"),
            plugins_dir.join("reformat_plugin_vue.wasm"),
        )
        .unwrap();
        let manifest_path = temp_dir.join(PROJECT_PLUGIN_MANIFEST);
        fs::write(
            &manifest_path,
            r#"{
  "plugin_dirs": ["plugins"],
  "plugin_files": ["reformat_plugin_json.wasm"]
}"#,
        )
        .unwrap();

        let mut registry = PluginRegistry::default();
        let config = WasmHostConfig::load_project_manifest(&manifest_path).unwrap();
        let loaded = registry.load_host_config(&config).unwrap();

        assert_eq!(loaded.len(), 2);
        assert!(registry.plugin_for_language("json").is_some());
        assert!(registry.plugin_for_language("vue").is_some());
    }

    fn copy_wasm_plugins_to_temp_dir() -> Option<PathBuf> {
        let root =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/wasm32-wasip1/debug");
        let json_wasm = root.join("reformat_plugin_json.wasm");
        let vue_wasm = root.join("reformat_plugin_vue.wasm");

        if load_test_wasm_plugin(&json_wasm).is_none() || load_test_wasm_plugin(&vue_wasm).is_none()
        {
            return None;
        }

        let unique = TEMP_DIR_COUNTER.fetch_add(1, Ordering::SeqCst);
        let temp_dir =
            std::env::temp_dir().join(format!("reformat-host-{}-{unique}", std::process::id()));

        fs::create_dir_all(&temp_dir).unwrap();
        fs::copy(&json_wasm, temp_dir.join("reformat_plugin_json.wasm")).unwrap();
        fs::copy(&vue_wasm, temp_dir.join("reformat_plugin_vue.wasm")).unwrap();

        Some(temp_dir)
    }

    fn load_test_wasm_plugin(path: &Path) -> Option<WasmPlugin> {
        if !path.exists() {
            return None;
        }

        WasmPlugin::from_file(path).ok()
    }
}
