//! High-level `AgentS3` computer-use coordinator uniting `Worker`, `OSWorldACI` grounding,
//! `ComputerEnvironment` observation/execution, `ActionApprover` trust/approval checks,
//! and cancellation.

use crate::aci::{GroundedCommand, GroundingConfig};
use crate::desktop_env::{ActionApprover, ComputerEnvironment};
use crate::worker::{Worker, WorkerStepInfo};
use serde::{Deserialize, Serialize};
use soteria_providers::ProviderAdapter;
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
pub struct AgentSRunReport {
    pub instruction: String,
    pub completion_status: String,
    pub steps: Vec<AgentSStepRecord>,
    pub notes: Vec<String>,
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
        self.reset();
        let mut records = Vec::new();
        let mut completion_status = format!("MAX_STEPS_{}", self.max_steps);

        for step_idx in 0..self.max_steps {
            if cancel.is_cancelled() {
                completion_status = "CANCELLED".into();
                break;
            }
            let info = self
                .predict_next_step(
                    instruction,
                    gen_provider,
                    grounding_provider,
                    env,
                    approver,
                    cancel.clone(),
                )
                .await?;

            let summary = info.grounded.summary();
            match &info.grounded {
                GroundedCommand::Done => {
                    records.push(AgentSStepRecord {
                        step: step_idx + 1,
                        summary,
                        grounded: info.grounded,
                        execution_output: "DONE".into(),
                        reflection: info.reflection,
                    });
                    completion_status = "DONE".into();
                    break;
                }
                GroundedCommand::Fail => {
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
                    let exec_out = env.execute_grounded(cmd).await?;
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
        })
    }
}
