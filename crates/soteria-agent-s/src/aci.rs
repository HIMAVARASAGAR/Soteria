//! Soteria streams OCR asynchronously during observation and cancels the sandboxed helper on drop.
//! Typed Agent-Computer Interface (ACI) primitives & safe AST action parser
//! derived from `gui_agents/s3/agents/grounding.py` (with Python `eval`/`exec` removed).

use crate::desktop_env::Observation;
use crate::formatters::call_llm_once;
use crate::memory::PHRASE_TO_WORD_COORDS_PROMPT;
use base64::Engine as _;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use soteria_providers::{
    ProviderAdapter, ProviderError, ProviderImageInput, ProviderMessage, Reasoning,
    ReasoningCapability, ReasoningWireOverride,
};
use std::collections::{BTreeMap, HashMap};
use std::io::Write;
use std::process::Stdio;
use std::sync::LazyLock;
use tokio_util::sync::CancellationToken;

static DIGIT_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\d+(?:\.\d+)?").unwrap());
static POINT_TAG_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)<point[^>]*>\s*(\d+(?:\.\d+)?)\s*[,\s]\s*(\d+(?:\.\d+)?)\s*</point>").unwrap()
});

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MouseButton {
    Left,
    Middle,
    Right,
}

impl MouseButton {
    fn from_str(s: &str) -> Result<Self, String> {
        match s.trim().to_ascii_lowercase().as_str() {
            "left" | "" => Ok(Self::Left),
            "middle" => Ok(Self::Middle),
            "right" => Ok(Self::Right),
            other => Err(format!("Invalid mouse button `{other}`")),
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Middle => "middle",
            Self::Right => "right",
        }
    }
}

/// Strictly typed AST of `OSWorldACI` `@agent_action` calls (zero Python `eval`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum AciAction {
    Click {
        element_description: String,
        num_clicks: u32,
        button_type: MouseButton,
        hold_keys: Vec<String>,
    },
    SwitchApplications {
        app_code: String,
    },
    Open {
        app_or_filename: String,
    },
    Type {
        element_description: Option<String>,
        text: String,
        overwrite: bool,
        enter: bool,
    },
    SaveToKnowledge {
        text: Vec<String>,
    },
    DragAndDrop {
        starting_description: String,
        ending_description: String,
        hold_keys: Vec<String>,
    },
    HighlightTextSpan {
        starting_phrase: String,
        ending_phrase: String,
        button: MouseButton,
    },
    SetCellValues {
        cell_values: BTreeMap<String, Value>,
        app_name: String,
        sheet_name: String,
    },
    CallCodeAgent {
        task: Option<String>,
    },
    Scroll {
        element_description: String,
        clicks: i32,
        shift: bool,
    },
    Hotkey {
        keys: Vec<String>,
    },
    HoldAndPress {
        hold_keys: Vec<String>,
        press_keys: Vec<String>,
    },
    Wait {
        seconds: f64,
    },
    ReadPage {
        max_chars: usize,
    },
    Done,
    Fail,
}

/// Grounded screen-coordinate action ready for policy check & execution.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum GroundedCommand {
    Click {
        x: i32,
        y: i32,
        num_clicks: u32,
        button: MouseButton,
        hold_keys: Vec<String>,
    },
    Type {
        click_xy: Option<(i32, i32)>,
        text: String,
        overwrite: bool,
        enter: bool,
    },
    DragAndDrop {
        x1: i32,
        y1: i32,
        x2: i32,
        y2: i32,
        hold_keys: Vec<String>,
    },
    Scroll {
        x: i32,
        y: i32,
        clicks: i32,
        horizontal: bool,
    },
    Hotkey {
        keys: Vec<String>,
    },
    HoldAndPress {
        hold_keys: Vec<String>,
        press_keys: Vec<String>,
    },
    SwitchApp {
        app_code: String,
    },
    Open {
        target: String,
    },
    SetCellValues {
        cell_values: BTreeMap<String, Value>,
        app_name: String,
        sheet_name: String,
    },
    SaveNote {
        notes: Vec<String>,
    },
    CallCodeAgent {
        task: Option<String>,
    },
    Wait {
        seconds: f64,
    },
    ReadPage {
        max_chars: usize,
    },
    Done,
    Fail,
}

impl GroundedCommand {
    pub fn is_read_only(&self) -> bool {
        matches!(
            self,
            Self::Wait { .. }
                | Self::ReadPage { .. }
                | Self::SaveNote { .. }
                | Self::Done
                | Self::Fail
        )
    }

