//! Behavior Best-of-N (bBoN): Visual action marker overlay + zoomed after-crop BehaviorNarrator
//! and ComparativeJudge derived from `gui_agents/s3/bbon/{behavior_narrator.py, comparative_judge.py}`.

use crate::aci::GroundedCommand;
use crate::desktop_env::RgbaCanvas;
use crate::formatters::{
    FormatChecker, call_llm_formatted, evidence_answer_tag_check, integer_answer_check,
    split_thinking_response,
};
use crate::memory::{BEHAVIOR_NARRATOR_SYSTEM_PROMPT, VLM_EVALUATOR_PROMPT_COMPARATIVE_BASELINE};
use base64::Engine as _;
use serde::{Deserialize, Serialize};
use soteria_providers::{ProviderAdapter, ProviderImageInput, ProviderMessage, Reasoning};
use tokio_util::sync::CancellationToken;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FactCaption {
    pub step: usize,
    pub fact_thoughts: String,
    pub fact_answer: String,
}

#[derive(Debug, Clone)]
pub struct TrajectorySummary {
    pub label: String,
    pub initial_screenshot_png: Vec<u8>,
    pub final_screenshot_png: Vec<u8>,
    pub fact_captions: Vec<String>,
}

pub struct AnnotatedStepImages {
    pub marked_before: Vec<u8>,
    pub marked_after: Vec<u8>,
    pub zoomed_after: Option<Vec<u8>>,
}

/// Annotates BEFORE screenshots with Click (red), MoveTo (blue), DragTo (green + line) markers
/// and extracts upscaled zoomed AFTER crop around the mouse target (`behavior_narrator.py`).
pub fn annotate_before_and_zoom_after(
    before_png: &[u8],
    after_png: &[u8],
    cmd: &GroundedCommand,
) -> Result<AnnotatedStepImages, String> {
    let mut before = RgbaCanvas::decode_png(before_png)?;
    let mut after = RgbaCanvas::decode_png(after_png)?;

    let mut focus_xy: Option<(i32, i32)> = None;
    match cmd {
        GroundedCommand::Click { x, y, .. }
        | GroundedCommand::Type {
            click_xy: Some((x, y)),
            ..
        } => {
            before.draw_circle(*x, *y, 6, [255, 0, 0, 255]);
            focus_xy = Some((*x, *y));
        }
        GroundedCommand::DragAndDrop { x1, y1, x2, y2, .. } => {
            before.draw_circle(*x1, *y1, 5, [0, 0, 255, 255]);
            before.draw_line(*x1, *y1, *x2, *y2, [0, 255, 0, 255], 3);
            before.draw_circle(*x2, *y2, 5, [0, 255, 0, 255]);
            focus_xy = Some((*x2, *y2));
        }
        _ => {}
    }

    let zoomed = if let Some((fx, fy)) = focus_xy {
        let zw = 300u32.min(after.width);
        let zh = 300u32.min(after.height);
        let left = (fx - (zw as i32 / 2))
            .max(0)
            .min(after.width.saturating_sub(zw) as i32) as u32;
        let top = (fy - (zh as i32 / 2))
            .max(0)
            .min(after.height.saturating_sub(zh) as i32) as u32;
        let crop = after.crop(left, top, zw, zh).upscale_bilinear(4);
        after.draw_rect(
            left as i32,
            top as i32,
            (left + zw) as i32,
            (top + zh) as i32,
            [255, 0, 0, 255],
            3,
        );
        Some(crop.encode_png())
    } else {
        None
    };

    Ok(AnnotatedStepImages {
        marked_before: before.encode_png(),
        marked_after: after.encode_png(),
        zoomed_after: zoomed,
    })
}

pub struct BehaviorNarrator;

