//! Behavioral integration tests for the reengineered Agent-S subsystem:
//! - AgentS3 Worker + Reflection + CodeAgent sub-loop + Visual Grounding + Format Retry
//! - Trust/approval fail-closed gating
//! - BehaviorNarrator + ComparativeJudge (bBoN)
//! - Multimodal wire payload inspection

use async_trait::async_trait;
use soteria_agent_s::{
    AgentS3, AgentSConfig, BehaviorNarrator, ComparativeJudge, CoordinateConvention,
    GroundedCommand, GroundingConfig, MockComputerEnvironment, MouseButton, TrajectorySummary,
    TrustOnlyApprover,
};
use soteria_providers::{
    ProviderAdapter, ProviderChatRequest, ProviderError, ProviderKind, ProviderMessage, StreamChunk,
};
use soteria_security::trust::TrustMode;
use std::sync::Mutex;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

struct ScriptedVisionProvider {
    model: String,
    calls: Mutex<Vec<ProviderChatRequest>>,
}

impl ScriptedVisionProvider {
    fn new(model: &str) -> Self {
        Self {
            model: model.into(),
            calls: Mutex::new(Vec::new()),
        }
    }
}

#[async_trait]
impl ProviderAdapter for ScriptedVisionProvider {
    fn kind(&self) -> ProviderKind {
        ProviderKind::OpenAiCompatible
    }
    fn model(&self) -> &str {
        &self.model
    }
    async fn stream_chat(
        &self,
        req: ProviderChatRequest,
        tx: mpsc::Sender<StreamChunk>,
        _cancel: CancellationToken,
    ) -> Result<(), ProviderError> {
        let idx = {
            let mut g = self.calls.lock().unwrap();
            let c = g.len();
            g.push(req.clone());
            c
        };
        let sys = req
            .messages
            .first()
            .and_then(|m| match m {
                ProviderMessage::System { content } => Some(content.as_str()),
                _ => None,
            })
            .unwrap_or("");
        let last_text = req
            .messages
            .last()
            .map(|m| match m {
                ProviderMessage::User { content }
                | ProviderMessage::UserMultimodal { content, .. } => content.as_str(),
                _ => "",
            })
            .unwrap_or("");

        let reply = if sys.contains("Output the unique word id") {
            "2".to_string()
        } else if last_text.starts_with("Query:") {
            // Grounding model returns normalized coordinates [500, 500]
            "(500, 500)".to_string()
        } else if sys.contains("code execution agent") {
            if last_text.contains("Step 1 Result:") {
                "<thoughts>Script done.</thoughts>\n<answer>DONE</answer>".to_string()
            } else {
                "<thoughts>Inspect workspace files.</thoughts>\n<answer>```python\nprint('hello')\n```</answer>".to_string()
            }
        } else if sys.contains("code execution summarizer") {
            "Executed Python script and printed hello.".to_string()
        } else if sys.contains("Trajectory Reflection Agent") {
            "Case 2. Continue proceeding as planned.".to_string()
        } else if sys.contains("You compare BEFORE") {
            "<thoughts>Observed red click circle and updated state.</thoughts>\n<answer>- Clicked target button</answer>".to_string()
        } else if sys.contains("impartial trajectory evaluator") {
            "<thoughts>Trajectory 2 completed the goal cleanly.</thoughts>\n<answer>2</answer>"
                .to_string()
        } else if last_text.contains("Your previous response was not formatted correctly") {
            "Fixed formatting.\n```python\nagent.done()\n```".to_string()
        } else {
            // Main Worker turn progression
            let user_turns = req
                .messages
                .iter()
                .filter(|m| matches!(m, ProviderMessage::UserMultimodal { .. }))
                .count();
            match user_turns {
                1 => "(Next Action) Delegate inspection to code agent.\n```python\nagent.call_code_agent()\n```".to_string(),
                2 => {
                    assert!(last_text.contains("REFLECTION:"), "expected reflection injected");
                    assert!(last_text.contains("CODE AGENT RESULT:"), "expected code agent result injected");
                    "(Next Action) Click Submit.\n```python\nagent.click(\"The Submit button\", 1, \"left\")\n```".to_string()
                }
                _ => {
                    // Emit bad multi-action once to exercise formatter retry loop!
                    "Bad response without code block.".to_string()
                }
            }
        };

        let _ = tx.send(StreamChunk::TextDelta(reply)).await;
        let _ = tx
            .send(StreamChunk::Done {
                finish_reason: "stop".into(),
            })
            .await;
        let _ = idx;
        Ok(())
    }
}

