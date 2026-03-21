pub mod formatter;

use anyhow::{Context, anyhow, bail};
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const PLUGIN_API_VERSION: u32 = 1;

pub type TaskId = u64;
pub type ContentId = u64;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ExecutionMode {
    #[default]
    Strict,
    Editor,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LanguageDescriptor {
    pub name: String,
    pub extensions: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PluginOptionType {
    String,
    Boolean,
    Integer,
    Enum,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginOptionDescriptor {
    pub key: String,
    pub value_type: PluginOptionType,
    #[serde(default)]
    pub accepted_values: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginMetadata {
    pub name: String,
    pub version: String,
    pub api_version: u32,
    pub languages: Vec<LanguageDescriptor>,
    #[serde(default)]
    pub supported_options: Vec<PluginOptionDescriptor>,
}

pub trait Plugin: Send + Sync {
    fn metadata(&self) -> PluginMetadata;
    fn run(&self, request: PluginRequest) -> PluginResponse;
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContentRef {
    pub content_id: ContentId,
    pub start: u32,
    pub end: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FormatTask {
    pub task_id: TaskId,
    pub parent_task_id: Option<TaskId>,
    pub slot: Option<String>,
    pub language: String,
    #[serde(default)]
    pub mode: ExecutionMode,
    pub filepath: Option<String>,
    pub source_ref: ContentRef,
    pub options: Value,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChildTaskSpec {
    pub slot: String,
    pub language: String,
    pub filepath: Option<String>,
    pub source: Vec<u8>,
    pub options: Value,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResolvedTask {
    #[serde(flatten)]
    pub task: FormatTask,
    pub source: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpawnRequest {
    pub children: Vec<ChildTaskSpec>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FormatOutput {
    pub code: Vec<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiagnosticSeverity {
    Error,
    Warning,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Diagnostic {
    pub severity: DiagnosticSeverity,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginError {
    pub message: String,
    #[serde(default)]
    pub diagnostics: Vec<Diagnostic>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChildResult {
    pub slot: String,
    pub output_ref: ContentRef,
    pub output: FormatOutput,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginRequest {
    pub task: ResolvedTask,
    #[serde(default)]
    pub child_results: Vec<ChildResult>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "payload", rename_all = "snake_case")]
pub enum PluginResponse {
    Done(FormatOutput),
    Spawn(SpawnRequest),
    Error(PluginError),
}

impl PluginError {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            diagnostics: Vec::new(),
        }
    }
}

impl ResolvedTask {
    pub fn is_editor_mode(&self) -> bool {
        self.task.mode == ExecutionMode::Editor
    }

    pub fn source_bytes(&self) -> &[u8] {
        &self.source
    }

    pub fn source_utf8(&self) -> Result<&str, PluginError> {
        std::str::from_utf8(&self.source)
            .map_err(|_| PluginError::new("plugin input is not valid UTF-8"))
    }
}

impl ChildTaskSpec {
    pub fn source_bytes(&self) -> &[u8] {
        &self.source
    }

    pub fn source_utf8(&self) -> Result<&str, PluginError> {
        std::str::from_utf8(&self.source)
            .map_err(|_| PluginError::new("plugin child input is not valid UTF-8"))
    }
}

impl FormatOutput {
    pub fn code_bytes(&self) -> &[u8] {
        &self.code
    }

    pub fn code_utf8(&self) -> Result<&str, PluginError> {
        std::str::from_utf8(&self.code)
            .map_err(|_| PluginError::new("plugin output is not valid UTF-8"))
    }
}

impl From<String> for FormatOutput {
    fn from(value: String) -> Self {
        Self {
            code: value.into_bytes(),
        }
    }
}

impl From<Vec<u8>> for FormatOutput {
    fn from(value: Vec<u8>) -> Self {
        Self { code: value }
    }
}

pub const PLUGIN_METADATA_EXPORT: &str = "plugin_metadata";
pub const PLUGIN_RUN_EXPORT: &str = "plugin_run";
pub const PLUGIN_ALLOC_EXPORT: &str = "reformat_alloc";
pub const PLUGIN_DEALLOC_EXPORT: &str = "reformat_dealloc";

pub fn editor_fallback_response(
    mode: ExecutionMode,
    source: &str,
    error_message: &str,
) -> Option<PluginResponse> {
    if mode != ExecutionMode::Editor || !is_syntax_error_message(error_message) {
        return None;
    }

    let mut output = source.to_string();
    if !output.ends_with('\n') {
        output.push('\n');
    }

    Some(PluginResponse::Done(FormatOutput::from(output)))
}

fn is_syntax_error_message(message: &str) -> bool {
    message.contains("contains syntax errors") || message.contains("Failed to parse")
}

fn encode_cbor<T: serde::Serialize>(value: &T, context: &'static str) -> anyhow::Result<Vec<u8>> {
    serde_cbor::to_vec(value).context(context)
}

fn decode_cbor<T: serde::de::DeserializeOwned>(
    bytes: &[u8],
    context: &'static str,
) -> anyhow::Result<T> {
    serde_cbor::from_slice(bytes).context(context)
}

pub fn encode_metadata(metadata: &PluginMetadata) -> anyhow::Result<Vec<u8>> {
    encode_cbor(metadata, "failed to encode plugin metadata")
}

pub fn decode_metadata(bytes: &[u8]) -> anyhow::Result<PluginMetadata> {
    decode_cbor(bytes, "failed to decode plugin metadata")
}

pub fn encode_request(request: &PluginRequest) -> anyhow::Result<Vec<u8>> {
    encode_cbor(request, "failed to encode plugin request")
}

pub fn decode_request(bytes: &[u8]) -> anyhow::Result<PluginRequest> {
    decode_cbor(bytes, "failed to decode plugin request")
}

pub fn encode_response(response: &PluginResponse) -> anyhow::Result<Vec<u8>> {
    encode_cbor(response, "failed to encode plugin response")
}

pub fn decode_response(bytes: &[u8]) -> anyhow::Result<PluginResponse> {
    decode_cbor(bytes, "failed to decode plugin response")
}

pub fn validate_plugin_options(
    metadata: &PluginMetadata,
    options: &serde_json::Value,
) -> anyhow::Result<()> {
    let _ = sanitize_plugin_options(metadata, options, UnknownPluginOptionMode::Error)?;
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnknownPluginOptionMode {
    Ignore,
    Warn,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginOptionWarning {
    pub key: String,
    pub message: String,
}

pub fn sanitize_plugin_options(
    metadata: &PluginMetadata,
    options: &serde_json::Value,
    unknown_mode: UnknownPluginOptionMode,
) -> anyhow::Result<(serde_json::Value, Vec<PluginOptionWarning>)> {
    let Some(object) = options.as_object() else {
        if options.is_null() {
            return Ok((Value::Null, Vec::new()));
        }
        bail!(
            "plugin options for `{}` must be a JSON object",
            metadata.name
        );
    };

    let supported = metadata
        .supported_options
        .iter()
        .map(|descriptor| (descriptor.key.as_str(), descriptor))
        .collect::<std::collections::BTreeMap<_, _>>();
    let mut sanitized = serde_json::Map::new();
    let mut warnings = Vec::new();

    for (key, value) in object {
        let Some(descriptor) = supported.get(key.as_str()) else {
            let message = format!(
                "plugin `{}` does not declare support for option `{}`",
                metadata.name, key
            );
            match unknown_mode {
                UnknownPluginOptionMode::Ignore => {}
                UnknownPluginOptionMode::Warn => warnings.push(PluginOptionWarning {
                    key: key.clone(),
                    message,
                }),
                UnknownPluginOptionMode::Error => return Err(anyhow!(message)),
            }
            continue;
        };

        let value = value.as_str().ok_or_else(|| {
            anyhow!(
                "plugin option `{}` for `{}` must be encoded as a string",
                key,
                metadata.name
            )
        })?;

        match descriptor.value_type {
            PluginOptionType::String => {}
            PluginOptionType::Boolean => {
                if !matches!(value, "true" | "false") {
                    bail!(
                        "plugin option `{}` for `{}` must be `true` or `false`",
                        key,
                        metadata.name
                    );
                }
            }
            PluginOptionType::Integer => {
                value.parse::<i64>().map_err(|_| {
                    anyhow!(
                        "plugin option `{}` for `{}` must be an integer",
                        key,
                        metadata.name
                    )
                })?;
            }
            PluginOptionType::Enum => {
                if !descriptor
                    .accepted_values
                    .iter()
                    .any(|candidate| candidate == value)
                {
                    bail!(
                        "plugin option `{}` for `{}` must be one of: {}",
                        key,
                        metadata.name,
                        descriptor.accepted_values.join(", ")
                    );
                }
            }
        }

        sanitized.insert(key.clone(), Value::String(value.to_string()));
    }

    Ok((Value::Object(sanitized), warnings))
}

pub fn pack_abi_buffer(ptr: u32, len: u32) -> u64 {
    ((len as u64) << 32) | ptr as u64
}

pub fn unpack_abi_buffer(handle: u64) -> (u32, u32) {
    let ptr = (handle & 0xffff_ffff) as u32;
    let len = (handle >> 32) as u32;
    (ptr, len)
}

pub fn alloc(size: u32) -> u32 {
    let mut bytes = Vec::<u8>::with_capacity(size as usize);
    let ptr = bytes.as_mut_ptr() as u32;
    std::mem::forget(bytes);
    ptr
}

/// # Safety
///
/// `ptr` and `len` must come from `alloc` or from an ABI buffer previously
/// returned by this crate.
pub unsafe fn dealloc(ptr: u32, len: u32) {
    let ptr = ptr as *mut u8;
    let len = len as usize;

    if len == 0 {
        return;
    }

    unsafe {
        drop(Vec::from_raw_parts(ptr, len, len));
    }
}

pub fn store_abi_buffer(bytes: Vec<u8>) -> u64 {
    let len = bytes.len() as u32;
    let ptr = alloc(len);

    if len > 0 {
        let ptr = ptr as *mut u8;
        let src = bytes.as_ptr();
        let len = len as usize;

        unsafe {
            std::ptr::copy_nonoverlapping(src, ptr, len);
        }
    }

    pack_abi_buffer(ptr, len)
}

pub fn encode_error_response(message: impl Into<String>) -> Vec<u8> {
    encode_response(&PluginResponse::Error(PluginError::new(message)))
        .expect("error response encoding should succeed")
}

pub fn run_request_handler<F>(request_ptr: u32, request_len: u32, handler: F) -> u64
where
    F: FnOnce(PluginRequest) -> PluginResponse,
{
    let request_bytes = {
        let ptr = request_ptr as *const u8;
        let len = request_len as usize;

        if len == 0 {
            Vec::new()
        } else {
            unsafe { std::slice::from_raw_parts(ptr, len) }.to_vec()
        }
    };

    let response_bytes = match decode_request(&request_bytes) {
        Ok(request) => match encode_response(&handler(request)) {
            Ok(response) => response,
            Err(error) => encode_error_response(error.to_string()),
        },
        Err(error) => encode_error_response(error.to_string()),
    };

    store_abi_buffer(response_bytes)
}

#[macro_export]
macro_rules! export_plugin {
    ($metadata_fn:path, $run_fn:path) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn reformat_alloc(size: u32) -> u32 {
            $crate::alloc(size)
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn reformat_dealloc(ptr: u32, len: u32) {
            unsafe { $crate::dealloc(ptr, len) }
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn plugin_metadata() -> u64 {
            let bytes = match $crate::encode_metadata(&$metadata_fn()) {
                Ok(bytes) => bytes,
                Err(error) => $crate::encode_error_response(error.to_string()),
            };

            $crate::store_abi_buffer(bytes)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn plugin_run(request_ptr: u32, request_len: u32) -> u64 {
            $crate::run_request_handler(request_ptr, request_len, $run_fn)
        }
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plugin_response_is_cloneable_and_equatable() {
        let response = PluginResponse::Spawn(SpawnRequest {
            children: vec![ChildTaskSpec {
                slot: "template".into(),
                language: "html".into(),
                filepath: Some("component.vue".into()),
                source: "<div />".into(),
                options: Value::Null,
            }],
        });

        assert_eq!(response.clone(), response);
    }

    #[test]
    fn validate_plugin_options_rejects_unknown_key() {
        let metadata = PluginMetadata {
            name: "reformat-plugin-json".into(),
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

        let error = validate_plugin_options(
            &metadata,
            &serde_json::json!({
                "json_unknown": "true"
            }),
        )
        .unwrap_err()
        .to_string();

        assert!(error.contains("does not declare support for option `json_unknown`"));
    }

    #[test]
    fn validate_plugin_options_checks_declared_value_shape() {
        let metadata = PluginMetadata {
            name: "reformat-plugin-vue".into(),
            version: "0.0.1".into(),
            api_version: PLUGIN_API_VERSION,
            languages: vec![LanguageDescriptor {
                name: "vue".into(),
                extensions: vec!["vue".into()],
            }],
            supported_options: vec![
                PluginOptionDescriptor {
                    key: "vue_block_spacing".into(),
                    value_type: PluginOptionType::Boolean,
                    accepted_values: Vec::new(),
                },
                PluginOptionDescriptor {
                    key: "vue_component_order".into(),
                    value_type: PluginOptionType::Enum,
                    accepted_values: vec!["template-first".into(), "script-first".into()],
                },
            ],
        };

        let error = validate_plugin_options(
            &metadata,
            &serde_json::json!({
                "vue_block_spacing": "maybe",
                "vue_component_order": "template-first",
            }),
        )
        .unwrap_err()
        .to_string();
        assert!(error.contains("must be `true` or `false`"));

        validate_plugin_options(
            &metadata,
            &serde_json::json!({
                "vue_block_spacing": "true",
                "vue_component_order": "script-first",
            }),
        )
        .unwrap();
    }

    #[test]
    fn sanitize_plugin_options_warns_and_drops_unknown_keys() {
        let metadata = PluginMetadata {
            name: "reformat-plugin-json".into(),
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

        let (sanitized, warnings) = sanitize_plugin_options(
            &metadata,
            &serde_json::json!({
                "json_sort_keys": "true",
                "json_unknown": "x"
            }),
            UnknownPluginOptionMode::Warn,
        )
        .unwrap();

        assert_eq!(
            sanitized,
            serde_json::json!({
                "json_sort_keys": "true"
            })
        );
        assert_eq!(warnings.len(), 1);
        assert_eq!(warnings[0].key, "json_unknown");
        assert!(warnings[0].message.contains("json_unknown"));
    }
}
