//! Connectors that are Model Context Protocol servers, reached by an address (streamable
//! HTTP). The desktop also starts local programs (stdio); a phone cannot, so only the
//! remote kind is here. The tools, their names and how an answer is read are the engine's
//! (`tinker_core::mcp`); the app keeps the servers the person added and asks before a call.

use crate::{failed, CoreError};
use std::sync::Arc;
use tinker_core::mcp::{self, HttpClient};

/// A header sent with every request to a server (`Authorization: Bearer …`).
#[derive(Clone, Debug, uniffi::Record)]
pub struct McpHeader {
    pub name: String,
    pub value: String,
}

/// A tool a server offers, as the assistant gets it.
#[derive(Clone, Debug, uniffi::Record)]
pub struct McpTool {
    /// `<id>_<tool>`, what the model and apps call it.
    pub name: String,
    pub title: String,
    pub description: String,
    /// Its arguments, a JSON schema.
    pub schema: String,
    /// The server says it only looks at data; every other tool counts as a change.
    pub read_only: bool,
}

/// A server connected: what it offers, and a way to call it.
#[derive(uniffi::Object)]
pub struct McpConnection {
    client: HttpClient,
    tools: Vec<mcp::ToolDef>,
}

/// Connect to the server at `url` and ask it for its tools. `id` prefixes their names.
#[uniffi::export(async_runtime = "tokio")]
pub async fn mcp_connect(
    id: String,
    url: String,
    headers: Vec<McpHeader>,
) -> Result<Arc<McpConnection>, CoreError> {
    let headers: Vec<(String, String)> = headers.into_iter().map(|h| (h.name, h.value)).collect();
    let client = HttpClient::connect(&url, &headers).await.map_err(failed)?;
    let tools = client.list_tools(&id).await.map_err(failed)?;
    Ok(Arc::new(McpConnection { client, tools }))
}

#[uniffi::export(async_runtime = "tokio")]
impl McpConnection {
    /// What the server calls itself (may be empty).
    pub fn server_name(&self) -> String {
        self.client.name.clone()
    }

    /// What the server says about using it (may be empty).
    pub fn instructions(&self) -> String {
        self.client.instructions.clone()
    }

    pub fn tools(&self) -> Vec<McpTool> {
        self.tools
            .iter()
            .map(|t| McpTool {
                name: t.name.clone(),
                title: t.title.clone(),
                description: t.description.clone(),
                schema: t.schema.to_string(),
                read_only: t.read_only,
            })
            .collect()
    }

    /// Call a tool by its name here (`<id>_<tool>`) with its arguments as JSON. The answer is
    /// JSON text, or text.
    pub async fn call(&self, tool: String, input: String) -> Result<String, CoreError> {
        let def = self
            .tools
            .iter()
            .find(|t| t.name == tool)
            .ok_or_else(|| failed(format!("Unknown tool `{tool}`.")))?;
        let args: serde_json::Value =
            serde_json::from_str(&input).unwrap_or(serde_json::Value::Null);
        let out = self
            .client
            .call_tool(&def.remote, &args)
            .await
            .map_err(failed)?;
        Ok(match out {
            serde_json::Value::String(s) => s,
            other => other.to_string(),
        })
    }
}

/// A server's id from the name the person gave it (`My Notes` is `my_notes`).
#[uniffi::export]
pub fn mcp_clean_id(name: String) -> String {
    mcp::clean_id(&name)
}

/// The address checked: `https://…`, or `http://…` for a server on the person's network.
#[uniffi::export]
pub fn mcp_check_url(url: String) -> Result<String, CoreError> {
    mcp::check_url(&url).map_err(failed)
}