#[tokio::test]
async fn agent_s3_executes_code_agent_reflection_grounding_and_format_retry() {
    let env = MockComputerEnvironment::new("darwin", 1920, 1080, true);
    let provider = ScriptedVisionProvider::new("gpt-4o");
    let approver = TrustOnlyApprover {
        trust_mode: TrustMode::Trusted,
    };

    let cfg = AgentSConfig {
        worker_model: "gpt-4o".into(),
        reflection_model: None,
        grounding_cfg: GroundingConfig {
            width: 1000,
            height: 1000,
            model: "ui-tars-1.5-7b".into(),
            convention: CoordinateConvention::Normalized1000,
        },
        max_steps: 6,
        max_trajectory_length: 8,
        enable_reflection: true,
        code_agent_budget: 5,
        verify_outcome_with_llm: false,
    };
    let mut agent = AgentS3::new(cfg.clone(), &env);
    let report = agent
        .run_task(
            "Run Python check and click Submit",
            &provider,
            &provider,
            &env,
            &approver,
            CancellationToken::new(),
        )
        .await
        .expect("AgentS3 run should complete cleanly");

    assert_eq!(report.completion_status, "DONE");
    assert_eq!(report.steps.len(), 3);
    assert!(matches!(
        report.steps[0].grounded,
        GroundedCommand::CallCodeAgent { .. }
    ));
    assert_eq!(
        report.steps[1].grounded,
        GroundedCommand::Click {
            x: 960,
            y: 540,
            num_clicks: 1,
            button: MouseButton::Left,
            hold_keys: Vec::new(),
        }
    );
    assert_eq!(env.recorded_commands().len(), 1);

    // Ensure ReadOnly trust mode fails closed before running any CodeAgent or GUI mutation.
    let deny_approver = TrustOnlyApprover {
        trust_mode: TrustMode::ReadOnly,
    };
    let mut blocked_agent = AgentS3::new(cfg, &env);
    let err = blocked_agent
        .run_task(
            "Attempt action while ReadOnly",
            &provider,
            &provider,
            &env,
            &deny_approver,
            CancellationToken::new(),
        )
        .await
        .unwrap_err();
    assert!(err.contains("Trusted"));
}

#[tokio::test]
async fn bbon_behavior_narrator_and_comparative_judge_select_winner() {
    let provider = ScriptedVisionProvider::new("gpt-4o");
    let before = soteria_agent_s::RgbaCanvas::filled(640, 480, [20, 20, 20, 255]).encode_png();
    let after = soteria_agent_s::RgbaCanvas::filled(640, 480, [40, 60, 80, 255]).encode_png();

    let cap = BehaviorNarrator::judge_step(
        1,
        &before,
        &after,
        &GroundedCommand::Click {
            x: 200,
            y: 150,
            num_clicks: 1,
            button: MouseButton::Left,
            hold_keys: Vec::new(),
        },
        &provider,
        "gpt-4o",
        CancellationToken::new(),
    )
    .await
    .unwrap();
    assert!(cap.fact_answer.contains("Fact Caption from Screenshot 1"));

    let trajectories = vec![
        TrajectorySummary {
            label: "rollout-1".into(),
            initial_screenshot_png: before.clone(),
            final_screenshot_png: before,
            fact_captions: vec!["Clicked wrong area".into()],
        },
        TrajectorySummary {
            label: "rollout-2".into(),
            initial_screenshot_png: after.clone(),
            final_screenshot_png: after,
            fact_captions: vec![cap.fact_answer],
        },
    ];
    let (idx, ans, _thoughts) = ComparativeJudge::select_best_trajectory(
        "Click button",
        &trajectories,
        &provider,
        "gpt-4o",
        CancellationToken::new(),
    )
    .await
    .unwrap();
    assert_eq!(ans, "2");
    assert_eq!(idx, Some(1));
}

