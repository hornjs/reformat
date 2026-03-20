pub mod formatter;

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const PLUGIN_API_VERSION: u32 = 1;

pub type TaskId = u64;
pub type ContentId = u64;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LanguageDescriptor {
    pub name: String,
    pub extensions: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginMetadata {
    pub name: String,
    pub version: String,
    pub api_version: u32,
    pub languages: Vec<LanguageDescriptor>,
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
    pub filepath: Option<String>,
    pub source_ref: ContentRef,
    pub options: Value,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChildTaskSpec {
    pub slot: String,
    pub language: String,
    pub filepath: Option<String>,
    pub source: String,
    pub options: Value,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResolvedTask {
    #[serde(flatten)]
    pub task: FormatTask,
    pub source: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpawnRequest {
    pub children: Vec<ChildTaskSpec>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FormatOutput {
    pub code: String,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plugin_response_round_trips() {
        let response = PluginResponse::Spawn(SpawnRequest {
            children: vec![ChildTaskSpec {
                slot: "template".into(),
                language: "html".into(),
                filepath: Some("component.vue".into()),
                source: "<div />".into(),
                options: Value::Null,
            }],
        });

        let encoded = serde_json::to_string(&response).unwrap();
        let decoded: PluginResponse = serde_json::from_str(&encoded).unwrap();

        assert_eq!(decoded, response);
    }
}
