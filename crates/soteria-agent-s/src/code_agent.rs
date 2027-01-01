//! Budgeted Python/Bash CodeAgent sub-loop & summarizer
//! derived from `gui_agents/s3/agents/code_agent.py`.

use crate::desktop_env::{ActionApprover, ComputerEnvironment, Observation, ScriptExecResult};
use crate::formatters::{call_llm_once, split_thinking_response};
use crate::memory::{CODE_AGENT_PROMPT, CODE_SUMMARY_AGENT_PROMPT};
use base64::Engine as _;
use serde::{Deserialize, Serialize};
use soteria_providers::{ProviderAdapter, ProviderImageInput, ProviderMessage, Reasoning};
use tokio_util::sync::CancellationToken;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CodeAgentStep {
    pub step: usize,
    pub action: String,
    pub thoughts: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CodeAgentResult {
    pub task_instruction: String,
    pub completion_reason: String,
    pub summary: String,
    pub execution_history: Vec<CodeAgentStep>,
    pub steps_executed: usize,
    pub budget: usize,
}

pub fn extract_code_block(action: &str) -> (Option<&'static str>, Option<String>) {
    if let Some(after) = action.split("```python").nth(1)
        && let Some(code) = after.split("```").next()
    {
        return (Some("python"), Some(code.trim().to_string()));
    }
    if let Some(after) = action.split("```bash").nth(1)
        && let Some(code) = after.split("```").next()
    {
        return (Some("bash"), Some(code.trim().to_string()));
    }
    if let Some(after) = action.split("```").nth(1)
        && let Some(code) = after.split("```").next()
    {
        return (None, Some(code.trim().to_string()));
    }
    (None, None)
}

fn format_step_result(res: &ScriptExecResult, step_count: usize) -> String {
    let mut out = format!(
        "Step {} Result:\nStatus: {}\nReturn Code: {}\n",
        step_count + 1,
        res.status,
        res.return_code
    );
    if !res.output.is_empty() {
        out.push_str(&format!("Output:\n{}\n", res.output));
    }
    if !res.error.is_empty() {
        out.push_str(&format!("Error:\n{}\n", res.error));
    }
    out
}

pub struct CodeAgent {
    pub model: String,
    pub budget: usize,
}

impl CodeAgent {
    pub fn new(model: impl Into<String>, budget: usize) -> Self {
        Self {
            model: model.into(),
            budget: budget.max(1),
        }
    }

    pub async fn execute(
        &self,
        task_instruction: &str,
        obs: &Observation,
        provider: &dyn ProviderAdapter,
        env: &dyn ComputerEnvironment,
        approver: &dyn ActionApprover,
        cancel: CancellationToken,
    ) -> Result<CodeAgentResult, String> {
        let b64 = base64::engine::general_purpose::STANDARD.encode(&obs.screenshot_png);
        let mut messages = vec![
            ProviderMessage::System {
                content: CODE_AGENT_PROMPT.into(),
            },
            ProviderMessage::UserMultimodal {
                content: format!(
                    "Task: {task_instruction}\n\nCurrent screenshot is provided for context."
                ),
                images: vec![ProviderImageInput {
                    media_type: "image/png".into(),
                    base64_data: b64,
                    detail: Some("high".into()),
                }],
                put_text_last: false,
            },
        ];

        let mut step_count = 0usize;
        let mut history = Vec::new();
        let mut completion_reason = None;

        while step_count < self.budget {
            if cancel.is_cancelled() {
                return Err("CodeAgent cancelled".into());
            }
            let response = call_llm_once(
                provider,
                &self.model,
                messages.clone(),
                Some(2048),
                Reasoning::Default,
                cancel.clone(),
            )
            .await
            .map_err(|e| format!("CodeAgent LLM error: {e}"))?;

            if response.trim().is_empty() {
                return Err(format!(
                    "Step {}: LLM returned empty response",
                    step_count + 1
                ));
            }
            let (action, thoughts) = split_thinking_response(&response);
            history.push(CodeAgentStep {
                step: step_count + 1,
                action: action.clone(),
                thoughts,
            });

            let upper = action.trim().to_ascii_uppercase();
            if upper == "DONE" {
                completion_reason = Some("DONE".into());
                break;
            }
            if upper == "PARTIAL" {
                completion_reason = Some("PARTIAL".into());
                break;
            }
            if upper == "FAIL" {
                completion_reason = Some("FAIL".into());
                break;
            }

            let (lang, maybe_code) = extract_code_block(&action);
            let exec_result = match (lang, maybe_code) {
                (Some("bash"), Some(code)) => {
                    approver
                        .authorize_action("CodeAgent bash execution", false)
                        .await?;
                    env.run_bash(&code, 30).await
                }
                (Some("python"), Some(code)) => {
                    approver
                        .authorize_action("CodeAgent python execution", false)
                        .await?;
                    env.run_python(&code).await
                }
                (other_lang, _) => ScriptExecResult {
                    status: "skipped".into(),
                    return_code: -1,
                    output: String::new(),
                    error: format!("No executable python/bash block (lang={other_lang:?})"),
                },
            };

            messages.push(ProviderMessage::Assistant {
                content: Some(response),
                tool_calls: Vec::new(),
            });
            messages.push(ProviderMessage::User {
                content: format_step_result(&exec_result, step_count),
            });
            step_count += 1;
        }

        let reason = completion_reason
            .unwrap_or_else(|| format!("BUDGET_EXHAUSTED_AFTER_{step_count}_STEPS"));

        let summary = self
            .generate_summary(provider, task_instruction, &history, cancel)
            .await;

        Ok(CodeAgentResult {
            task_instruction: task_instruction.to_string(),
            completion_reason: reason,
            summary,
            execution_history: history,
            steps_executed: step_count,
            budget: self.budget,
        })
    }

    async fn generate_summary(
        &self,
        provider: &dyn ProviderAdapter,
        task_instruction: &str,
        history: &[CodeAgentStep],
        cancel: CancellationToken,
    ) -> String {
        if history.is_empty() {
            return "No actions were executed.".into();
        }
        let mut ctx = format!("Task: {task_instruction}\n\nExecution Steps:\n");
        for step in history {
            ctx.push_str(&format!("\nStep {}:\n", step.step));
            if !step.thoughts.is_empty() {
                ctx.push_str(&format!("Step summary: {}\n", step.thoughts));
            }
            ctx.push_str(&format!("Action: {}\n", step.action));
        }
        let prompt = format!(
            "{ctx}\n\nProvide a factual summary under 150 words covering: what was executed, what changed, what succeeded, what failed, what remains incomplete, and verification performed or needed."
        );
        call_llm_once(
            provider,
            &self.model,
            vec![
                ProviderMessage::System {
                    content: CODE_SUMMARY_AGENT_PROMPT.into(),
                },
                ProviderMessage::User { content: prompt },
            ],
            Some(512),
            Reasoning::Default,
            cancel,
        )
        .await
        .unwrap_or_else(|e| format!("Summary generation failed: {e}"))
    }
}