#[tokio::test]
async fn agent_s3_rejects_premature_done_and_streams_progress() {
    struct PrematureDoneProvider {
        calls: Mutex<usize>,
    }
    #[async_trait]
    impl ProviderAdapter for PrematureDoneProvider {
        fn kind(&self) -> ProviderKind {
            ProviderKind::OpenAiCompatible
        }
        fn model(&self) -> &str {
            "gpt-4o"
        }
        async fn stream_chat(
            &self,
            req: ProviderChatRequest,
            tx: mpsc::Sender<StreamChunk>,
            _cancel: CancellationToken,
        ) -> Result<(), ProviderError> {
            let last_text = req
                .messages
                .last()
                .map(|m| match m {
                    ProviderMessage::User { content }
                    | ProviderMessage::UserMultimodal { content, .. } => content.as_str(),
                    _ => "",
                })
                .unwrap_or("");
            let sys = req
                .messages
                .first()
                .and_then(|m| match m {
                    ProviderMessage::System { content } => Some(content.as_str()),
                    _ => None,
                })
                .unwrap_or("");
            let reply = if sys.contains("Trajectory Reflection Agent") {
                "Case 2. Continue proceeding as planned.".to_string()
            } else {
                let mut n = self.calls.lock().unwrap();
                *n += 1;
                if *n == 1 {
                    "```python\nagent.done()\n```".to_string()
                } else if *n == 2 {
                    assert!(
                        last_text.contains("RECOVERY GUIDANCE"),
                        "Expected recovery guidance after premature done: {last_text}"
                    );
                    "```python\nagent.open(\"Google Chrome\")\n```".to_string()
                } else {
                    "```python\nagent.done()\n```".to_string()
                }
            };
            let _ = tx.send(StreamChunk::TextDelta(reply)).await;
            let _ = tx
                .send(StreamChunk::Done {
                    finish_reason: "stop".into(),
                })
                .await;
            Ok(())
        }
    }

    let env = MockComputerEnvironment::new("darwin", 1920, 1080, false);
    let provider = PrematureDoneProvider {
        calls: Mutex::new(0),
    };
    let approver = TrustOnlyApprover {
        trust_mode: TrustMode::Trusted,
    };
    let cfg = AgentSConfig {
        worker_model: "gpt-4o".into(),
        reflection_model: None,
        grounding_cfg: GroundingConfig {
            width: 0,
            height: 0,
            model: "gpt-4o".into(),
            convention: CoordinateConvention::Auto,
        },
        max_steps: 5,
        max_trajectory_length: 4,
        enable_reflection: true,
        code_agent_budget: 5,
        verify_outcome_with_llm: false,
    };
    let mut agent = AgentS3::new(cfg, &env);
    let (tx, mut rx) = mpsc::unbounded_channel();
    let report = agent
        .run_task_with_progress(
            "Open Google Chrome",
            &provider,
            &provider,
            &env,
            &approver,
            CancellationToken::new(),
            Some(tx),
        )
        .await
        .expect("AgentS3 should recover from premature Done and succeed");
    assert_eq!(report.completion_status, "DONE");
    assert_eq!(report.steps.len(), 2);
    assert!(matches!(
        report.steps[0].grounded,
        GroundedCommand::Open { .. }
    ));
    assert!(report.final_observation_summary.is_some());

    let mut progress = Vec::new();
    while let Ok(p) = rx.try_recv() {
        progress.push(p);
    }
    assert!(
        progress
            .iter()
            .any(|p| p.summary.contains("rejected premature Done")),
        "Expected premature Done progress notification: {progress:?}"
    );
}

