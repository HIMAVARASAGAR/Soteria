//! Behavior Best-of-N (bBoN): Visual action marker overlay + zoomed after-crop BehaviorNarrator
//! and ComparativeJudge derived from `gui_agents/s3/bbon/{behavior_narrator.py, comparative_judge.py}`.

use crate::aci::GroundedCommand;
use crate::desktop_env::RgbaCanvas;
use crate::formatters::{
    FormatChecker, call_llm_formatted, split_thinking_response, thoughts_answer_tag_check,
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
            Box::pin(async move { thoughts_answer_tag_check(&s).map_err(str::to_string) })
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

        let response = call_llm_formatted(provider, model, msgs, &[], Reasoning::Default, cancel)
            .await
            .map_err(|e| format!("ComparativeJudge failed: {e}"))?;
        let (answer, thoughts) = split_thinking_response(&response);
        let chosen = answer
            .trim()
            .parse::<usize>()
            .ok()
            .filter(|&idx| idx >= 1 && idx <= trajectories.len())
            .map(|idx| idx - 1);
        Ok((chosen, answer, thoughts))
    }
}
