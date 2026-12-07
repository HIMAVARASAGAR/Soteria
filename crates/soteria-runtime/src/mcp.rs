//! MCP stdio JSON-RPC adapter with env expansion (`${VAR:-default}`), kill-on-drop cleanup,
//! and strict subordination to workspace trust & approval policy (`src/services/mcp/*`).

use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::process::Stdio;
use std::sync::LazyLock;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, Command};

static ENV_EXPR_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\$\{([^}]+)\}").unwrap());

pub fn expand_env_vars(value: &str, vars: &HashMap<String, String>) -> (String, Vec<String>) {
    let mut missing = Vec::new();
    let mut out = String::with_capacity(value.len());
    let mut last = 0usize;
    for caps in ENV_EXPR_RE.captures_iter(value) {
        let full = caps.get(0).unwrap();
        out.push_str(&value[last..full.start()]);
        let inner = caps.get(1).unwrap().as_str();
        let (var_name, default_val) = match inner.split_once(":-") {
            Some((k, d)) => (k, Some(d)),
            None => (inner, None),
        };
        if let Some(v) = vars.get(var_name) {
            out.push_str(v);
        } else if let Some(d) = default_val {
            out.push_str(d);
        } else {
            missing.push(var_name.to_string());
            out.push_str(full.as_str());
        }
        last = full.end();
    }
    out.push_str(&value[last..]);
    (out, missing)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct McpToolInfo {
    pub name: String,
    pub description: Option<String>,
    pub input_schema: Value,
}

pub struct StdioMcpClient {
    child: Child,
    next_id: u64,
}

impl StdioMcpClient {
    pub async fn spawn(
        command: &str,
        args: &[String],
        env: &HashMap<String, String>,
    ) -> Result<Self, String> {
        let mut cmd = Command::new(command);
        cmd.env_clear()
            .envs(soteria_security::child_env::child_environment())
            .args(args)
            .envs(env)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        let child = cmd
            .spawn()
            .map_err(|e| format!("Failed to spawn MCP server `{command}`: {e}"))?;
        Ok(Self { child, next_id: 1 })
    }

    pub async fn request(&mut self, method: &str, params: Value) -> Result<Value, String> {
        let id = self.next_id;
        self.next_id += 1;
        let msg = json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params,
        });
        let line = format!("{msg}\n");
        let stdin = self.child.stdin.as_mut().ok_or("MCP stdin closed")?;
        stdin
            .write_all(line.as_bytes())
            .await
            .map_err(|e| e.to_string())?;
        stdin.flush().await.map_err(|e| e.to_string())?;

        let stdout = self.child.stdout.as_mut().ok_or("MCP stdout closed")?;
        let mut reader = BufReader::new(stdout);
        let mut resp_line = String::new();
        loop {
            resp_line.clear();
            let n = reader
                .read_line(&mut resp_line)
                .await
                .map_err(|e| e.to_string())?;
            if n == 0 {
                return Err("MCP server exited before responding".into());
            }
            if let Ok(val) = serde_json::from_str::<Value>(&resp_line)
                && val.get("id").and_then(|v| v.as_u64()) == Some(id)
            {
                if let Some(err) = val.get("error") {
                    return Err(format!("MCP error: {err}"));
                }
                return Ok(val.get("result").cloned().unwrap_or(Value::Null));
            }
        }
    }

    pub async fn list_tools(&mut self) -> Result<Vec<McpToolInfo>, String> {
        let res = self.request("tools/list", json!({})).await?;
        let arr = res
            .get("tools")
            .and_then(|t| t.as_array())
            .cloned()
            .unwrap_or_default();
        Ok(arr
            .into_iter()
            .filter_map(|v| {
                let name = v.get("name")?.as_str()?.to_string();
                let description = v
                    .get("description")
                    .and_then(|d| d.as_str())
                    .map(String::from);
                let input_schema = v
                    .get("inputSchema")
                    .cloned()
                    .unwrap_or_else(|| json!({"type":"object"}));
                Some(McpToolInfo {
                    name,
                    description,
                    input_schema,
                })
            })
            .collect())
    }
}