#[tokio::test]
async fn agent_s3_rejects_done_when_reflection_reports_deviation_and_propagates_cancel() {
    struct DeviationThenCompleteProvider {
        step: Mutex<usize>,
    }
    #[async_trait]
    impl ProviderAdapter for DeviationThenCompleteProvider {
        fn kind(&self) -> ProviderKind {
            ProviderKind::OpenAiCompatible
        }
        fn model(&self) -> &str {
            "worker-test"
        }
        async fn stream_chat(
            &self,
            req: ProviderChatRequest,
            tx: mpsc::Sender<StreamChunk>,
            _cancel: CancellationToken,
        ) -> Result<(), ProviderError> {
            let sys = req
                .messages
                .first()
                .and_then(|m| match m {
                    ProviderMessage::System { content } => Some(content.as_str()),
                    _ => None,
                })
                .unwrap_or("");
            let last_text = req
                .messages
                .last()
                .map(|m| match m {
                    ProviderMessage::User { content }
                    | ProviderMessage::UserMultimodal { content, .. } => content.as_str(),
                    _ => "",
                })
                .unwrap_or("");
            let reply = {
                let mut s = self.step.lock().unwrap();
                if sys.contains("Trajectory Reflection Agent") {
                    if last_text.contains("agent.open") {
                        "The agent landed on a GitHub page instead of Google search results. Not yet complete.".into()
                    } else {
                        "Task completed cleanly.".into()
                    }
                } else {
                    *s += 1;
                    match *s {
                        1 => "```python\nagent.open(\"Google Chrome\")\n```".into(),
                        2 => "```python\nagent.done()\n```".into(),
                        3 => {
                            assert!(
                                last_text.contains("unresolved gaps")
                                    || last_text.contains("RECOVERY GUIDANCE")
                            );
                            "```python\nagent.hotkey([\"command\", \"l\"])\n```".into()
                        }
                        _ => "```python\nagent.done()\n```".into(),
                    }
                }
            };
            let _ = tx.send(StreamChunk::TextDelta(reply)).await;
            let _ = tx
                .send(StreamChunk::Done {
                    finish_reason: "stop".into(),
                })
                .await;
            Ok(())
        }
    }

    let env = MockComputerEnvironment::new("darwin", 1920, 1080, false);
    let provider = DeviationThenCompleteProvider {
        step: Mutex::new(0),
    };
    let approver = TrustOnlyApprover {
        trust_mode: TrustMode::Trusted,
    };
    let cfg = AgentSConfig {
        worker_model: "worker-test".into(),
        reflection_model: Some("refl-test".into()),
        grounding_cfg: GroundingConfig {
            width: 0,
            height: 0,
            model: "grounder-test".into(),
            convention: CoordinateConvention::Normalized1000,
        },
        max_steps: 6,
        max_trajectory_length: 4,
        enable_reflection: true,
        code_agent_budget: 5,
        verify_outcome_with_llm: false,
    };
    let mut agent = AgentS3::new(cfg, &env);
    let report = agent
        .run_task_with_roles(
            "Search Google for Soteria",
            &provider,
            &provider,
            &provider,
            &env,
            &approver,
            CancellationToken::new(),
            None,
        )
        .await
        .expect("Should recover from deviated Done");
    assert_eq!(report.completion_status, "DONE");
    assert_eq!(report.telemetry.worker_model, "worker-test");
    assert_eq!(report.telemetry.grounding_model, "grounder-test");
    assert_eq!(report.telemetry.reflection_model, "refl-test");
    assert_eq!(report.steps.len(), 3);

    // Pre-cancelled grounding must return `Request cancelled` without `"Grounding retry failed"`.
    let pre_cancel = CancellationToken::new();
    pre_cancel.cancel();
    let cancel_err = soteria_agent_s::ground_element_coords_with_telemetry(
        &provider,
        &GroundingConfig {
            width: 0,
            height: 0,
            model: "grounder-test".into(),
            convention: CoordinateConvention::Auto,
        },
        "The search bar",
        &soteria_agent_s::Observation {
            screenshot_png: vec![],
            width: 1440,
            height: 936,
        },
        pre_cancel,
    )
    .await
    .unwrap_err();
    assert_eq!(cancel_err, "Request cancelled");
}