impl BehaviorNarrator {
    pub async fn judge_step(
        screenshot_num: usize,
        before_png: &[u8],
        after_png: &[u8],
        cmd: &GroundedCommand,
        provider: &dyn ProviderAdapter,
        model: &str,
        cancel: CancellationToken,
    ) -> Result<FactCaption, String> {
        match cmd {
            GroundedCommand::Done => {
                return Ok(FactCaption {
                    step: screenshot_num,
                    fact_thoughts: "The agent has indicated that it is done with the task.".into(),
                    fact_answer: "The agent has indicated that it is done with the task.".into(),
                });
            }
            GroundedCommand::Fail => {
                return Ok(FactCaption {
                    step: screenshot_num,
                    fact_thoughts:
                        "The agent has indicated that it is impossible to proceed further.".into(),
                    fact_answer:
                        "The agent has indicated that it is impossible to proceed further.".into(),
                });
            }
            _ => {}
        }

        let AnnotatedStepImages {
            marked_before,
            marked_after,
            zoomed_after,
        } = annotate_before_and_zoom_after(before_png, after_png, cmd)?;
        let mut images = vec![
            ProviderImageInput {
                media_type: "image/png".into(),
                base64_data: base64::engine::general_purpose::STANDARD.encode(&marked_before),
                detail: Some("high".into()),
            },
            ProviderImageInput {
                media_type: "image/png".into(),
                base64_data: base64::engine::general_purpose::STANDARD.encode(&marked_after),
                detail: Some("high".into()),
            },
        ];
        if let Some(z) = zoomed_after {
            images.push(ProviderImageInput {
                media_type: "image/png".into(),
                base64_data: base64::engine::general_purpose::STANDARD.encode(&z),
                detail: Some("high".into()),
            });
        }

        let checkers: Vec<FormatChecker> = vec![Box::new(|r| {
            let s = r.to_string();
            Box::pin(async move { evidence_answer_tag_check(&s).map_err(str::to_string) })
        })];

        let response = call_llm_formatted(
            provider,
            model,
            vec![
                ProviderMessage::System {
                    content: BEHAVIOR_NARRATOR_SYSTEM_PROMPT.into(),
                },
                ProviderMessage::UserMultimodal {
                    content: format!(
                        "BEFORE screenshot, executed Agent Action: {}, AFTER screenshot (and ZOOMED AFTER if mouse action).",
                        cmd.summary()
                    ),
                    images,
                    put_text_last: false,
                },
            ],
            &checkers,
            Reasoning::Default,
            cancel,
        )
        .await
        .map_err(|e| format!("BehaviorNarrator failed: {e}"))?;

        let (ans, thoughts) = split_thinking_response(&response);
        Ok(FactCaption {
            step: screenshot_num,
            fact_thoughts: thoughts,
            fact_answer: format!("Fact Caption from Screenshot {screenshot_num}: {ans}"),
        })
    }
}

/// Validates and parses a `ComparativeJudge` response strictly.
/// Requires `<evidence>` (or `<summary>`/`<thoughts>`) + `<answer>` tags and an integer index
/// within `1..=trajectory_count`, returning `(0_based_index, raw_answer, evidence)`.
pub fn parse_comparative_judge_response(
    response: &str,
    trajectory_count: usize,
) -> Result<(usize, String, String), String> {
    if trajectory_count == 0 {
        return Err("No trajectories to compare".into());
    }
    evidence_answer_tag_check(response)
        .map_err(|e| format!("Invalid ComparativeJudge output: {e}"))?;
    integer_answer_check(response).map_err(|e| format!("Invalid ComparativeJudge output: {e}"))?;
    let (answer, evidence) = split_thinking_response(response);
    let idx = answer.trim().parse::<usize>().map_err(|_| {
        format!(
            "Invalid ComparativeJudge integer index: `{}`",
            answer.trim()
        )
    })?;
    if idx < 1 || idx > trajectory_count {
        return Err(format!(
            "ComparativeJudge selected out-of-range trajectory index {idx} (expected 1..={trajectory_count})"
        ));
    }
    Ok((idx - 1, answer, evidence))
}

pub struct ComparativeJudge;

