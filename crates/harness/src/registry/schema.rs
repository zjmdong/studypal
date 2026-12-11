//! Tool argument schemas: checking a spec, validating arguments, and the definition
//! sent to OpenAI-compatible services.

use super::tool::ToolSpec;
use crate::llm::types::ToolSchema;
use serde_json::{json, Value};

/// Most validation errors listed back to the model.
const ERRORS_SHOWN: usize = 5;

/// A spec that cannot be used. Registering such a tool fails at startup.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SpecError {
    #[error("工具名 {0:?} 只能用小写字母、数字和下划线，并以字母开头")]
    BadName(String),
    #[error("工具 {name} 的参数定义不是合法的 JSON Schema：{reason}")]
    BadSchema { name: String, reason: String },
    #[error("工具 {0} 的参数定义必须是 type 为 object 的 JSON Schema")]
    NotAnObject(String),
    #[error("工具 {0} 的 result_limit 必须大于 0")]
    NoRoom(String),
}

/// A spec's schema, compiled once.
pub struct ArgsValidator {
    validator: jsonschema::Validator,
}

impl std::fmt::Debug for ArgsValidator {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ArgsValidator")
    }
}

pub(super) fn validate_tool_name(name: &str) -> Result<(), SpecError> {
    if name.starts_with(|c: char| c.is_ascii_lowercase())
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
    {
        Ok(())
    } else {
        Err(SpecError::BadName(name.to_owned()))
    }
}

impl ArgsValidator {
    /// Checks the spec and compiles its schema (draft 2020-12).
    pub fn new(spec: &ToolSpec) -> Result<ArgsValidator, SpecError> {
        let name = spec.name;
        validate_tool_name(name)?;
        if spec.parameters.get("type") != Some(&json!("object")) {
            return Err(SpecError::NotAnObject(name.to_owned()));
        }
        if spec.result_limit == 0 {
            return Err(SpecError::NoRoom(name.to_owned()));
        }
        let validator =
            jsonschema::draft202012::new(&spec.parameters).map_err(|e| SpecError::BadSchema {
                name: name.to_owned(),
                reason: e.to_string(),
            })?;
        Ok(ArgsValidator { validator })
    }

    /// Parses the model's arguments and checks them. An empty string counts as `{}`
    /// (some models send that for tools without parameters). The error is written for
    /// the model, so it can correct the call.
    pub fn parse(&self, arguments: &str) -> Result<Value, String> {
        let text = arguments.trim();
        let args: Value = if text.is_empty() {
            json!({})
        } else {
            serde_json::from_str(text).map_err(|e| format!("参数不是合法的 JSON：{e}"))?
        };
        let problems: Vec<String> = self
            .validator
            .iter_errors(&args)
            .map(|e| {
                let at = e.instance_path().to_string();
                if at.is_empty() {
                    e.to_string()
                } else {
                    format!("{at}: {e}")
                }
            })
            .collect();
        if problems.is_empty() {
            return Ok(args);
        }
        let mut message = format!(
            "参数不符合要求：{}",
            problems[..problems.len().min(ERRORS_SHOWN)].join("；")
        );
        if problems.len() > ERRORS_SHOWN {
            message.push_str(&format!("；另有 {} 处", problems.len() - ERRORS_SHOWN));
        }
        Err(message)
    }
}

/// The tool as a model request lists it.
pub fn tool_schema(spec: &ToolSpec) -> ToolSchema {
    ToolSchema {
        name: spec.name.to_owned(),
        description: spec.description.to_owned(),
        parameters: spec.parameters.clone(),
    }
}

/// The OpenAI-compatible tool definition:
/// `{"type": "function", "function": {"name", "description", "parameters"}}`.
pub fn openai_tool(spec: &ToolSpec) -> Value {
    json!({
        "type": "function",
        "function": {
            "name": spec.name,
            "description": spec.description,
            "parameters": spec.parameters,
        }
    })
}
