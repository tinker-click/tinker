//! A plugin as a `Connector`.

use super::compile::Scope;
use super::model::HttpPlugin;
use super::request::check_args;
use super::PluginMeta;
use crate::connectors::{Connector, Field, Tool, Values};
use futures_util::future::BoxFuture;
use serde_json::Value;
use std::collections::HashSet;

/// What the registry holds: a plugin that lives for the rest of the process.
pub struct PluginRef(pub(super) &'static HttpPlugin);

impl PluginRef {
    pub fn new(p: &'static HttpPlugin) -> &'static PluginRef {
        Box::leak(Box::new(PluginRef(p)))
    }
}

impl Connector for PluginRef {
    fn id(&self) -> &'static str {
        self.0.id
    }
    fn name(&self) -> &'static str {
        self.0.name
    }
    fn description(&self) -> &'static str {
        self.0.description
    }
    fn guide(&self) -> &'static str {
        self.0.guide
    }
    fn fields(&self) -> Vec<Field> {
        self.0.fields.clone()
    }
    fn tools(&self) -> Vec<Tool> {
        let p: &'static HttpPlugin = self.0;
        p.tools
            .iter()
            .map(|t| Tool {
                name: t.name,
                title: t.title,
                description: t.description,
                schema: t.schema.clone(),
                access: t.access,
            })
            .collect()
    }
    fn plugin(&self) -> Option<&PluginMeta> {
        Some(&self.0.meta)
    }

    fn test<'a>(&'a self, values: &'a Values) -> BoxFuture<'a, Result<String, String>> {
        Box::pin(async move {
            let p = self.0;
            let Some(http) = &p.test else {
                return Ok("Saved. This connector has no connection test.".into());
            };
            let fields: HashSet<String> = p.fields.iter().map(|f| f.key.to_string()).collect();
            let scope = Scope {
                fields: &fields,
                params: &[],
            };
            p.request(http, &scope, values, &Value::Null)
                .await
                .map(|_| format!("{} answered.", p.name))
                .map_err(|e| p.redact(e, values))
        })
    }

    fn call<'a>(
        &'a self,
        tool: &'a str,
        values: &'a Values,
        args: &'a Value,
    ) -> BoxFuture<'a, Result<Value, String>> {
        Box::pin(async move {
            let p = self.0;
            let t = p
                .tool(tool)
                .ok_or_else(|| format!("Unknown tool `{tool}`."))?;
            let run = async {
                check_args(&t.params, args)?;
                let fields: HashSet<String> = p.fields.iter().map(|f| f.key.to_string()).collect();
                let scope = Scope {
                    fields: &fields,
                    params: &t.params,
                };
                p.request(&t.http, &scope, values, args).await
            };
            run.await.map_err(|e| p.redact(e, values))
        })
    }

    fn describe(&self, tool: &str, args: &Value) -> String {
        let p = self.0;
        let title = p.tool(tool).map_or(tool, |t| t.title);
        let args = match args {
            Value::Object(m) if !m.is_empty() => {
                serde_json::to_string_pretty(args).unwrap_or_default()
            }
            _ => String::new(),
        };
        format!("{title}\nvia {}\n\n{args}", p.hosts.join(", "))
    }
}