impl ComparativeJudge {
    pub async fn select_best_trajectory(
        task_description: &str,
        trajectories: &[TrajectorySummary],
        provider: &dyn ProviderAdapter,
        model: &str,
        cancel: CancellationToken,
    ) -> Result<(Option<usize>, String, String), String> {
        if trajectories.is_empty() {
            return Err("No trajectories to compare".into());
        }
        let sys = VLM_EVALUATOR_PROMPT_COMPARATIVE_BASELINE
            .replace("<TASK_DESCRIPTION_INPUT>", task_description)
            .replace("<NUMBER OF TRAJECTORIES>", &trajectories.len().to_string());
        let mut msgs = vec![ProviderMessage::System { content: sys }];

        for (i, traj) in trajectories.iter().enumerate() {
            let imgs = vec![
                ProviderImageInput {
                    media_type: "image/png".into(),
                    base64_data: base64::engine::general_purpose::STANDARD
                        .encode(&traj.initial_screenshot_png),
                    detail: Some("high".into()),
                },
                ProviderImageInput {
                    media_type: "image/png".into(),
                    base64_data: base64::engine::general_purpose::STANDARD
                        .encode(&traj.final_screenshot_png),
                    detail: Some("high".into()),
                },
            ];
            msgs.push(ProviderMessage::UserMultimodal {
                content: format!(
                    "Trajectory {} ({}) initial & final screenshots.\nFact captions:\n{}",
                    i + 1,
                    traj.label,
                    traj.fact_captions.join("\n")
                ),
                images: imgs,
                put_text_last: false,
            });
        }

        let max_idx = trajectories.len();
        let checkers: Vec<FormatChecker> = vec![
            Box::new(|r| {
                let s = r.to_string();
                Box::pin(async move { evidence_answer_tag_check(&s).map_err(str::to_string) })
            }),
            Box::new(move |r| {
                let s = r.to_string();
                Box::pin(async move {
                    integer_answer_check(&s).map_err(str::to_string)?;
                    let (ans, _) = split_thinking_response(&s);
                    let idx = ans
                        .trim()
                        .parse::<usize>()
                        .map_err(|_| "Answer must be a valid integer index.".to_string())?;
                    if idx < 1 || idx > max_idx {
                        return Err(format!(
                            "Selected index {idx} is out of range (expected 1..={max_idx})."
                        ));
                    }
                    Ok(())
                })
            }),
        ];

        let response =
            call_llm_formatted(provider, model, msgs, &checkers, Reasoning::Default, cancel)
                .await
                .map_err(|e| format!("ComparativeJudge failed: {e}"))?;
        let (chosen, answer, evidence) =
            parse_comparative_judge_response(&response, trajectories.len())?;
        Ok((Some(chosen), answer, evidence))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use async_trait::async_trait;
    use soteria_providers::{ProviderChatRequest, ProviderError, ProviderKind, StreamChunk};
    use tokio::sync::mpsc;

    struct StaticReplyProvider(String);

    #[async_trait]
    impl ProviderAdapter for StaticReplyProvider {
        fn kind(&self) -> ProviderKind {
            ProviderKind::OpenAiCompatible
        }
        fn model(&self) -> &str {
            "judge-mock"
        }
        async fn stream_chat(
            &self,
            _req: ProviderChatRequest,
            tx: mpsc::Sender<StreamChunk>,
            _cancel: CancellationToken,
        ) -> Result<(), ProviderError> {
            let _ = tx.send(StreamChunk::TextDelta(self.0.clone())).await;
            let _ = tx
                .send(StreamChunk::Done {
                    finish_reason: "stop".into(),
                })
                .await;
            Ok(())
        }
    }

    #[test]
    fn comparative_judge_parser_validates_tags_type_and_bounds() {
        let valid =
            "<evidence>Trajectory 2 completed search cleanly.</evidence>\n<answer>2</answer>";
        assert_eq!(
            parse_comparative_judge_response(valid, 3).unwrap(),
            (
                1,
                "2".into(),
                "Trajectory 2 completed search cleanly.".into()
            )
        );
        let legacy = "<thoughts>Checked both outcomes.</thoughts>\n<answer>1</answer>";
        assert_eq!(parse_comparative_judge_response(legacy, 2).unwrap().0, 0);
        assert!(parse_comparative_judge_response("2", 3).is_err());
        assert!(parse_comparative_judge_response("<answer>2</answer>", 3).is_err());
        assert!(parse_comparative_judge_response("<evidence>ok</evidence>", 3).is_err());
        assert!(
            parse_comparative_judge_response("<evidence>ok</evidence><answer>two</answer>", 3)
                .is_err()
        );
        assert!(
            parse_comparative_judge_response("<evidence>ok</evidence><answer>0</answer>", 3)
                .is_err()
        );
        assert!(
            parse_comparative_judge_response("<evidence>ok</evidence><answer>4</answer>", 3)
                .is_err()
        );
        assert!(
            parse_comparative_judge_response("<evidence>ok</evidence><answer>1</answer>", 0)
                .is_err()
        );
    }

    #[tokio::test]
    async fn comparative_judge_rejects_malformed_and_out_of_range_model_output() {
        let trajs = vec![
            TrajectorySummary {
                label: "A".into(),
                initial_screenshot_png: vec![],
                final_screenshot_png: vec![],
                fact_captions: vec!["a".into()],
            },
            TrajectorySummary {
                label: "B".into(),
                initial_screenshot_png: vec![],
                final_screenshot_png: vec![],
                fact_captions: vec!["b".into()],
            },
        ];

        let bad_tag = StaticReplyProvider("just pick 1".into());
        assert!(
            ComparativeJudge::select_best_trajectory(
                "task",
                &trajs,
                &bad_tag,
                "judge-mock",
                CancellationToken::new()
            )
            .await
            .is_err()
        );

        let out_of_range =
            StaticReplyProvider("<evidence>Pick third</evidence><answer>3</answer>".into());
        assert!(
            ComparativeJudge::select_best_trajectory(
                "task",
                &trajs,
                &out_of_range,
                "judge-mock",
                CancellationToken::new()
            )
            .await
            .is_err()
        );

        let ok = StaticReplyProvider("<evidence>B succeeded</evidence><answer>2</answer>".into());
        let (chosen, ans, ev) = ComparativeJudge::select_best_trajectory(
            "task",
            &trajs,
            &ok,
            "judge-mock",
            CancellationToken::new(),
        )
        .await
        .unwrap();
        assert_eq!(chosen, Some(1));
        assert_eq!(ans, "2");
        assert_eq!(ev, "B succeeded");
    }
}
