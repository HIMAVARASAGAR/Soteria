//! High-level `AgentS3` computer-use coordinator uniting `Worker`, `OSWorldACI` grounding,
//! `ComputerEnvironment` observation/execution, `ActionApprover` trust/approval checks,
//! and cancellation.

use crate::aci::{GroundedCommand, GroundingConfig, extract_ocr_elements_with_tesseract};
use crate::desktop_env::{ActionApprover, ComputerEnvironment};
use crate::worker::{Worker, WorkerStepInfo};
use serde::{Deserialize, Serialize};
use soteria_providers::ProviderAdapter;
use tokio::sync::mpsc::UnboundedSender;
use tokio_util::sync::CancellationToken;

#[derive(Debug, Clone)]
pub struct AgentSConfig {
    pub worker_model: String,
    pub grounding_cfg: GroundingConfig,
    pub max_steps: usize,
    pub max_trajectory_length: usize,
    pub enable_reflection: bool,
    pub code_agent_budget: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentSStepRecord {
    pub step: usize,
    pub summary: String,
    pub grounded: GroundedCommand,
    pub execution_output: String,
    pub reflection: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentSProgress {
    pub step: usize,
    pub max_steps: usize,
    pub summary: String,
    pub detail_line: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentSRunReport {
    pub instruction: String,
    pub completion_status: String,
    pub steps: Vec<AgentSStepRecord>,
    pub notes: Vec<String>,
    pub final_observation_summary: Option<String>,
}

pub struct AgentS3 {
    pub worker: Worker,
    pub max_steps: usize,
}

impl AgentS3 {
    pub fn new(config: AgentSConfig, env: &dyn ComputerEnvironment) -> Self {
        let worker = Worker::new(
            env.platform_name(),
            config.worker_model,
            config.grounding_cfg,
            config.max_trajectory_length,
            config.enable_reflection,
            config.code_agent_budget,
            env.code_controller_enabled(),
        );
        Self {
            worker,
            max_steps: config.max_steps.clamp(1, 100),
        }
    }

    pub fn reset(&mut self) {
        self.worker.reset();
    }

    pub async fn predict_next_step(
        &mut self,
        instruction: &str,
        gen_provider: &dyn ProviderAdapter,
        grounding_provider: &dyn ProviderAdapter,
        env: &dyn ComputerEnvironment,
        approver: &dyn ActionApprover,
        cancel: CancellationToken,
    ) -> Result<WorkerStepInfo, String> {
        let obs = env.capture_observation().await?;
        self.worker
            .generate_next_action(
                instruction,
                &obs,
                gen_provider,
                grounding_provider,
                env,
                approver,
                cancel,
            )
            .await
    }

    pub async fn run_task(
        &mut self,
        instruction: &str,
        gen_provider: &dyn ProviderAdapter,
        grounding_provider: &dyn ProviderAdapter,
        env: &dyn ComputerEnvironment,
        approver: &dyn ActionApprover,
        cancel: CancellationToken,
    ) -> Result<AgentSRunReport, String> {
        self.run_task_with_progress(
            instruction,
            gen_provider,
            grounding_provider,
            env,
            approver,
            cancel,
            None,
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn run_task_with_progress(
        &mut self,
        instruction: &str,
        gen_provider: &dyn ProviderAdapter,
        grounding_provider: &dyn ProviderAdapter,
        env: &dyn ComputerEnvironment,
        approver: &dyn ActionApprover,
        cancel: CancellationToken,
        progress_tx: Option<UnboundedSender<AgentSProgress>>,
    ) -> Result<AgentSRunReport, String> {
        self.reset();
        let mut records = Vec::new();
        let mut completion_status = format!("MAX_STEPS_{}", self.max_steps);
        let mut executed_mutating_actions = 0usize;
        let mut consecutive_transient_errors = 0usize;
        let mut final_observation_summary = None;

        for step_idx in 0..self.max_steps {
            if cancel.is_cancelled() {
                completion_status = "CANCELLED".into();
                break;
            }
            if let Some(ref tx) = progress_tx {
                let _ = tx.send(AgentSProgress {
                    step: step_idx + 1,
                    max_steps: self.max_steps,
                    summary: format!(
                        "Step {}/{}: capturing screen & planning…",
                        step_idx + 1,
                        self.max_steps
                    ),
                    detail_line: "Observing desktop and querying Worker/Grounding models".into(),
                });
            }

            let info = match self
                .predict_next_step(
                    instruction,
                    gen_provider,
                    grounding_provider,
                    env,
                    approver,
                    cancel.clone(),
                )
                .await
            {
                Ok(info) => {
                    consecutive_transient_errors = 0;
                    info
                }
                Err(err) => {
                    let lower = err.to_ascii_lowercase();
                    let fatal = cancel.is_cancelled()
                        || lower.contains("vision-capable")
                        || lower.contains("does not accept screenshot")
                        || lower.contains("blocked:")
                        || lower.contains("unauthorized")
                        || consecutive_transient_errors >= 2;
                    if fatal {
                        return Err(err);
                    }
                    consecutive_transient_errors += 1;
                    self.worker.note_recovery_feedback(format!(
                        "Previous step failed before executing an action: {err}. \
                         Inspect the fresh screenshot, consider keyboard hotkeys or alternative UI elements, \
                         and continue cleanly without restarting the whole task."
                    ));
                    if let Some(ref tx) = progress_tx {
                        let _ = tx.send(AgentSProgress {
                            step: step_idx + 1,
                            max_steps: self.max_steps,
                            summary: format!(
                                "Step {}/{} transient issue; recovering…",
                                step_idx + 1,
                                self.max_steps
                            ),
                            detail_line: err.clone(),
                        });
                    }
                    tokio::time::sleep(std::time::Duration::from_millis(350)).await;
                    continue;
                }
            };

            let summary = info.grounded.summary();
            match &info.grounded {
                GroundedCommand::Done => {
                    if executed_mutating_actions == 0 && step_idx + 1 < self.max_steps {
                        self.worker.note_recovery_feedback(
                            "Premature agent.done() rejected: zero UI actions have been executed so far. \
                             Inspect the current screen, execute the necessary steps for the user's request, \
                             verify the outcome on the updated screenshot, and only then call agent.done().",
                        );
                        if let Some(ref tx) = progress_tx {
                            let _ = tx.send(AgentSProgress {
                                step: step_idx + 1,
                                max_steps: self.max_steps,
                                summary: format!(
                                    "Step {}/{}: rejected premature Done; continuing task",
                                    step_idx + 1,
                                    self.max_steps
                                ),
                                detail_line: "Worker tried to declare done before acting".into(),
                            });
                        }
                        continue;
                    }
                    final_observation_summary =
                        build_final_observation_summary(env, info.reflection.as_deref()).await;
                    records.push(AgentSStepRecord {
                        step: step_idx + 1,
                        summary: summary.clone(),
                        grounded: info.grounded,
                        execution_output: "DONE".into(),
                        reflection: info.reflection,
                    });
                    if let Some(ref tx) = progress_tx {
                        let _ = tx.send(AgentSProgress {
                            step: step_idx + 1,
                            max_steps: self.max_steps,
                            summary: format!(
                                "Step {}/{}: verified completion",
                                step_idx + 1,
                                self.max_steps
                            ),
                            detail_line: final_observation_summary
                                .clone()
                                .unwrap_or_else(|| "Task completed".into()),
                        });
                    }
                    completion_status = "DONE".into();
                    break;
                }
                GroundedCommand::Fail => {
                    final_observation_summary =
                        build_final_observation_summary(env, info.reflection.as_deref()).await;
                    records.push(AgentSStepRecord {
                        step: step_idx + 1,
                        summary,
                        grounded: info.grounded,
                        execution_output: "FAIL".into(),
                        reflection: info.reflection,
                    });
                    completion_status = "FAIL".into();
                    break;
                }
                GroundedCommand::CallCodeAgent { .. } => {
                    executed_mutating_actions += 1;
                    let exec_out = info
                        .code_agent_output
                        .as_ref()
                        .map(|r| {
                            format!(
                                "{} ({} steps): {}",
                                r.completion_reason, r.steps_executed, r.summary
                            )
                        })
                        .unwrap_or_else(|| "CodeAgent completed".into());
                    if let Some(ref tx) = progress_tx {
                        let _ = tx.send(AgentSProgress {
                            step: step_idx + 1,
                            max_steps: self.max_steps,
                            summary: format!(
                                "Step {}/{}: {}",
                                step_idx + 1,
                                self.max_steps,
                                summary
                            ),
                            detail_line: exec_out.clone(),
                        });
                    }
                    records.push(AgentSStepRecord {
                        step: step_idx + 1,
                        summary,
                        grounded: info.grounded,
                        execution_output: exec_out,
                        reflection: info.reflection,
                    });
                }
                cmd => {
                    approver
                        .authorize_action(&summary, cmd.is_read_only())
                        .await?;
                    let exec_out = match env.execute_grounded(cmd).await {
                        Ok(out) => out,
                        Err(err) => {
                            if consecutive_transient_errors >= 2 {
                                return Err(err);
                            }
                            consecutive_transient_errors += 1;
                            self.worker.note_recovery_feedback(format!(
                                "Action `{summary}` execution returned error: {err}. \
                                 Recover cleanly from the current screen using an alternative action or hotkey."
                            ));
                            records.push(AgentSStepRecord {
                                step: step_idx + 1,
                                summary,
                                grounded: info.grounded,
                                execution_output: format!("ERROR: {err}"),
                                reflection: info.reflection,
                            });
                            continue;
                        }
                    };
                    if !cmd.is_read_only() {
                        executed_mutating_actions += 1;
                        if !matches!(cmd, GroundedCommand::Wait { .. }) {
                            // Give OS windows, Chrome tabs, and page loads time to settle before next capture.
                            tokio::time::sleep(std::time::Duration::from_millis(650)).await;
                        }
                    }
                    if let Some(ref tx) = progress_tx {
                        let _ = tx.send(AgentSProgress {
                            step: step_idx + 1,
                            max_steps: self.max_steps,
                            summary: format!(
                                "Step {}/{}: {}",
                                step_idx + 1,
                                self.max_steps,
                                summary
                            ),
                            detail_line: exec_out.clone(),
                        });
                    }
                    records.push(AgentSStepRecord {
                        step: step_idx + 1,
                        summary,
                        grounded: info.grounded,
                        execution_output: exec_out,
                        reflection: info.reflection,
                    });
                }
            }
        }

        Ok(AgentSRunReport {
            instruction: instruction.to_string(),
            completion_status,
            steps: records,
            notes: self.worker.notes.clone(),
            final_observation_summary,
        })
    }
}

async fn build_final_observation_summary(
    env: &dyn ComputerEnvironment,
    reflection: Option<&str>,
) -> Option<String> {
    let frontmost = env.frontmost_app().await;
    let mut parts = Vec::new();
    if let Some(app) = frontmost {
        parts.push(format!("Frontmost app: {app}"));
    }
    if let Ok(obs) = env.capture_observation().await {
        parts.push(format!("Final screen: {}x{}px", obs.width, obs.height));
        if let Ok((_, els)) = extract_ocr_elements_with_tesseract(&obs.screenshot_png) {
            let preview: Vec<String> = els
                .into_iter()
                .map(|e| e.text.trim().to_string())
                .filter(|t| !t.is_empty())
                .take(18)
                .collect();
            if !preview.is_empty() {
                parts.push(format!("Visible OCR text: {}", preview.join(" | ")));
            }
        }
    }
    if let Some(refl) = reflection
        && !refl.trim().is_empty()
    {
        parts.push(format!("Reflection: {}", refl.trim()));
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join("\n"))
    }
}