#[tokio::test]
async fn agent_s3_grouped_batch_execution_reduces_inference_and_captures_read_page() {
    struct BatchingMockProvider {
        calls: Mutex<usize>,
    }

    #[async_trait::async_trait]
    impl ProviderAdapter for BatchingMockProvider {
        fn kind(&self) -> ProviderKind {
            ProviderKind::OpenAiCompatible
        }

        fn model(&self) -> &str {
            "mock-worker"
        }

        async fn stream_chat(
            &self,
            _req: ProviderChatRequest,
            tx: mpsc::Sender<StreamChunk>,
            _cancel: CancellationToken,
        ) -> Result<(), ProviderError> {
            let n = {
                let mut g = self.calls.lock().unwrap();
                *g += 1;
                *g
            };
            let reply = if n == 1 {
                "```python\nagent.open(\"Google Chrome\")\nagent.wait(0.1)\nagent.hotkey([\"command\", \"l\"])\nagent.type(element_description=None, text=\"soteria\", overwrite=False, enter=True)\nagent.read_page(max_chars=500)\n```".to_string()
            } else {
                "```python\nagent.done()\n```".to_string()
            };
            let _ = tx.send(StreamChunk::TextDelta(reply)).await;
            let _ = tx
                .send(StreamChunk::Done {
                    finish_reason: "stop".into(),
                })
                .await;
            Ok(())
        }
    }

    let env = MockComputerEnvironment::new("darwin", 1440, 900, false);
    let provider = BatchingMockProvider {
        calls: Mutex::new(0),
    };
    let approver = TrustOnlyApprover {
        trust_mode: TrustMode::Trusted,
    };
    let cfg = AgentSConfig {
        worker_model: "mock-worker".into(),
        reflection_model: Some("mock-refl".into()),
        grounding_cfg: GroundingConfig {
            width: 0,
            height: 0,
            model: "mock-grounder".into(),
            convention: CoordinateConvention::Normalized1000,
        },
        max_steps: 6,
        max_trajectory_length: 2,
        enable_reflection: true,
        code_agent_budget: 0,
        verify_outcome_with_llm: false,
    };
    let mut agent = AgentS3::new(cfg, &env);
    let report = agent
        .run_task_with_roles(
            "Open Chrome and search for soteria",
            &provider,
            &provider,
            &provider,
            &env,
            &approver,
            CancellationToken::new(),
            None,
        )
        .await
        .expect("grouped batch run succeeds");
    assert_eq!(report.completion_status, "DONE");
    // Step 1 executes all 5 batched substeps, Step 2 finishes cleanly in only 2 worker steps (6 total action records).
    assert_eq!(report.steps.len(), 6);
    assert_eq!(report.steps.iter().filter(|s| s.step == 1).count(), 5);
    assert_eq!(report.steps[5].step, 2);
    assert_eq!(report.steps[5].execution_output, "DONE");
    assert!(
        report.notes.iter().any(|n| n.contains("[ReadPage]")),
        "expected ReadPage extracted text in notes: {:?}",
        report.notes
    );
    assert!(
        *provider.calls.lock().unwrap() <= 3,
        "grouped batch must minimize LLM inference calls, got {}",
        *provider.calls.lock().unwrap()
    );
    let log = env.recorded_commands();
    assert!(
        log.iter()
            .any(|c| matches!(c, GroundedCommand::Open { .. }))
    );
    assert!(
        log.iter()
            .any(|c| matches!(c, GroundedCommand::Hotkey { .. }))
    );
    assert!(
        log.iter()
            .any(|c| matches!(c, GroundedCommand::Type { enter: true, .. }))
    );
    assert!(
        log.iter()
            .any(|c| matches!(c, GroundedCommand::ReadPage { .. }))
    );
}