    pub fn summary(&self) -> String {
        match self {
            Self::Click {
                x,
                y,
                num_clicks,
                button,
                ..
            } => {
                format!("Click ({x}, {y}) {} x{num_clicks}", button.as_str())
            }
            Self::Type {
                click_xy,
                text,
                overwrite,
                enter,
            } => {
                format!(
                    "Type {} chars{} (overwrite={overwrite}, enter={enter})",
                    text.chars().count(),
                    click_xy
                        .map(|(x, y)| format!(" at ({x},{y})"))
                        .unwrap_or_default()
                )
            }
            Self::DragAndDrop { x1, y1, x2, y2, .. } => {
                format!("Drag ({x1},{y1}) -> ({x2},{y2})")
            }
            Self::Scroll {
                x,
                y,
                clicks,
                horizontal,
            } => {
                format!(
                    "Scroll clicks={clicks} {} at ({x},{y})",
                    if *horizontal { "H" } else { "V" }
                )
            }
            Self::Hotkey { keys } => format!("Hotkey [{}]", keys.join("+")),
            Self::HoldAndPress {
                hold_keys,
                press_keys,
            } => {
                format!(
                    "Hold [{}] + press [{}]",
                    hold_keys.join("+"),
                    press_keys.join(",")
                )
            }
            Self::SwitchApp { app_code } => format!("Switch app `{app_code}`"),
            Self::Open { target } => format!("Open `{target}`"),
            Self::SetCellValues {
                app_name,
                sheet_name,
                cell_values,
            } => {
                format!(
                    "Set {} cell(s) in {app_name}:{sheet_name}",
                    cell_values.len()
                )
            }
            Self::SaveNote { notes } => format!("Save {} note(s) to knowledge buffer", notes.len()),
            Self::CallCodeAgent { task } => {
                format!("Run CodeAgent ({})", task.as_deref().unwrap_or("full task"))
            }
            Self::Wait { seconds } => format!("Wait {seconds:.2}s"),
            Self::ReadPage { .. } => "Read accessible page text".into(),
            Self::Done => "Mark task DONE".into(),
            Self::Fail => "Mark task FAIL".into(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CoordinateConvention {
    #[default]
    Auto,
    Normalized1000,
    ImagePixels,
    LogicalPixels,
    UnitFloat,
}

#[derive(Debug, Clone)]
pub struct GroundingConfig {
    pub width: u32,
    pub height: u32,
    pub model: String,
    pub convention: CoordinateConvention,
}

#[derive(Debug, Clone, Default)]
pub struct GroundingTelemetry {
    pub latency_ms: u64,
    pub payload_bytes: usize,
    pub retries: usize,
    pub usage: Option<soteria_providers::TokenUsage>,
}

#[derive(Debug, Clone)]
pub struct OcrElement {
    pub id: usize,
    pub text: String,
    pub left: i32,
    pub top: i32,
    pub width: i32,
    pub height: i32,
}

pub fn resize_coordinates(
    coords: [i32; 2],
    screen_w: u32,
    screen_h: u32,
    grounding_w: u32,
    grounding_h: u32,
) -> (i32, i32) {
    let gw = grounding_w.max(1) as f64;
    let gh = grounding_h.max(1) as f64;
    let x = ((coords[0] as f64) * (screen_w as f64) / gw).round() as i32;
    let y = ((coords[1] as f64) * (screen_h as f64) / gh).round() as i32;
    (x.max(0), y.max(0))
}

fn is_normalized_1000_model(model: &str) -> bool {
    let lower = model.to_ascii_lowercase();
    lower.contains("ui-tars")
        || lower.contains("qwen2.5-vl")
        || lower.contains("qwen-vl")
        || lower.contains("nemotron")
        || lower.contains("gemma-3")
        || lower.contains("minimax")
        || lower.contains("os-atlas")
        || lower.contains("aguvis")
        || lower.contains("seeclick")
}

pub fn extract_grounding_coords(
    resp: &str,
    screen_w: u32,
    screen_h: u32,
    grounding_w: u32,
    grounding_h: u32,
) -> Result<(i32, i32), String> {
    extract_grounding_coords_with_convention(
        resp,
        screen_w,
        screen_h,
        grounding_w,
        grounding_h,
        "",
        CoordinateConvention::Auto,
    )
}

pub fn extract_grounding_coords_with_convention(
    resp: &str,
    screen_w: u32,
    screen_h: u32,
    grounding_w: u32,
    grounding_h: u32,
    model: &str,
    convention: CoordinateConvention,
) -> Result<(i32, i32), String> {
    let pair: Option<(f64, f64)> = if let Some(cap) = POINT_TAG_RE.captures(resp) {
        let a = cap[1].parse::<f64>().ok();
        let b = cap[2].parse::<f64>().ok();
        a.zip(b)
    } else {
        let nums: Vec<f64> = DIGIT_RE
            .find_iter(resp)
            .filter_map(|m| m.as_str().parse::<f64>().ok())
            .collect();
        if nums.len() >= 2 {
            Some((nums[0], nums[1]))
        } else {
            None
        }
    };
    let Some((x_val, y_val)) = pair else {
        return Err(format!(
            "Grounding model returned non-coordinate response: `{}`",
            resp.trim()
        ));
    };
    if convention == CoordinateConvention::UnitFloat
        || (x_val <= 1.0 && y_val <= 1.0 && (resp.contains('.') || (x_val < 1.0 && y_val < 1.0)))
    {
        return Ok((
            (x_val * (screen_w as f64))
                .round()
                .clamp(0.0, screen_w.saturating_sub(1) as f64) as i32,
            (y_val * (screen_h as f64))
                .round()
                .clamp(0.0, screen_h.saturating_sub(1) as f64) as i32,
        ));
    }

    let use_norm_1000 = match convention {
        CoordinateConvention::Normalized1000 => x_val <= 1000.0 && y_val <= 1000.0,
        CoordinateConvention::ImagePixels | CoordinateConvention::LogicalPixels => false,
        CoordinateConvention::UnitFloat => false,
        CoordinateConvention::Auto => {
            x_val <= 1000.0
                && y_val <= 1000.0
                && (resp.contains("<point>")
                    || resp.contains("<|box_start|>")
                    || (grounding_w == 1000 && grounding_h == 1000)
                    || is_normalized_1000_model(model))
        }
    };

    let (gw, gh) = if use_norm_1000 {
        (1000, 1000)
    } else {
        (
            if grounding_w == 0 {
                screen_w
            } else {
                grounding_w
            },
            if grounding_h == 0 {
                screen_h
            } else {
                grounding_h
            },
        )
    };
    let (tx, ty) = resize_coordinates(
        [x_val.round() as i32, y_val.round() as i32],
        screen_w,
        screen_h,
        gw,
        gh,
    );
    Ok((
        tx.clamp(0, screen_w.saturating_sub(1) as i32),
        ty.clamp(0, screen_h.saturating_sub(1) as i32),
    ))
}

fn disable_thinking_for_grounding(provider: &dyn ProviderAdapter, model: &str) -> Reasoning {
    let cap = ReasoningCapability::for_model_resolved(
        provider.kind(),
        provider.endpoint(),
        model,
        ReasoningWireOverride::Auto,
    );
    cap.parse("none")
        .or_else(|_| cap.parse("off"))
        .unwrap_or(Reasoning::Default)
}

/// Calls grounding VLM (`Query:{ref_expr}\nOutput only the coordinate of one point in your response.`)
/// and extracts the `[x, y]` coordinate pair (`grounding.py:generate_coords`), supporting `<point>`,
/// normalized `[0..1]`, `[0..1000]`, and integer pixel coordinates. Propagates cancellation cleanly.
pub async fn ground_element_coords(
    grounding_provider: &dyn ProviderAdapter,
    grounding_cfg: &GroundingConfig,
    ref_expr: &str,
    obs: &Observation,
    cancel: CancellationToken,
) -> Result<(i32, i32), String> {
    let (coords, _) = ground_element_coords_with_telemetry(
        grounding_provider,
        grounding_cfg,
        ref_expr,
        obs,
        cancel,
    )
    .await?;
    Ok(coords)
}

pub async fn ground_element_coords_with_telemetry(
    grounding_provider: &dyn ProviderAdapter,
    grounding_cfg: &GroundingConfig,
    ref_expr: &str,
    obs: &Observation,
    cancel: CancellationToken,
) -> Result<((i32, i32), GroundingTelemetry), String> {
    if cancel.is_cancelled() {
        return Err("Request cancelled".into());
    }
    let b64 = base64::engine::general_purpose::STANDARD.encode(&obs.screenshot_png);
    let (gw, gh) = match grounding_cfg.convention {
        CoordinateConvention::Normalized1000 => (1000, 1000),
        CoordinateConvention::Auto if is_normalized_1000_model(&grounding_cfg.model) => {
            (1000, 1000)
        }
        _ => (
            if grounding_cfg.width == 0 {
                obs.width
            } else {
                grounding_cfg.width
            },
            if grounding_cfg.height == 0 {
                obs.height
            } else {
                grounding_cfg.height
            },
        ),
    };
    let reasoning = disable_thinking_for_grounding(grounding_provider, &grounding_cfg.model);
    let base_prompt = if gw == 1000 && gh == 1000 {
        format!(
            "Query:{ref_expr}\nOutput ONLY two integers `x, y` in normalized 0..1000 coordinates (0,0 is top-left; 1000,1000 is bottom-right) for one point in your response.\n"
        )
    } else {
        format!(
            "Query:{ref_expr}\nScreenshot resolution: {gw}x{gh}. Output ONLY two integers `x, y` in pixels (0..{gw}, 0..{gh}) for one point in your response.\n"
        )
    };
    let img = ProviderImageInput {
        media_type: "image/png".into(),
        base64_data: b64,
        detail: Some("high".into()),
    };
    let msg = ProviderMessage::UserMultimodal {
        content: base_prompt,
        images: vec![img.clone()],
        put_text_last: true,
    };
    let out1 = crate::formatters::call_llm_once_with_outcome(
        grounding_provider,
        &grounding_cfg.model,
        vec![msg],
        Some(512),
        reasoning,
        cancel.clone(),
    )
    .await
    .map_err(|e| match e {
        ProviderError::Cancelled => "Request cancelled".to_string(),
        other => format!("Grounding model failed: {other}"),
    })?;

    let mut telemetry = GroundingTelemetry {
        latency_ms: out1.latency_ms,
        payload_bytes: out1.payload_bytes,
        retries: 0,
        usage: out1.usage.clone(),
    };

    if let Ok(coords) = extract_grounding_coords_with_convention(
        &out1.text,
        obs.width,
        obs.height,
        gw,
        gh,
        &grounding_cfg.model,
        grounding_cfg.convention,
    ) {
        return Ok((coords, telemetry));
    }

    if cancel.is_cancelled() {
        return Err("Request cancelled".into());
    }

    // Retry once cleanly with explicit repair prompt & larger token budget if empty/truncated.
    telemetry.retries += 1;
    let retry_msg = ProviderMessage::UserMultimodal {
        content: format!(
            "Your previous coordinate response was incomplete (`{}`). Reply ONLY with two integers `x, y` within 0..{gw} and 0..{gh} locating: {ref_expr}",
            out1.text.trim()
        ),
        images: vec![img],
        put_text_last: true,
    };
    let out2 = crate::formatters::call_llm_once_with_outcome(
        grounding_provider,
        &grounding_cfg.model,
        vec![retry_msg],
        Some(1024),
        reasoning,
        cancel,
    )
    .await
    .map_err(|e| match e {
        ProviderError::Cancelled => "Request cancelled".to_string(),
        other => format!("Grounding retry failed: {other}"),
    })?;

    telemetry.latency_ms += out2.latency_ms;
    telemetry.payload_bytes += out2.payload_bytes;
    if let Some(u2) = out2.usage {
        let u = telemetry.usage.get_or_insert_with(Default::default);
        u.input_tokens += u2.input_tokens;
        u.output_tokens += u2.output_tokens;
    }

    if let Ok(coords) = extract_grounding_coords_with_convention(
        &out2.text,
        obs.width,
        obs.height,
        gw,
        gh,
        &grounding_cfg.model,
        grounding_cfg.convention,
    ) {
        return Ok((coords, telemetry));
    }

    // Last resort: check trailing coordinate pair in reasoning stream if text stayed empty.
    for candidate_think in [&out2.thinking, &out1.thinking] {
        if let Some(tail) = candidate_think.lines().rev().find(|l| {
            DIGIT_RE.find_iter(l).count() >= 2
                && (l.contains(',') || l.contains('(') || l.contains("point"))
        }) && let Ok(coords) = extract_grounding_coords_with_convention(
            tail,
            obs.width,
            obs.height,
            gw,
            gh,
            &grounding_cfg.model,
            grounding_cfg.convention,
        ) {
            return Ok((coords, telemetry));
        }
    }

    extract_grounding_coords_with_convention(
        &out2.text,
        obs.width,
        obs.height,
        gw,
        gh,
        &grounding_cfg.model,
        grounding_cfg.convention,
    )
    .map(|c| (c, telemetry))
}

fn ocr_command() -> Result<std::process::Command, String> {
    // Stream image data directly into the read-only OCR helper. It needs system
    // libraries and language data, but no access to the observed workspace.
    let system_bin = std::path::Path::new("/usr/bin");
    let mut cmd = soteria_security::sandbox::sandboxed_command_std(
        system_bin,
        "tesseract",
        &["stdin", "stdout", "tsv"],
        soteria_security::sandbox::WorkspaceAccess::ReadOnly,
    )
    .map_err(|e| format!("OCR sandbox unavailable: {e}"))?;
    cmd.env_clear()
        .envs(soteria_security::child_env::child_environment())
        .current_dir(system_bin)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    Ok(cmd)
}

// Drain stdout and stderr while feeding the screenshot. Closing the input pipe
// signals EOF, and abandoning the observation also stops its OCR subprocess.
pub(crate) async fn read_ocr(png_bytes: &[u8]) -> Result<(String, Vec<OcrElement>), String> {
    use tokio::io::AsyncWriteExt;
    let mut child = tokio::process::Command::from(ocr_command()?)
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| format!("tesseract unavailable: {e}"))?;
    let mut stdin = child.stdin.take().expect("piped OCR stdin");
    let (sent, output) = tokio::join!(
        async move { stdin.write_all(png_bytes).await },
        child.wait_with_output()
    );
    let output = output.map_err(|e| format!("OCR helper failed: {e}"))?;
    if output.status.success() {
        sent.map_err(|e| format!("Incomplete OCR input: {e}"))?;
    }
    parse_ocr(output)
}

/// Runs `tesseract` TSV OCR when installed (`grounding.py:get_ocr_elements`).
pub fn extract_ocr_elements_with_tesseract(
    png_bytes: &[u8],
) -> Result<(String, Vec<OcrElement>), String> {
    let mut child = ocr_command()?
        .spawn()
        .map_err(|e| format!("tesseract unavailable: {e}"))?;
    let mut stdin = child.stdin.take().expect("piped OCR stdin");
    let output = std::thread::scope(|scope| {
        scope.spawn(move || {
            let _ = stdin.write_all(png_bytes);
        });
        child.wait_with_output()
    })
    .map_err(|e| format!("OCR helper failed: {e}"))?;
    parse_ocr(output)
}

fn parse_ocr(output: std::process::Output) -> Result<(String, Vec<OcrElement>), String> {
    if !output.status.success() {
        return Err(format!(
            "tesseract failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    let tsv = String::from_utf8_lossy(&output.stdout);
    let mut table = String::from("Text Table:\nWord id\tText\n");
    let mut elements = Vec::new();
    for (idx, line) in tsv.lines().enumerate() {
        if idx == 0 {
            continue;
        }
        let cols: Vec<&str> = line.split('\t').collect();
        if cols.len() < 12 {
            continue;
        }
        let text = cols[11].trim();
        if text.is_empty() {
            continue;
        }
        let left = cols[6].parse::<i32>().unwrap_or(0);
        let top = cols[7].parse::<i32>().unwrap_or(0);
        let width = cols[8].parse::<i32>().unwrap_or(0);
        let height = cols[9].parse::<i32>().unwrap_or(0);
        let id = elements.len();
        table.push_str(&format!("{id}\t{text}\n"));
        elements.push(OcrElement {
            id,
            text: text.to_string(),
            left,
            top,
            width,
            height,
        });
    }
    Ok((table, elements))
}

/// Parses an OCR word ID strictly from `PHRASE_TO_WORD_COORDS_PROMPT` output,
/// rejecting `NONE`, non-numeric responses, and out-of-range indices.
pub fn parse_ocr_word_id(resp: &str, phrase: &str, element_count: usize) -> Result<usize, String> {
    let trimmed = resp.trim();
    if trimmed.is_empty()
        || trimmed.eq_ignore_ascii_case("none")
        || trimmed.to_ascii_uppercase().starts_with("NONE")
    {
        return Err(format!(
            "No reliable OCR word match found for phrase: {phrase}"
        ));
    }
    let word_id = DIGIT_RE
        .find_iter(trimmed)
        .filter_map(|m| m.as_str().parse::<usize>().ok())
        .last()
        .ok_or_else(|| format!("Model returned no valid OCR word ID for phrase: {phrase}"))?;
    if word_id >= element_count {
        return Err(format!(
            "OCR word_id {word_id} out of range ({element_count} elements)"
        ));
    }
    Ok(word_id)
}

pub async fn ground_text_span_coords(
    gen_provider: &dyn ProviderAdapter,
    gen_model: &str,
    phrase: &str,
    obs: &Observation,
    alignment: &str,
    cancel: CancellationToken,
) -> Result<(i32, i32), String> {
    let (ocr_table, elements) = read_ocr(&obs.screenshot_png).await?;
    if elements.is_empty() {
        return Err("OCR returned no text elements on screen.".into());
    }
    let align_prompt = match alignment {
        "start" => "**Important**: Output the word id of the FIRST word in the provided phrase.\n",
        "end" => "**Important**: Output the word id of the LAST word in the provided phrase.\n",
        _ => "",
    };
    let b64 = base64::engine::general_purpose::STANDARD.encode(&obs.screenshot_png);
    let resp = call_llm_once(
        gen_provider,
        gen_model,
        vec![
            ProviderMessage::System {
                content: PHRASE_TO_WORD_COORDS_PROMPT.into(),
            },
            ProviderMessage::UserMultimodal {
                content: format!("{align_prompt}Phrase: {phrase}\n{ocr_table}"),
                images: vec![ProviderImageInput {
                    media_type: "image/png".into(),
                    base64_data: b64,
                    detail: Some("high".into()),
                }],
                put_text_last: false,
            },
        ],
        Some(512),
        disable_thinking_for_grounding(gen_provider, gen_model),
        cancel,
    )
    .await
    .map_err(|e| format!("Text span grounding failed: {e}"))?;

    let word_id = parse_ocr_word_id(&resp, phrase, elements.len())?;
    let elem = elements.get(word_id).ok_or_else(|| {
        format!(
            "OCR word_id {word_id} out of range ({} elements)",
            elements.len()
        )
    })?;
    Ok(match alignment {
        "start" => (elem.left, elem.top + (elem.height / 2)),
        "end" => (elem.left + elem.width, elem.top + (elem.height / 2)),
        _ => (elem.left + (elem.width / 2), elem.top + (elem.height / 2)),
    })
}

/// Resolves an `AciAction` into a `GroundedCommand`, invoking grounding or OCR only when needed.
pub async fn resolve_grounded_command(
    action: &AciAction,
    gen_provider: &dyn ProviderAdapter,
    gen_model: &str,
    grounding_provider: &dyn ProviderAdapter,
    grounding_cfg: &GroundingConfig,
    obs: &Observation,
    cancel: CancellationToken,
) -> Result<GroundedCommand, String> {
    let (cmd, _) = resolve_grounded_command_with_telemetry(
        action,
        gen_provider,
        gen_model,
        grounding_provider,
        grounding_cfg,
        obs,
        cancel,
    )
    .await?;
    Ok(cmd)
}

pub async fn resolve_grounded_command_with_telemetry(
    action: &AciAction,
    gen_provider: &dyn ProviderAdapter,
    gen_model: &str,
    grounding_provider: &dyn ProviderAdapter,
    grounding_cfg: &GroundingConfig,
    obs: &Observation,
    cancel: CancellationToken,
) -> Result<(GroundedCommand, GroundingTelemetry), String> {
    let mut tel = GroundingTelemetry::default();
    let merge = |dst: &mut GroundingTelemetry, src: GroundingTelemetry| {
        dst.latency_ms += src.latency_ms;
        dst.payload_bytes += src.payload_bytes;
        dst.retries += src.retries;
        if let Some(su) = src.usage {
            let u = dst.usage.get_or_insert_with(Default::default);
            u.input_tokens += su.input_tokens;
            u.output_tokens += su.output_tokens;
        }
    };
    let cmd = match action {
        AciAction::Click {
            element_description,
            num_clicks,
            button_type,
            hold_keys,
        } => {
            let ((x, y), t) = ground_element_coords_with_telemetry(
                grounding_provider,
                grounding_cfg,
                element_description,
                obs,
                cancel,
            )
            .await?;
            merge(&mut tel, t);
            GroundedCommand::Click {
                x,
                y,
                num_clicks: *num_clicks,
                button: button_type.clone(),
                hold_keys: hold_keys.clone(),
            }
        }
        AciAction::Type {
            element_description,
            text,
            overwrite,
            enter,
        } => {
            let click_xy = match element_description {
                Some(desc) => {
                    let (xy, t) = ground_element_coords_with_telemetry(
                        grounding_provider,
                        grounding_cfg,
                        desc,
                        obs,
                        cancel,
                    )
                    .await?;
                    merge(&mut tel, t);
                    Some(xy)
                }
                None => None,
            };
            GroundedCommand::Type {
                click_xy,
                text: text.clone(),
                overwrite: *overwrite,
                enter: *enter,
            }
        }
        AciAction::DragAndDrop {
            starting_description,
            ending_description,
            hold_keys,
        } => {
            let ((x1, y1), t1) = ground_element_coords_with_telemetry(
                grounding_provider,
                grounding_cfg,
                starting_description,
                obs,
                cancel.clone(),
            )
            .await?;
            merge(&mut tel, t1);
            let ((x2, y2), t2) = ground_element_coords_with_telemetry(
                grounding_provider,
                grounding_cfg,
                ending_description,
                obs,
                cancel,
            )
            .await?;
            merge(&mut tel, t2);
            GroundedCommand::DragAndDrop {
                x1,
                y1,
                x2,
                y2,
                hold_keys: hold_keys.clone(),
            }
        }
        AciAction::HighlightTextSpan {
            starting_phrase,
            ending_phrase,
            ..
        } => {
            let (x1, y1) = ground_text_span_coords(
                gen_provider,
                gen_model,
                starting_phrase,
                obs,
                "start",
                cancel.clone(),
            )
            .await?;
            let (x2, y2) =
                ground_text_span_coords(gen_provider, gen_model, ending_phrase, obs, "end", cancel)
                    .await?;
            GroundedCommand::DragAndDrop {
                x1,
                y1,
                x2,
                y2,
                hold_keys: Vec::new(),
            }
        }
        AciAction::Scroll {
            element_description,
            clicks,
            shift,
        } => {
            let ((x, y), t) = ground_element_coords_with_telemetry(
                grounding_provider,
                grounding_cfg,
                element_description,
                obs,
                cancel,
            )
            .await?;
            merge(&mut tel, t);
            GroundedCommand::Scroll {
                x,
                y,
                clicks: *clicks,
                horizontal: *shift,
            }
        }
        AciAction::Hotkey { keys } => GroundedCommand::Hotkey { keys: keys.clone() },
        AciAction::HoldAndPress {
            hold_keys,
            press_keys,
        } => GroundedCommand::HoldAndPress {
            hold_keys: hold_keys.clone(),
            press_keys: press_keys.clone(),
        },
        AciAction::SwitchApplications { app_code } => GroundedCommand::SwitchApp {
            app_code: app_code.clone(),
        },
        AciAction::Open { app_or_filename } => GroundedCommand::Open {
            target: app_or_filename.clone(),
        },
        AciAction::SetCellValues {
            cell_values,
            app_name,
            sheet_name,
        } => GroundedCommand::SetCellValues {
            cell_values: cell_values.clone(),
            app_name: app_name.clone(),
            sheet_name: sheet_name.clone(),
        },
        AciAction::SaveToKnowledge { text } => GroundedCommand::SaveNote {
            notes: text.clone(),
        },
        AciAction::CallCodeAgent { task } => GroundedCommand::CallCodeAgent { task: task.clone() },
        AciAction::Wait { seconds } => GroundedCommand::Wait { seconds: *seconds },
        AciAction::ReadPage { max_chars } => GroundedCommand::ReadPage {
            max_chars: *max_chars,
        },
        AciAction::Done => GroundedCommand::Done,
        AciAction::Fail => GroundedCommand::Fail,
    };
    Ok((cmd, tel))
}

// ─── Safe Rust AST Parser for `agent.<method>(...)` (Zero eval/exec) ───────

#[derive(Debug, Clone, PartialEq)]
enum PyExpr {
    Str(String),
    Int(i64),
    Float(f64),
    Bool(bool),
    None,
    List(Vec<PyExpr>),
    Dict(Vec<(String, PyExpr)>),
}

impl PyExpr {
    fn as_str(&self) -> Result<String, String> {
        match self {
            Self::Str(s) => Ok(s.clone()),
            _ => Err("Expected string argument".into()),
        }
    }
    fn as_opt_str(&self) -> Result<Option<String>, String> {
        match self {
            Self::None => Ok(None),
            Self::Str(s) => Ok(Some(s.clone())),
            _ => Err("Expected string or None".into()),
        }
    }
    fn as_int(&self) -> Result<i64, String> {
        match self {
            Self::Int(n) => Ok(*n),
            Self::Float(f) => Ok(*f as i64),
            _ => Err("Expected integer argument".into()),
        }
    }
    fn as_f64(&self) -> Result<f64, String> {
        match self {
            Self::Float(f) => Ok(*f),
            Self::Int(n) => Ok(*n as f64),
            _ => Err("Expected number argument".into()),
        }
    }
    fn as_bool(&self) -> Result<bool, String> {
        match self {
            Self::Bool(b) => Ok(*b),
            _ => Err("Expected boolean argument".into()),
        }
    }
    fn as_str_list(&self) -> Result<Vec<String>, String> {
        match self {
            Self::List(items) => items.iter().map(|i| i.as_str()).collect(),
            Self::Str(s) => Ok(vec![s.clone()]),
            _ => Err("Expected list[str] argument".into()),
        }
    }
    fn to_json(&self) -> Value {
        match self {
            Self::Str(s) => json!(s),
            Self::Int(n) => json!(n),
            Self::Float(f) => json!(f),
            Self::Bool(b) => json!(b),
            Self::None => Value::Null,
            Self::List(l) => Value::Array(l.iter().map(Self::to_json).collect()),
            Self::Dict(d) => {
                let mut m = serde_json::Map::new();
                for (k, v) in d {
                    m.insert(k.clone(), v.to_json());
                }
                Value::Object(m)
            }
        }
    }
}

struct Parser<'a> {
    src: &'a [u8],
    pos: usize,
}

impl<'a> Parser<'a> {
    fn new(s: &'a str) -> Self {
        Self {
            src: s.as_bytes(),
            pos: 0,
        }
    }

    fn skip_ws(&mut self) {
        while self.pos < self.src.len() && self.src[self.pos].is_ascii_whitespace() {
            self.pos += 1;
        }
    }

    fn peek(&self) -> Option<u8> {
        self.src.get(self.pos).copied()
    }

    fn starts_with(&self, prefix: &str) -> bool {
        self.src[self.pos..].starts_with(prefix.as_bytes())
    }

    fn parse_ident(&mut self) -> Result<String, String> {
        self.skip_ws();
        let start = self.pos;
        while self.pos < self.src.len()
            && (self.src[self.pos].is_ascii_alphanumeric() || self.src[self.pos] == b'_')
        {
            self.pos += 1;
        }
        if self.pos == start {
            return Err(format!("Expected identifier at offset {}", self.pos));
        }
        Ok(String::from_utf8_lossy(&self.src[start..self.pos]).to_string())
    }

    fn parse_string(&mut self) -> Result<String, String> {
        self.skip_ws();
        let quote = self.peek().ok_or("Unexpected EOF in string")?;
        if quote != b'"' && quote != b'\'' {
            return Err("Expected string literal".into());
        }
        let triple = self.src[self.pos..].starts_with(&[quote, quote, quote]);
        self.pos += if triple { 3 } else { 1 };
        let mut out = String::new();
        while self.pos < self.src.len() {
            if triple && self.src[self.pos..].starts_with(&[quote, quote, quote]) {
                self.pos += 3;
                return Ok(out);
            }
            let c = self.src[self.pos];
            if !triple && c == quote {
                self.pos += 1;
                return Ok(out);
            }
            if c == b'\\' && self.pos + 1 < self.src.len() {
                self.pos += 1;
                let esc = self.src[self.pos];
                self.pos += 1;
                match esc {
                    b'n' => out.push('\n'),
                    b't' => out.push('\t'),
                    b'r' => out.push('\r'),
                    b'\\' => out.push('\\'),
                    b'\'' => out.push('\''),
                    b'"' => out.push('"'),
                    other => {
                        out.push('\\');
                        out.push(other as char);
                    }
                }
            } else {
                // Consume valid UTF-8 char cleanly.
                let s = std::str::from_utf8(&self.src[self.pos..])
                    .map_err(|_| "Invalid UTF-8 inside string literal")?;
                let ch = s.chars().next().ok_or("EOF")?;
                out.push(ch);
                self.pos += ch.len_utf8();
            }
        }
        Err("Unterminated string literal".into())
    }

    fn parse_expr(&mut self) -> Result<PyExpr, String> {
        self.skip_ws();
        match self.peek() {
            Some(b'"') | Some(b'\'') => Ok(PyExpr::Str(self.parse_string()?)),
            Some(b'[') => {
                self.pos += 1;
                let mut items = Vec::new();
                loop {
                    self.skip_ws();
                    if self.peek() == Some(b']') {
                        self.pos += 1;
                        return Ok(PyExpr::List(items));
                    }
                    items.push(self.parse_expr()?);
                    self.skip_ws();
                    if self.peek() == Some(b',') {
                        self.pos += 1;
                    } else if self.peek() != Some(b']') {
                        return Err("Expected ',' or ']' in list".into());
                    }
                }
            }
            Some(b'{') => {
                self.pos += 1;
                let mut pairs = Vec::new();
                loop {
                    self.skip_ws();
                    if self.peek() == Some(b'}') {
                        self.pos += 1;
                        return Ok(PyExpr::Dict(pairs));
                    }
                    let k = self.parse_string()?;
                    self.skip_ws();
                    if self.peek() != Some(b':') {
                        return Err("Expected ':' in dict".into());
                    }
                    self.pos += 1;
                    let v = self.parse_expr()?;
                    pairs.push((k, v));
                    self.skip_ws();
                    if self.peek() == Some(b',') {
                        self.pos += 1;
                    } else if self.peek() != Some(b'}') {
                        return Err("Expected ',' or '}' in dict".into());
                    }
                }
            }
            Some(c) if c == b'-' || c.is_ascii_digit() => {
                let start = self.pos;
                if c == b'-' {
                    self.pos += 1;
                }
                let mut is_float = false;
                while self.pos < self.src.len()
                    && (self.src[self.pos].is_ascii_digit() || self.src[self.pos] == b'.')
                {
                    if self.src[self.pos] == b'.' {
                        is_float = true;
                    }
                    self.pos += 1;
                }
                let slice = std::str::from_utf8(&self.src[start..self.pos]).unwrap();
                if is_float {
                    Ok(PyExpr::Float(slice.parse().map_err(|_| "Bad float")?))
                } else {
                    Ok(PyExpr::Int(slice.parse().map_err(|_| "Bad int")?))
                }
            }
            _ => {
                let ident = self.parse_ident()?;
                match ident.as_str() {
                    "True" | "true" => Ok(PyExpr::Bool(true)),
                    "False" | "false" => Ok(PyExpr::Bool(false)),
                    "None" | "null" => Ok(PyExpr::None),
                    other => Err(format!("Unsupported identifier `{other}` in agent action")),
                }
            }
        }
    }

    fn parse_call(&mut self) -> Result<ParsedCall, String> {
        self.skip_ws();
        if !self.starts_with("agent.") {
            return Err("Action must start with `agent.`".into());
        }
        self.pos += 6;
        let method = self.parse_ident()?;
        self.skip_ws();
        if self.peek() != Some(b'(') {
            return Err("Expected `(` after method name".into());
        }
        self.pos += 1;
        let mut positional = Vec::new();
        let mut kwargs = HashMap::new();
        loop {
            self.skip_ws();
            if self.peek() == Some(b')') {
                self.pos += 1;
                break;
            }
            // Check keyword argument `ident = expr`
            let saved = self.pos;
            if let Ok(key) = self.parse_ident() {
                self.skip_ws();
                if self.peek() == Some(b'=') {
                    self.pos += 1;
                    let val = self.parse_expr()?;
                    kwargs.insert(key, val);
                } else {
                    self.pos = saved;
                    positional.push(self.parse_expr()?);
                }
            } else {
                self.pos = saved;
                positional.push(self.parse_expr()?);
            }
            self.skip_ws();
            if self.peek() == Some(b',') {
                self.pos += 1;
            } else if self.peek() != Some(b')') {
                return Err("Expected `,` or `)` in call arguments".into());
            }
        }
        self.skip_ws();
        while self.pos < self.src.len() && self.peek() == Some(b'#') {
            while self.pos < self.src.len() && self.src[self.pos] != b'\n' {
                self.pos += 1;
            }
            self.skip_ws();
        }
        if self.peek() == Some(b';') {
            self.pos += 1;
            self.skip_ws();
        }
        Ok(ParsedCall {
            method,
            positional,
            kwargs,
        })
    }
}

struct ParsedCall {
    method: String,
    positional: Vec<PyExpr>,
    kwargs: HashMap<String, PyExpr>,
}

fn parsed_call_to_action(call: ParsedCall, platform: &str) -> Result<AciAction, String> {
    let ParsedCall {
        method,
        positional: pos,
        kwargs: mut kw,
    } = call;

    let take = |idx: usize, key: &str, kw: &mut HashMap<String, PyExpr>| -> Option<PyExpr> {
        kw.remove(key).or_else(|| pos.get(idx).cloned())
    };

    let action = match method.as_str() {
        "click" => {
            let desc = take(0, "element_description", &mut kw)
                .ok_or("click requires element_description")?
                .as_str()?;
            let num_clicks = take(1, "num_clicks", &mut kw)
                .map(|v| v.as_int())
                .transpose()?
                .unwrap_or(1)
                .clamp(1, 5) as u32;
            let button = take(2, "button_type", &mut kw)
                .map(|v| v.as_str())
                .transpose()?
                .map(|s| MouseButton::from_str(&s))
                .transpose()?
                .unwrap_or(MouseButton::Left);
            let hold_keys = take(3, "hold_keys", &mut kw)
                .map(|v| v.as_str_list())
                .transpose()?
                .unwrap_or_default();
            AciAction::Click {
                element_description: desc,
                num_clicks,
                button_type: button,
                hold_keys,
            }
        }
        "switch_applications" => AciAction::SwitchApplications {
            app_code: take(0, "app_code", &mut kw)
                .ok_or("switch_applications requires app_code")?
                .as_str()?,
        },
        "open" => AciAction::Open {
            app_or_filename: take(0, "app_or_filename", &mut kw)
                .ok_or("open requires app_or_filename")?
                .as_str()?,
        },
        "type" => {
            let element_description = take(0, "element_description", &mut kw)
                .map(|v| v.as_opt_str())
                .transpose()?
                .flatten();
            let text = take(1, "text", &mut kw)
                .map(|v| v.as_str())
                .transpose()?
                .unwrap_or_default();
            let overwrite = take(2, "overwrite", &mut kw)
                .map(|v| v.as_bool())
                .transpose()?
                .unwrap_or(false);
            let enter = take(3, "enter", &mut kw)
                .map(|v| v.as_bool())
                .transpose()?
                .unwrap_or(false);
            AciAction::Type {
                element_description,
                text,
                overwrite,
                enter,
            }
        }
        "save_to_knowledge" => AciAction::SaveToKnowledge {
            text: take(0, "text", &mut kw)
                .ok_or("save_to_knowledge requires text")?
                .as_str_list()?,
        },
        "drag_and_drop" => AciAction::DragAndDrop {
            starting_description: take(0, "starting_description", &mut kw)
                .ok_or("drag_and_drop requires starting_description")?
                .as_str()?,
            ending_description: take(1, "ending_description", &mut kw)
                .ok_or("drag_and_drop requires ending_description")?
                .as_str()?,
            hold_keys: take(2, "hold_keys", &mut kw)
                .map(|v| v.as_str_list())
                .transpose()?
                .unwrap_or_default(),
        },
        "highlight_text_span" => {
            let starting_phrase = take(0, "starting_phrase", &mut kw)
                .ok_or("highlight_text_span requires starting_phrase")?
                .as_str()?;
            let ending_phrase = take(1, "ending_phrase", &mut kw)
                .ok_or("highlight_text_span requires ending_phrase")?
                .as_str()?;
            let button = take(2, "button", &mut kw)
                .map(|v| v.as_str())
                .transpose()?
                .map(|s| MouseButton::from_str(&s))
                .transpose()?
                .unwrap_or(MouseButton::Left);
            AciAction::HighlightTextSpan {
                starting_phrase,
                ending_phrase,
                button,
            }
        }
        "set_cell_values" => {
            if platform != "linux" {
                return Err("set_cell_values is restricted to Linux LibreOffice".into());
            }
            let raw_cells =
                take(0, "cell_values", &mut kw).ok_or("set_cell_values requires cell_values")?;
            let PyExpr::Dict(pairs) = raw_cells else {
                return Err("cell_values must be a dict".into());
            };
            let cell_values = pairs.into_iter().map(|(k, v)| (k, v.to_json())).collect();
            let app_name = take(1, "app_name", &mut kw)
                .ok_or("set_cell_values requires app_name")?
                .as_str()?;
            let sheet_name = take(2, "sheet_name", &mut kw)
                .ok_or("set_cell_values requires sheet_name")?
                .as_str()?;
            AciAction::SetCellValues {
                cell_values,
                app_name,
                sheet_name,
            }
        }
        "call_code_agent" => AciAction::CallCodeAgent {
            task: take(0, "task", &mut kw)
                .map(|v| v.as_opt_str())
                .transpose()?
                .flatten(),
        },
        "scroll" => AciAction::Scroll {
            element_description: take(0, "element_description", &mut kw)
                .ok_or("scroll requires element_description")?
                .as_str()?,
            clicks: take(1, "clicks", &mut kw)
                .ok_or("scroll requires clicks")?
                .as_int()? as i32,
            shift: take(2, "shift", &mut kw)
                .map(|v| v.as_bool())
                .transpose()?
                .unwrap_or(false),
        },
        "hotkey" => AciAction::Hotkey {
            keys: take(0, "keys", &mut kw)
                .ok_or("hotkey requires keys")?
                .as_str_list()?,
        },
        "hold_and_press" => AciAction::HoldAndPress {
            hold_keys: take(0, "hold_keys", &mut kw)
                .ok_or("hold_and_press requires hold_keys")?
                .as_str_list()?,
            press_keys: take(1, "press_keys", &mut kw)
                .ok_or("hold_and_press requires press_keys")?
                .as_str_list()?,
        },
        "wait" => AciAction::Wait {
            seconds: take(0, "time", &mut kw)
                .or_else(|| take(0, "seconds", &mut kw))
                .ok_or("wait requires time")?
                .as_f64()?
                .clamp(0.05, 30.0),
        },
        "read_page" | "ax_read" => AciAction::ReadPage {
            max_chars: take(0, "max_chars", &mut kw)
                .map(|v| v.as_int())
                .transpose()?
                .unwrap_or(6000)
                .clamp(500, 16_000) as usize,
        },
        "done" => AciAction::Done,
        "fail" => AciAction::Fail,
        other => return Err(format!("Unknown agent method `{other}`")),
    };

    if !kw.is_empty() {
        return Err(format!(
            "Unexpected keyword argument(s): {}",
            kw.keys().cloned().collect::<Vec<_>>().join(", ")
        ));
    }
    Ok(action)
}

pub fn parse_action_call(code: &str, platform: &str) -> Result<AciAction, String> {
    let trimmed = code.trim();
    let mut parser = Parser::new(trimmed);
    let call = parser.parse_call()?;
    parser.skip_ws();
    if parser.pos < parser.src.len() {
        return Err("Unexpected trailing tokens after agent call".into());
    }
    parsed_call_to_action(call, platform)
}

pub fn parse_action_sequence(code: &str, platform: &str) -> Result<Vec<AciAction>, String> {
    let extracted;
    let trimmed = {
        let raw = code.trim();
        if raw.starts_with("```") {
            extracted = crate::formatters::parse_code_from_string(raw);
            if extracted.is_empty() {
                raw
            } else {
                extracted.trim()
            }
        } else {
            raw
        }
    };
    if trimmed.is_empty() {
        return Err("Empty agent action code block".into());
    }
    let mut parser = Parser::new(trimmed);
    let mut out = Vec::new();
    while {
        parser.skip_ws();
        while parser.pos < parser.src.len() && parser.peek() == Some(b'#') {
            while parser.pos < parser.src.len() && parser.src[parser.pos] != b'\n' {
                parser.pos += 1;
            }
            parser.skip_ws();
        }
        parser.pos < parser.src.len()
    } {
        if out.len() >= 6 {
            return Err("Too many grouped actions in one turn (max 6)".into());
        }
        let call = parser.parse_call()?;
        out.push(parsed_call_to_action(call, platform)?);
    }
    if out.is_empty() {
        return Err("No valid `agent.<method>(...)` calls found".into());
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_all_typed_agent_actions_without_eval() {
        let a = parse_action_call(
            r#"agent.click("The blue Submit button", 2, button_type="left", hold_keys=["shift"])"#,
            "darwin",
        )
        .unwrap();
        assert_eq!(
            a,
            AciAction::Click {
                element_description: "The blue Submit button".into(),
                num_clicks: 2,
                button_type: MouseButton::Left,
                hold_keys: vec!["shift".into()],
            }
        );

        let b = parse_action_call(
            r#"agent.type(element_description=None, text="hello", overwrite=True, enter=False)"#,
            "darwin",
        )
        .unwrap();
        assert_eq!(
            b,
            AciAction::Type {
                element_description: None,
                text: "hello".into(),
                overwrite: true,
                enter: false,
            }
        );

        assert!(parse_action_call("os.system('rm -rf /')", "darwin").is_err());
        assert_eq!(
            resize_coordinates([500, 500], 1920, 1080, 1000, 1000),
            (960, 540)
        );
        assert_eq!(
            extract_grounding_coords("<point>500 500</point>", 1920, 1080, 1000, 1000).unwrap(),
            (960, 540)
        );
        assert_eq!(
            extract_grounding_coords("(0.5, 0.25)", 1600, 1000, 1000, 1000).unwrap(),
            (800, 250)
        );
        // Normalized [0..1000] <point> regression from live transcript (464, 368 on 1440x936)
        assert_eq!(
            extract_grounding_coords_with_convention(
                "<point>464, 368</point>",
                1440,
                936,
                0,
                0,
                "nvidia/nemotron-3.5-super-vl-120b-a12b",
                CoordinateConvention::Auto,
            )
            .unwrap(),
            (668, 344)
        );
        // Explicit ImagePixels treats raw numbers directly inside obs bounds
        assert_eq!(
            extract_grounding_coords_with_convention(
                "464, 368",
                1440,
                936,
                1440,
                936,
                "custom-model",
                CoordinateConvention::ImagePixels,
            )
            .unwrap(),
            (464, 368)
        );
    }

    #[test]
    fn parses_grouped_action_sequence_and_read_page() {
        let batch = r#"```python
agent.open("Google Chrome")
agent.wait(0.6)
agent.hotkey(["command", "l"])
agent.type(element_description=None, text="https://example.com", overwrite=False, enter=True)
agent.read_page(max_chars=1200)
```"#;
        let seq = parse_action_sequence(batch, "darwin").expect("batch sequence");
        assert_eq!(seq.len(), 5);
        assert!(matches!(seq[0], AciAction::Open { .. }));
        assert!(matches!(seq[1], AciAction::Wait { .. }));
        assert!(matches!(seq[2], AciAction::Hotkey { .. }));
        assert!(matches!(
            seq[3],
            AciAction::Type {
                enter: true,
                overwrite: false,
                ..
            }
        ));
        assert_eq!(seq[4], AciAction::ReadPage { max_chars: 1200 });
        assert!(
            parse_action_sequence(
                "agent.wait(0.1)\nagent.wait(0.1)\nagent.wait(0.1)\nagent.wait(0.1)\nagent.wait(0.1)\nagent.wait(0.1)\nagent.wait(0.1)",
                "darwin"
            )
            .is_err()
        );
    }

    #[test]
    fn ocr_word_id_parser_rejects_none_malformed_and_out_of_range() {
        assert_eq!(parse_ocr_word_id("4", "Submit", 10).unwrap(), 4);
        assert_eq!(parse_ocr_word_id("word id: 2", "Save", 5).unwrap(), 2);
        assert!(parse_ocr_word_id("NONE", "Missing", 10).is_err());
        assert!(parse_ocr_word_id("none - not visible", "Missing", 10).is_err());
        assert!(parse_ocr_word_id("", "Empty", 10).is_err());
        assert!(parse_ocr_word_id("no match", "Bad", 10).is_err());
        assert!(parse_ocr_word_id("12", "OOB", 5).is_err());
    }
}
