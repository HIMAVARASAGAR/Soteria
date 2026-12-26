//! Typed, versioned Visual Response Engine protocol (`1.0`).
//!
//! Models emit structured data blocks rather than executable UI code. Every
//! block, update patch, lifecycle transition, and interaction payload is
//! validated deterministically against strict schemas and bounds before
//! reaching any native or terminal renderer.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

pub const UI_PROTOCOL_VERSION: &str = "1.0";
pub const MAX_UI_ID_LEN: usize = 128;
pub const MAX_TITLE_LEN: usize = 120;
pub const MAX_LABEL_LEN: usize = 80;
pub const MAX_SHORT_TEXT_LEN: usize = 240;
pub const MAX_CELL_LEN: usize = 500;
pub const MAX_CHART_POINTS: usize = 200;
pub const MAX_CHART_SERIES: usize = 8;
pub const MAX_CHART_MAGNITUDE: f64 = 1e12;
pub const MAX_TABLE_COLUMNS: usize = 20;
pub const MAX_TABLE_ROWS: usize = 200;
pub const MAX_METRIC_ITEMS: usize = 24;
pub const MAX_DIAGRAM_NODES: usize = 60;
pub const MAX_DIAGRAM_EDGES: usize = 120;
pub const MAX_CONTROL_OPTIONS: usize = 50;
pub const MAX_TEXT_BYTES: usize = 64 * 1024;
pub const MAX_CALLOUT_BYTES: usize = 8 * 1024;
pub const MAX_PROPS_BYTES: usize = 128 * 1024;
pub const MAX_SEEN_REQUEST_IDS: usize = 4096;

pub const ALLOWED_INTERACTION_ACTIONS: &[&str] = &[
    "ask_followup",
    "refresh_diff",
    "set_diff_scope",
    "open_diff_drawer",
    "open_system_settings",
    "select_option",
    "update_slider",
];

pub const ALLOWED_SETTINGS_TARGETS: &[&str] = &["screen_recording", "accessibility", "microphone"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UiComponentKind {
    Metric,
    Table,
    Chart,
    Code,
    Callout,
    Progress,
    Control,
    Diagram,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UiBlock {
    #[serde(default = "default_protocol_version")]
    pub protocol_version: String,
    pub id: String,
    pub component: UiComponentKind,
    #[serde(default)]
    pub props: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accessibility_summary: Option<String>,
}

fn default_protocol_version() -> String {
    UI_PROTOCOL_VERSION.to_string()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum UiStreamEvent {
    TextDelta {
        message_id: String,
        delta: String,
    },
    Ui {
        block: UiBlock,
    },
    UiUpdate {
        block_id: String,
        patch: Value,
    },
    UiRemove {
        block_id: String,
    },
    InteractionResult {
        block_id: String,
        request_id: String,
        result: Value,
    },
    TaskStatus {
        task_id: String,
        status: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        progress: Option<f64>,
    },
    Error {
        code: String,
        message: String,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UiInteractionPayload {
    pub block_id: String,
    pub request_id: String,
    pub action: String,
    #[serde(default)]
    pub value: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub block_revision: Option<u64>,
}

// ---------------------------------------------------------------------------
// Strict internal typed component schemas (`deny_unknown_fields`)
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct MetricItemSchema {
    label: String,
    value: Value,
    #[serde(default)]
    delta: Option<String>,
    #[serde(default)]
    trend: Option<String>,
    #[serde(default)]
    tone: Option<String>,
    #[serde(default)]
    caption: Option<String>,
    #[serde(default)]
    description: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct MetricMultiPropsSchema {
    #[serde(default)]
    title: Option<String>,
    items: Vec<MetricItemSchema>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct MetricSinglePropsSchema {
    #[serde(default)]
    title: Option<String>,
    label: String,
    value: Value,
    #[serde(default)]
    delta: Option<String>,
    #[serde(default)]
    trend: Option<String>,
    #[serde(default)]
    tone: Option<String>,
    #[serde(default)]
    caption: Option<String>,
    #[serde(default)]
    description: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum TableColumnSchema {
    Name(String),
    Rich(TableColumnRichSchema),
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct TableColumnRichSchema {
    #[serde(default)]
    key: Option<String>,
    label: String,
    #[serde(default)]
    align: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct TablePropsSchema {
    #[serde(default)]
    title: Option<String>,
    columns: Vec<TableColumnSchema>,
    rows: Vec<Value>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ChartSeriesSchema {
    key: String,
    #[serde(default)]
    label: Option<String>,
    #[serde(default)]
    color: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ChartPropsSchema {
    chart_type: String,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    x_key: Option<String>,
    #[serde(default)]
    y_key: Option<String>,
    #[serde(default)]
    y_label: Option<String>,
    #[serde(default)]
    #[allow(dead_code)]
    show_legend: Option<bool>,
    #[serde(default)]
    accessibility_summary: Option<String>,
    #[serde(default)]
    series: Option<Vec<ChartSeriesSchema>>,
    data: Vec<BTreeMap<String, Value>>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct CodePropsSchema {
    code: String,
    #[serde(default)]
    language: Option<String>,
    #[serde(default)]
    filename: Option<String>,
    #[serde(default)]
    highlight_lines: Option<Vec<u32>>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct CalloutPropsSchema {
    #[serde(default)]
    tone: Option<String>,
    #[serde(default)]
    variant: Option<String>,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    message: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ProgressPropsSchema {
    label: String,
    #[serde(default)]
    status: Option<String>,
    #[serde(default)]
    value: Option<f64>,
    #[serde(default)]
    detail: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ControlPropsSchema {
    #[serde(default = "default_control_type")]
    control_type: String,
    label: String,
    action: String,
    #[serde(default)]
    value: Option<Value>,
    #[serde(default)]
    prompt: Option<String>,
    #[serde(default)]
    initial_value: Option<Value>,
    #[serde(default)]
    default_value: Option<Value>,
    #[serde(default)]
    options: Option<Vec<String>>,
    #[serde(default)]
    min: Option<f64>,
    #[serde(default)]
    max: Option<f64>,
    #[serde(default)]
    step: Option<f64>,
}

fn default_control_type() -> String {
    "button".to_string()
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct DiagramNodeSchema {
    id: String,
    label: String,
    #[serde(default)]
    subtitle: Option<String>,
    #[serde(default)]
    tone: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct DiagramEdgeSchema {
    from: String,
    to: String,
    #[serde(default)]
    label: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct DiagramPropsSchema {
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    direction: Option<String>,
    nodes: Vec<DiagramNodeSchema>,
    #[serde(default)]
    edges: Option<Vec<DiagramEdgeSchema>>,
}

// ---------------------------------------------------------------------------
// Validation helpers
// ---------------------------------------------------------------------------

fn validate_clean_text(
    text: &str,
    field: &str,
    max_bytes: usize,
    require_non_empty: bool,
) -> Result<(), String> {
    if text.contains('\0') {
        return Err(format!("{field} contains disallowed NUL byte"));
    }
    let trimmed = text.trim();
    if require_non_empty && trimmed.is_empty() {
        return Err(format!("{field} must not be empty"));
    }
    if text.len() > max_bytes {
        return Err(format!("{field} exceeds {max_bytes}-byte limit"));
    }
    Ok(())
}

fn validate_identifier(id: &str, field: &str, max_len: usize) -> Result<(), String> {
    let trimmed = id.trim();
    if trimmed.is_empty() || trimmed.len() > max_len {
        return Err(format!("{field} must be 1..={max_len} characters"));
    }
    if !trimmed
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | ':'))
    {
        return Err(format!("{field} contains unsupported characters"));
    }
    Ok(())
}

fn validate_scalar_value(v: &Value, field: &str, max_len: usize) -> Result<(), String> {
    match v {
        Value::String(s) => validate_clean_text(s, field, max_len, true),
        Value::Number(n) => {
            if let Some(f) = n.as_f64()
                && !f.is_finite()
            {
                return Err(format!("{field} contains non-finite number"));
            }
            Ok(())
        }
        Value::Bool(_) => Ok(()),
        _ => Err(format!(
            "{field} must be a scalar string, number, or boolean"
        )),
    }
}

fn validate_metric_item(item: &MetricItemSchema, idx: usize) -> Result<(), String> {
    validate_clean_text(
        &item.label,
        &format!("metric.items[{idx}].label"),
        MAX_LABEL_LEN,
        true,
    )?;
    validate_scalar_value(
        &item.value,
        &format!("metric.items[{idx}].value"),
        MAX_LABEL_LEN,
    )?;
    if let Some(delta) = item.delta.as_deref().or(item.trend.as_deref()) {
        validate_clean_text(delta, &format!("metric.items[{idx}].trend"), 48, true)?;
    }
    if let Some(tone) = &item.tone
        && !matches!(
            tone.to_ascii_lowercase().as_str(),
            "neutral" | "positive" | "negative" | "success" | "warning" | "error" | "info"
        )
    {
        return Err(format!("Unsupported metric tone `{tone}`"));
    }
    if let Some(cap) = item.caption.as_deref().or(item.description.as_deref()) {
        validate_clean_text(
            cap,
            &format!("metric.items[{idx}].description"),
            MAX_SHORT_TEXT_LEN,
            false,
        )?;
    }
    Ok(())
}

fn control_action_compatible(control_type: &str, action: &str) -> bool {
    match control_type {
        "button" => matches!(
            action,
            "ask_followup"
                | "refresh_diff"
                | "set_diff_scope"
                | "open_diff_drawer"
                | "open_system_settings"
        ),
        "select" => matches!(action, "set_diff_scope" | "select_option" | "ask_followup"),
        "toggle" => matches!(action, "select_option" | "set_diff_scope"),
        "slider" => action == "update_slider",
        _ => false,
    }
}

/// Validates a semantic UI block deterministically before it can reach any renderer.
pub fn validate_ui_block(block: &UiBlock) -> Result<(), String> {
    if block.protocol_version != UI_PROTOCOL_VERSION {
        return Err(format!(
            "Unsupported UI protocol version `{}` (expected `{}`)",
            block.protocol_version, UI_PROTOCOL_VERSION
        ));
    }
    validate_identifier(&block.id, "id", MAX_UI_ID_LEN)?;
    if let Some(summary) = &block.accessibility_summary {
        validate_clean_text(summary, "accessibility_summary", 1024, false)?;
    }
    if !block.props.is_object() {
        return Err("UI block `props` must be a JSON object".to_string());
    }
    check_finite_numbers(&block.props)?;
    let serialized_len = serde_json::to_vec(&block.props)
        .map(|v| v.len())
        .unwrap_or(usize::MAX);
    if serialized_len > MAX_PROPS_BYTES {
        return Err(format!(
            "UI block props exceed {MAX_PROPS_BYTES}-byte limit"
        ));
    }

    match block.component {
        UiComponentKind::Metric => {
            if block.props.get("items").is_some() {
                let parsed: MetricMultiPropsSchema = serde_json::from_value(block.props.clone())
                    .map_err(|e| format!("Invalid metric props: {e}"))?;
                if let Some(title) = &parsed.title {
                    validate_clean_text(title, "metric.title", MAX_TITLE_LEN, true)?;
                }
                if parsed.items.is_empty() || parsed.items.len() > MAX_METRIC_ITEMS {
                    return Err(format!("Metric items count must be 1..={MAX_METRIC_ITEMS}"));
                }
                for (i, item) in parsed.items.iter().enumerate() {
                    validate_metric_item(item, i)?;
                }
            } else {
                let parsed: MetricSinglePropsSchema =
                    serde_json::from_value(block.props.clone())
                        .map_err(|e| format!("Invalid metric props: {e}"))?;
                if let Some(title) = &parsed.title {
                    validate_clean_text(title, "metric.title", MAX_TITLE_LEN, true)?;
                }
                let item = MetricItemSchema {
                    label: parsed.label,
                    value: parsed.value,
                    delta: parsed.delta,
                    trend: parsed.trend,
                    tone: parsed.tone,
                    caption: parsed.caption,
                    description: parsed.description,
                };
                validate_metric_item(&item, 0)?;
            }
        }
        UiComponentKind::Table => {
            let parsed: TablePropsSchema = serde_json::from_value(block.props.clone())
                .map_err(|e| format!("Invalid table props: {e}"))?;
            if let Some(title) = &parsed.title {
                validate_clean_text(title, "table.title", MAX_TITLE_LEN, true)?;
            }
            if parsed.columns.is_empty() || parsed.columns.len() > MAX_TABLE_COLUMNS {
                return Err(format!("Table columns must be 1..={MAX_TABLE_COLUMNS}"));
            }
            if parsed.rows.len() > MAX_TABLE_ROWS {
                return Err(format!("Table rows exceed max ({MAX_TABLE_ROWS})"));
            }

            let mut col_keys = Vec::with_capacity(parsed.columns.len());
            let mut seen_keys = HashSet::new();
            for (idx, col) in parsed.columns.iter().enumerate() {
                match col {
                    TableColumnSchema::Name(name) => {
                        validate_clean_text(
                            name,
                            &format!("table.columns[{idx}]"),
                            MAX_LABEL_LEN,
                            true,
                        )?;
                        col_keys.push(name.clone());
                        seen_keys.insert(name.as_str());
                    }
                    TableColumnSchema::Rich(rich) => {
                        validate_clean_text(
                            &rich.label,
                            &format!("table.columns[{idx}].label"),
                            MAX_LABEL_LEN,
                            true,
                        )?;
                        if let Some(align) = &rich.align
                            && !matches!(align.as_str(), "left" | "center" | "right")
                        {
                            return Err(format!("Unsupported table alignment `{align}`"));
                        }
                        let k = rich.key.as_deref().unwrap_or(&rich.label).to_string();
                        col_keys.push(k);
                    }
                }
            }
            for col in &parsed.columns {
                if let TableColumnSchema::Rich(rich) = col {
                    let k = rich.key.as_deref().unwrap_or(&rich.label);
                    seen_keys.insert(k);
                }
            }

            let col_count = parsed.columns.len();
            for (r_idx, row) in parsed.rows.iter().enumerate() {
                match row {
                    Value::Array(cells) => {
                        if cells.len() != col_count {
                            return Err(format!(
                                "Table row {r_idx} has {} cells, expected {col_count}",
                                cells.len()
                            ));
                        }
                        for (c_idx, cell) in cells.iter().enumerate() {
                            validate_table_cell(cell, r_idx, c_idx)?;
                        }
                    }
                    Value::Object(map) => {
                        for k in map.keys() {
                            if !seen_keys.contains(k.as_str()) {
                                return Err(format!(
                                    "Table row {r_idx} contains unknown column key `{k}`"
                                ));
                            }
                        }
                        for (c_idx, key) in col_keys.iter().enumerate() {
                            let cell = map.get(key).ok_or_else(|| {
                                format!("Table row {r_idx} missing column `{key}`")
                            })?;
                            validate_table_cell(cell, r_idx, c_idx)?;
                        }
                    }
                    _ => return Err(format!("Table row {r_idx} must be an array or object")),
                }
            }
        }
        UiComponentKind::Chart => {
            let parsed: ChartPropsSchema = serde_json::from_value(block.props.clone())
                .map_err(|e| format!("Invalid chart props: {e}"))?;
            let ct = parsed.chart_type.to_ascii_lowercase();
            if !matches!(ct.as_str(), "line" | "bar" | "area" | "donut" | "pie") {
                return Err(format!("Unsupported chart_type `{}`", parsed.chart_type));
            }
            if let Some(title) = &parsed.title {
                validate_clean_text(title, "chart.title", MAX_TITLE_LEN, true)?;
            }
            if let Some(yl) = &parsed.y_label {
                validate_clean_text(yl, "chart.y_label", MAX_LABEL_LEN, true)?;
            }
            if let Some(a11y) = &parsed.accessibility_summary {
                validate_clean_text(a11y, "chart.accessibility_summary", 512, true)?;
            }
            if parsed.data.is_empty() || parsed.data.len() > MAX_CHART_POINTS {
                return Err(format!("Chart data length must be 1..={MAX_CHART_POINTS}"));
            }
            let x_key = parsed.x_key.as_deref().unwrap_or("x");
            validate_clean_text(x_key, "chart.x_key", 64, true)?;

            let series_keys: Vec<String> = if let Some(series) = &parsed.series {
                if series.is_empty() || series.len() > MAX_CHART_SERIES {
                    return Err(format!("Chart series count must be 1..={MAX_CHART_SERIES}"));
                }
                let mut seen = HashSet::new();
                let mut keys = Vec::with_capacity(series.len());
                for (i, s) in series.iter().enumerate() {
                    validate_clean_text(&s.key, &format!("chart.series[{i}].key"), 64, true)?;
                    if !seen.insert(s.key.as_str()) {
                        return Err(format!("Duplicate chart series key `{}`", s.key));
                    }
                    if let Some(lbl) = &s.label {
                        validate_clean_text(
                            lbl,
                            &format!("chart.series[{i}].label"),
                            MAX_LABEL_LEN,
                            true,
                        )?;
                    }
                    if let Some(col) = &s.color {
                        validate_clean_text(col, &format!("chart.series[{i}].color"), 32, true)?;
                    }
                    keys.push(s.key.clone());
                }
                keys
            } else {
                let y_key = parsed.y_key.as_deref().unwrap_or("value");
                validate_clean_text(y_key, "chart.y_key", 64, true)?;
                vec![y_key.to_string()]
            };

            for (idx, row) in parsed.data.iter().enumerate() {
                let x_val = row
                    .get(x_key)
                    .or_else(|| row.get("label"))
                    .or_else(|| row.get("name"))
                    .ok_or_else(|| format!("Chart data[{idx}] missing x label (`{x_key}`)"))?;
                validate_scalar_value(x_val, &format!("chart.data[{idx}].{x_key}"), 64)?;

                for sk in &series_keys {
                    let y_val = row.get(sk).and_then(Value::as_f64).ok_or_else(|| {
                        format!("Chart data[{idx}] missing numeric series `{sk}`")
                    })?;
                    if !y_val.is_finite() || y_val.abs() > MAX_CHART_MAGNITUDE {
                        return Err(format!(
                            "Chart value out of finite bounds at data[{idx}].{sk}"
                        ));
                    }
                }
            }
        }
        UiComponentKind::Code => {
            let parsed: CodePropsSchema = serde_json::from_value(block.props.clone())
                .map_err(|e| format!("Invalid code props: {e}"))?;
            validate_clean_text(&parsed.code, "code.code", MAX_TEXT_BYTES, true)?;
            if let Some(lang) = &parsed.language {
                let trimmed = lang.trim();
                if !trimmed.is_empty()
                    && (trimmed.len() > 32
                        || !trimmed.chars().all(|c| {
                            c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '+' | '#')
                        }))
                {
                    return Err(format!("Invalid code language identifier `{trimmed}`"));
                }
            }
            if let Some(fname) = &parsed.filename {
                validate_clean_text(fname, "code.filename", 260, true)?;
            }
            if let Some(hl) = &parsed.highlight_lines
                && (hl.len() > 100 || hl.contains(&0))
            {
                return Err("Invalid code.highlight_lines list".to_string());
            }
        }
        UiComponentKind::Callout => {
            let parsed: CalloutPropsSchema = serde_json::from_value(block.props.clone())
                .map_err(|e| format!("Invalid callout props: {e}"))?;
            let tone = parsed
                .tone
                .as_deref()
                .or(parsed.variant.as_deref())
                .unwrap_or("info")
                .to_ascii_lowercase();
            if !matches!(
                tone.as_str(),
                "info" | "note" | "tip" | "success" | "warning" | "error" | "danger"
            ) {
                return Err(format!("Unsupported callout variant `{tone}`"));
            }
            if let Some(title) = &parsed.title {
                validate_clean_text(title, "callout.title", MAX_TITLE_LEN, true)?;
            }
            let body = parsed
                .body
                .as_deref()
                .or(parsed.message.as_deref())
                .ok_or_else(|| "Callout requires `body` or `message`".to_string())?;
            validate_clean_text(body, "callout.body", MAX_CALLOUT_BYTES, true)?;
        }
        UiComponentKind::Progress => {
            let parsed: ProgressPropsSchema = serde_json::from_value(block.props.clone())
                .map_err(|e| format!("Invalid progress props: {e}"))?;
            validate_clean_text(&parsed.label, "progress.label", MAX_TITLE_LEN, true)?;
            let status = parsed
                .status
                .as_deref()
                .unwrap_or(if parsed.value.is_some() {
                    "running"
                } else {
                    "indeterminate"
                })
                .to_ascii_lowercase();
            if !matches!(
                status.as_str(),
                "running" | "completed" | "failed" | "indeterminate" | "queued"
            ) {
                return Err(format!("Unsupported progress status `{status}`"));
            }
            if let Some(val) = parsed.value {
                if !val.is_finite() || !(0.0..=1.0).contains(&val) {
                    return Err("Progress value must be within 0.0..=1.0".to_string());
                }
                if status == "indeterminate" {
                    return Err(
                        "Indeterminate progress must not define numeric `value`".to_string()
                    );
                }
            }
            if let Some(detail) = &parsed.detail {
                validate_clean_text(detail, "progress.detail", 512, false)?;
            }
        }
        UiComponentKind::Control => {
            let parsed: ControlPropsSchema = serde_json::from_value(block.props.clone())
                .map_err(|e| format!("Invalid control props: {e}"))?;
            let ct = parsed.control_type.to_ascii_lowercase();
            if !matches!(ct.as_str(), "button" | "select" | "toggle" | "slider") {
                return Err(format!(
                    "Unsupported control_type `{}`",
                    parsed.control_type
                ));
            }
            validate_clean_text(&parsed.label, "control.label", MAX_LABEL_LEN, true)?;
            if !is_allowed_action(&parsed.action) {
                return Err(format!(
                    "Control action `{}` is not allowlisted",
                    parsed.action
                ));
            }
            if !control_action_compatible(&ct, &parsed.action) {
                return Err(format!(
                    "Action `{}` is incompatible with control_type `{ct}`",
                    parsed.action
                ));
            }
            if let Some(p) = &parsed.prompt {
                validate_clean_text(p, "control.prompt", 2000, true)?;
            }
            if ct == "button" && parsed.action == "open_system_settings" {
                let target = parsed.value.as_ref().and_then(Value::as_str).unwrap_or("");
                if !ALLOWED_SETTINGS_TARGETS.contains(&target) {
                    return Err(format!("Unsupported settings destination `{target}`"));
                }
            }
            if ct == "select" {
                let opts = parsed
                    .options
                    .as_ref()
                    .ok_or_else(|| "Select control requires `options`".to_string())?;
                if opts.is_empty() || opts.len() > MAX_CONTROL_OPTIONS {
                    return Err(format!(
                        "Select options count must be 1..={MAX_CONTROL_OPTIONS}"
                    ));
                }
                for (i, opt) in opts.iter().enumerate() {
                    validate_clean_text(
                        opt,
                        &format!("control.options[{i}]"),
                        MAX_LABEL_LEN,
                        true,
                    )?;
                }
                let def = parsed
                    .default_value
                    .as_ref()
                    .or(parsed.initial_value.as_ref())
                    .or(parsed.value.as_ref())
                    .and_then(Value::as_str);
                if let Some(d) = def
                    && !opts.iter().any(|o| o == d)
                {
                    return Err(format!("Select default `{d}` is not present in `options`"));
                }
            }
            if ct == "slider" {
                let min = parsed.min.unwrap_or(0.0);
                let max = parsed.max.unwrap_or(100.0);
                let step = parsed.step.unwrap_or(1.0);
                if !min.is_finite()
                    || !max.is_finite()
                    || !step.is_finite()
                    || min >= max
                    || step <= 0.0
                {
                    return Err(
                        "Slider bounds must satisfy finite min < max and step > 0".to_string()
                    );
                }
                let val = parsed
                    .initial_value
                    .as_ref()
                    .or(parsed.default_value.as_ref())
                    .or(parsed.value.as_ref())
                    .and_then(Value::as_f64);
                if let Some(v) = val
                    && (!v.is_finite() || v < min || v > max)
                {
                    return Err("Slider initial value must lie within min..=max".to_string());
                }
            }
        }
        UiComponentKind::Diagram => {
            let parsed: DiagramPropsSchema = serde_json::from_value(block.props.clone())
                .map_err(|e| format!("Invalid diagram props: {e}"))?;
            if let Some(title) = &parsed.title {
                validate_clean_text(title, "diagram.title", MAX_TITLE_LEN, true)?;
            }
            if let Some(dir) = &parsed.direction
                && !matches!(dir.as_str(), "horizontal" | "vertical")
            {
                return Err(format!("Unsupported diagram direction `{dir}`"));
            }
            if parsed.nodes.is_empty() || parsed.nodes.len() > MAX_DIAGRAM_NODES {
                return Err(format!(
                    "Diagram nodes count must be 1..={MAX_DIAGRAM_NODES}"
                ));
            }
            let mut node_ids = HashSet::with_capacity(parsed.nodes.len());
            for (i, n) in parsed.nodes.iter().enumerate() {
                validate_identifier(&n.id, &format!("diagram.nodes[{i}].id"), 64)?;
                if !node_ids.insert(n.id.as_str()) {
                    return Err(format!("Duplicate diagram node id `{}`", n.id));
                }
                validate_clean_text(
                    &n.label,
                    &format!("diagram.nodes[{i}].label"),
                    MAX_LABEL_LEN,
                    true,
                )?;
                if let Some(sub) = &n.subtitle {
                    validate_clean_text(sub, &format!("diagram.nodes[{i}].subtitle"), 120, false)?;
                }
                if let Some(tone) = &n.tone
                    && !matches!(
                        tone.to_ascii_lowercase().as_str(),
                        "neutral" | "teal" | "info" | "success" | "warning" | "error"
                    )
                {
                    return Err(format!("Unsupported diagram node tone `{tone}`"));
                }
            }
            if let Some(edges) = &parsed.edges {
                if edges.len() > MAX_DIAGRAM_EDGES {
                    return Err(format!("Diagram edges exceed max ({MAX_DIAGRAM_EDGES})"));
                }
                for (i, e) in edges.iter().enumerate() {
                    if !node_ids.contains(e.from.as_str()) {
                        return Err(format!(
                            "Diagram edge[{i}] references unknown node `{}`",
                            e.from
                        ));
                    }
                    if !node_ids.contains(e.to.as_str()) {
                        return Err(format!(
                            "Diagram edge[{i}] references unknown node `{}`",
                            e.to
                        ));
                    }
                    if let Some(lbl) = &e.label {
                        validate_clean_text(lbl, &format!("diagram.edges[{i}].label"), 64, false)?;
                    }
                }
            }
        }
    }
    Ok(())
}

fn validate_table_cell(cell: &Value, row_idx: usize, col_idx: usize) -> Result<(), String> {
    match cell {
        Value::Null => Ok(()),
        Value::Bool(_) => Ok(()),
        Value::Number(n) => {
            if let Some(f) = n.as_f64()
                && !f.is_finite()
            {
                return Err(format!("Table cell [{row_idx},{col_idx}] is non-finite"));
            }
            Ok(())
        }
        Value::String(s) => validate_clean_text(
            s,
            &format!("table.rows[{row_idx}][{col_idx}]"),
            MAX_CELL_LEN,
            false,
        ),
        _ => Err(format!(
            "Table cell [{row_idx},{col_idx}] has unsupported nested structure"
        )),
    }
}

/// Validates a stateless interaction payload against syntax caps, allowlists,
/// and action-specific value invariants.
pub fn validate_interaction(payload: &UiInteractionPayload) -> Result<(), String> {
    validate_identifier(&payload.block_id, "block_id", MAX_UI_ID_LEN)?;
    validate_identifier(&payload.request_id, "request_id", MAX_UI_ID_LEN)?;
    if !is_allowed_action(&payload.action) {
        return Err(format!("Action `{}` is not permitted", payload.action));
    }
    check_finite_numbers(&payload.value)?;
    validate_action_value(&payload.action, &payload.value, None)
}

fn validate_action_value(
    action: &str,
    value: &Value,
    block: Option<&UiBlock>,
) -> Result<(), String> {
    match action {
        "ask_followup" => {
            let s = value
                .as_str()
                .ok_or_else(|| "ask_followup requires a non-empty string prompt".to_string())?;
            validate_clean_text(s, "interaction.value", 2000, true)?;
        }
        "set_diff_scope" => {
            let s = value.as_str().ok_or_else(|| {
                "set_diff_scope requires string `uncommitted` or `branch`".to_string()
            })?;
            if !matches!(s, "uncommitted" | "branch") {
                return Err(format!("Unsupported diff scope `{s}`"));
            }
        }
        "open_system_settings" => {
            let s = value
                .as_str()
                .ok_or_else(|| "open_system_settings requires string destination".to_string())?;
            if !ALLOWED_SETTINGS_TARGETS.contains(&s) {
                return Err(format!("Unsupported settings target `{s}`"));
            }
        }
        "refresh_diff" | "open_diff_drawer" => {
            if !(value.is_null() || value.as_str().is_some_and(str::is_empty)) {
                return Err(format!(
                    "`{action}` does not accept arbitrary parameter payloads"
                ));
            }
        }
        "select_option" => {
            if let Some(s) = value.as_str() {
                validate_clean_text(s, "select_option.value", MAX_LABEL_LEN, true)?;
                if let Some(blk) = block
                    && let Some(opts) = blk.props.get("options").and_then(Value::as_array)
                    && !opts.iter().any(|o| o.as_str() == Some(s))
                {
                    return Err(format!("Selected option `{s}` is not defined on control"));
                }
            } else if !value.is_boolean() {
                return Err("select_option requires a string option or boolean toggle".to_string());
            }
        }
        "update_slider" => {
            let v = value
                .as_f64()
                .ok_or_else(|| "update_slider requires a finite number".to_string())?;
            if !v.is_finite() {
                return Err("update_slider value must be finite".to_string());
            }
            if let Some(blk) = block {
                let min = blk.props.get("min").and_then(Value::as_f64).unwrap_or(0.0);
                let max = blk
                    .props
                    .get("max")
                    .and_then(Value::as_f64)
                    .unwrap_or(100.0);
                if v < min || v > max {
                    return Err(format!(
                        "Slider value {v} outside allowed bounds {min}..={max}"
                    ));
                }
            }
        }
        _ => return Err(format!("Action `{action}` is not permitted")),
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Transactional UI Store & Deterministic Streaming Lifecycle
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub enum UiLifecycleEffect {
    TextDelta {
        message_id: String,
        delta: String,
    },
    Inserted(UiBlock),
    Updated {
        block: UiBlock,
        revision: u64,
    },
    Removed(String),
    TaskStatus {
        task_id: String,
        status: String,
        progress: Option<f64>,
    },
    InteractionResult {
        block_id: String,
        request_id: String,
    },
    Error {
        code: String,
        message: String,
    },
}

#[derive(Debug, Default)]
pub struct UiLifecycleStore {
    blocks: HashMap<String, UiBlock>,
    order: Vec<String>,
    revisions: HashMap<String, u64>,
    removed_ids: HashSet<String>,
    seen_request_ids: HashSet<String>,
    seen_request_order: VecDeque<String>,
    stream_closed: bool,
    turn_cancelled: bool,
}

impl UiLifecycleStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn begin_turn(&mut self) {
        self.stream_closed = false;
        self.turn_cancelled = false;
    }

    pub fn finish_turn(&mut self) {
        self.stream_closed = true;
    }

    pub fn cancel_turn(&mut self) {
        self.stream_closed = true;
        self.turn_cancelled = true;
    }

    pub fn blocks(&self) -> Vec<&UiBlock> {
        self.order
            .iter()
            .filter_map(|id| self.blocks.get(id))
            .collect()
    }

    pub fn get(&self, block_id: &str) -> Option<&UiBlock> {
        self.blocks.get(block_id)
    }

    pub fn revision(&self, block_id: &str) -> Option<u64> {
        self.revisions.get(block_id).copied()
    }

    /// Processes a single streaming UI event atomically with transactional updates.
    pub fn apply_event(&mut self, event: &UiStreamEvent) -> Result<UiLifecycleEffect, String> {
        if self.stream_closed {
            return Err("Cannot apply streaming UI event after turn closed/cancelled".to_string());
        }
        match event {
            UiStreamEvent::TextDelta { message_id, delta } => {
                validate_identifier(message_id, "message_id", MAX_UI_ID_LEN)?;
                validate_clean_text(delta, "text_delta.delta", MAX_TEXT_BYTES, false)?;
                Ok(UiLifecycleEffect::TextDelta {
                    message_id: message_id.clone(),
                    delta: delta.clone(),
                })
            }
            UiStreamEvent::Ui { block } => {
                validate_ui_block(block)?;
                if self.blocks.contains_key(&block.id) {
                    return Err(format!("Duplicate UI block id `{}`", block.id));
                }
                if self.removed_ids.contains(&block.id) {
                    return Err(format!(
                        "Stale insertion reusing removed UI block id `{}`",
                        block.id
                    ));
                }
                self.order.push(block.id.clone());
                self.blocks.insert(block.id.clone(), block.clone());
                self.revisions.insert(block.id.clone(), 1);
                Ok(UiLifecycleEffect::Inserted(block.clone()))
            }
            UiStreamEvent::UiUpdate { block_id, patch } => {
                validate_identifier(block_id, "block_id", MAX_UI_ID_LEN)?;
                if self.removed_ids.contains(block_id) {
                    return Err(format!("Cannot update removed block `{block_id}`"));
                }
                let existing = self
                    .blocks
                    .get(block_id)
                    .ok_or_else(|| format!("Cannot update nonexistent block `{block_id}`"))?;
                let mut candidate = existing.clone();
                apply_patch_to_block(&mut candidate, patch)?;
                // Transactional guarantee: validate FULL resulting block before committing.
                validate_ui_block(&candidate)?;
                let rev = self.revisions.get(block_id).copied().unwrap_or(1) + 1;
                self.blocks.insert(block_id.clone(), candidate.clone());
                self.revisions.insert(block_id.clone(), rev);
                Ok(UiLifecycleEffect::Updated {
                    block: candidate,
                    revision: rev,
                })
            }
            UiStreamEvent::UiRemove { block_id } => {
                validate_identifier(block_id, "block_id", MAX_UI_ID_LEN)?;
                if self.blocks.remove(block_id).is_none() {
                    return Err(format!("Cannot remove nonexistent block `{block_id}`"));
                }
                self.order.retain(|id| id != block_id);
                self.removed_ids.insert(block_id.clone());
                Ok(UiLifecycleEffect::Removed(block_id.clone()))
            }
            UiStreamEvent::TaskStatus {
                task_id,
                status,
                progress,
            } => {
                validate_identifier(task_id, "task_id", MAX_UI_ID_LEN)?;
                validate_clean_text(status, "task_status.status", 64, true)?;
                if let Some(p) = progress
                    && (!p.is_finite() || !(0.0..=1.0).contains(p))
                {
                    return Err("TaskStatus progress must be finite within 0.0..=1.0".to_string());
                }
                Ok(UiLifecycleEffect::TaskStatus {
                    task_id: task_id.clone(),
                    status: status.clone(),
                    progress: *progress,
                })
            }
            UiStreamEvent::InteractionResult {
                block_id,
                request_id,
                ..
            } => {
                validate_identifier(block_id, "block_id", MAX_UI_ID_LEN)?;
                validate_identifier(request_id, "request_id", MAX_UI_ID_LEN)?;
                Ok(UiLifecycleEffect::InteractionResult {
                    block_id: block_id.clone(),
                    request_id: request_id.clone(),
                })
            }
            UiStreamEvent::Error { code, message } => {
                validate_clean_text(code, "error.code", 64, true)?;
                validate_clean_text(message, "error.message", 2048, true)?;
                Ok(UiLifecycleEffect::Error {
                    code: code.clone(),
                    message: message.clone(),
                })
            }
        }
    }

    /// Validates an interactive control submission against current block state,
    /// component-to-action compatibility, revision freshness, and request-id dedup.
    pub fn process_interaction(&mut self, payload: &UiInteractionPayload) -> Result<(), String> {
        validate_interaction(payload)?;
        if self.turn_cancelled {
            return Err("Stale interaction: turn was cancelled".to_string());
        }
        if self.removed_ids.contains(&payload.block_id) {
            return Err(format!(
                "Stale interaction: block `{}` was already removed",
                payload.block_id
            ));
        }
        if self.seen_request_ids.contains(&payload.request_id) {
            return Err(format!(
                "Duplicate interaction request_id `{}`",
                payload.request_id
            ));
        }

        let block = self
            .blocks
            .get(&payload.block_id)
            .ok_or_else(|| format!("Unknown UI block `{}`", payload.block_id))?;
        if block.component != UiComponentKind::Control {
            return Err(format!(
                "Block `{}` ({:?}) does not accept interactive actions",
                payload.block_id, block.component
            ));
        }
        if let Some(expected_rev) = payload.block_revision {
            let current_rev = self.revisions.get(&payload.block_id).copied().unwrap_or(1);
            if expected_rev != current_rev {
                return Err(format!(
                    "Stale interaction revision {expected_rev} (current is {current_rev})"
                ));
            }
        }
        let declared_action = block
            .props
            .get("action")
            .and_then(Value::as_str)
            .unwrap_or("");
        if declared_action != payload.action {
            return Err(format!(
                "Control `{}` only permits action `{}`, got `{}`",
                payload.block_id, declared_action, payload.action
            ));
        }
        let control_type = block
            .props
            .get("control_type")
            .and_then(Value::as_str)
            .unwrap_or("button");
        if !control_action_compatible(control_type, &payload.action) {
            return Err(format!(
                "Action `{}` incompatible with `{control_type}` control",
                payload.action
            ));
        }
        validate_action_value(&payload.action, &payload.value, Some(block))?;

        if self.seen_request_order.len() >= MAX_SEEN_REQUEST_IDS
            && let Some(oldest) = self.seen_request_order.pop_front()
        {
            self.seen_request_ids.remove(&oldest);
        }
        self.seen_request_ids.insert(payload.request_id.clone());
        self.seen_request_order
            .push_back(payload.request_id.clone());
        Ok(())
    }
}

fn apply_patch_to_block(block: &mut UiBlock, patch: &Value) -> Result<(), String> {
    let obj = patch
        .as_object()
        .ok_or_else(|| "UiUpdate patch must be a JSON object".to_string())?;
    check_finite_numbers(patch)?;

    for (k, v) in obj {
        match k.as_str() {
            "id" | "component" => {
                return Err(format!(
                    "UiUpdate patch cannot mutate immutable field `{k}`"
                ));
            }
            "protocol_version" => {
                let ver = v
                    .as_str()
                    .ok_or_else(|| "protocol_version in patch must be string".to_string())?;
                if ver != UI_PROTOCOL_VERSION {
                    return Err(format!("Incompatible patch protocol_version `{ver}`"));
                }
            }
            "accessibility_summary" => {
                if v.is_null() {
                    block.accessibility_summary = None;
                } else {
                    let s = v.as_str().ok_or_else(|| {
                        "accessibility_summary must be string or null".to_string()
                    })?;
                    block.accessibility_summary = Some(s.to_string());
                }
            }
            "props" => {
                let patch_props = v
                    .as_object()
                    .ok_or_else(|| "patch.props must be a JSON object".to_string())?;
                let target_props = block
                    .props
                    .as_object_mut()
                    .ok_or_else(|| "Target block props not an object".to_string())?;
                for (pk, pv) in patch_props {
                    if pv.is_null() {
                        target_props.remove(pk);
                    } else {
                        target_props.insert(pk.clone(), pv.clone());
                    }
                }
            }
            other => {
                // Reject unexpected top-level patch fields while allowing direct props patch?
                // Require explicit `props` wrapper or reject unknown patch keys cleanly.
                return Err(format!("Unsupported UiUpdate patch field `{other}`"));
            }
        }
    }
    Ok(())
}

fn is_allowed_action(action: &str) -> bool {
    ALLOWED_INTERACTION_ACTIONS.contains(&action)
}

fn check_finite_numbers(value: &Value) -> Result<(), String> {
    match value {
        Value::Number(n) => {
            if let Some(f) = n.as_f64()
                && !f.is_finite()
            {
                return Err("Non-finite float in UI payload".to_string());
            }
            Ok(())
        }
        Value::Array(arr) => {
            for item in arr {
                check_finite_numbers(item)?;
            }
            Ok(())
        }
        Value::Object(map) => {
            for val in map.values() {
                check_finite_numbers(val)?;
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn validates_all_eight_component_types_with_strict_schemas() {
        let valid_blocks = vec![
            UiBlock {
                protocol_version: UI_PROTOCOL_VERSION.into(),
                id: "m-1".into(),
                component: UiComponentKind::Metric,
                props: json!({
                    "title": "Workspace",
                    "items": [
                        { "label": "Added", "value": "+142", "delta": "+12%", "tone": "positive" }
                    ]
                }),
                accessibility_summary: None,
            },
            UiBlock {
                protocol_version: UI_PROTOCOL_VERSION.into(),
                id: "t-1".into(),
                component: UiComponentKind::Table,
                props: json!({
                    "columns": [{ "label": "Crate", "align": "left" }, { "label": "Tests", "align": "right" }],
                    "rows": [["soteria-core", 15], ["soteria-daemon", 3]]
                }),
                accessibility_summary: None,
            },
            UiBlock {
                protocol_version: UI_PROTOCOL_VERSION.into(),
                id: "c-1".into(),
                component: UiComponentKind::Chart,
                props: json!({
                    "chart_type": "line",
                    "title": "Throughput",
                    "x_key": "step",
                    "series": [{ "key": "ms", "label": "Latency ms" }],
                    "data": [{ "step": "S1", "ms": 42.5 }, { "step": "S2", "ms": 31.0 }]
                }),
                accessibility_summary: Some("Latency improved from 42.5ms to 31ms".into()),
            },
            UiBlock {
                protocol_version: UI_PROTOCOL_VERSION.into(),
                id: "cd-1".into(),
                component: UiComponentKind::Code,
                props: json!({ "language": "rust", "filename": "lib.rs", "code": "pub fn ok() {}" }),
                accessibility_summary: None,
            },
            UiBlock {
                protocol_version: UI_PROTOCOL_VERSION.into(),
                id: "co-1".into(),
                component: UiComponentKind::Callout,
                props: json!({ "variant": "warning", "title": "Permission needed", "body": "Enable Screen Recording." }),
                accessibility_summary: None,
            },
            UiBlock {
                protocol_version: UI_PROTOCOL_VERSION.into(),
                id: "pr-1".into(),
                component: UiComponentKind::Progress,
                props: json!({ "label": "Indexing", "status": "running", "value": 0.65 }),
                accessibility_summary: None,
            },
            UiBlock {
                protocol_version: UI_PROTOCOL_VERSION.into(),
                id: "ct-1".into(),
                component: UiComponentKind::Control,
                props: json!({
                    "control_type": "select",
                    "label": "Diff Scope",
                    "action": "set_diff_scope",
                    "options": ["uncommitted", "branch"],
                    "default_value": "uncommitted"
                }),
                accessibility_summary: None,
            },
            UiBlock {
                protocol_version: UI_PROTOCOL_VERSION.into(),
                id: "dg-1".into(),
                component: UiComponentKind::Diagram,
                props: json!({
                    "title": "Pipeline",
                    "nodes": [{ "id": "a", "label": "Runtime" }, { "id": "b", "label": "SwiftUI" }],
                    "edges": [{ "from": "a", "to": "b", "label": "UDS" }]
                }),
                accessibility_summary: None,
            },
        ];

        for blk in &valid_blocks {
            assert!(validate_ui_block(blk).is_ok(), "Failed block {:?}", blk.id);
        }
    }

    #[test]
    fn rejects_malformed_unexpected_and_out_of_bounds_payloads() {
        // Unknown component
        let unknown: Result<UiBlock, _> = serde_json::from_value(json!({
            "protocol_version": "1.0",
            "id": "bad-1",
            "component": "raw_html_widget",
            "props": {}
        }));
        assert!(unknown.is_err());

        // Unexpected field in strict props schema
        let unexpected_prop = UiBlock {
            protocol_version: UI_PROTOCOL_VERSION.into(),
            id: "bad-prop".into(),
            component: UiComponentKind::Callout,
            props: json!({ "body": "hello", "onclick": "alert(1)" }),
            accessibility_summary: None,
        };
        assert!(validate_ui_block(&unexpected_prop).is_err());

        // Table ragged row width mismatch
        let ragged_table = UiBlock {
            protocol_version: UI_PROTOCOL_VERSION.into(),
            id: "tbl-rag".into(),
            component: UiComponentKind::Table,
            props: json!({ "columns": ["A", "B"], "rows": [["only_one"]] }),
            accessibility_summary: None,
        };
        assert!(validate_ui_block(&ragged_table).is_err());

        // Diagram duplicate node ID & dangling edge
        let dup_diagram = UiBlock {
            protocol_version: UI_PROTOCOL_VERSION.into(),
            id: "dg-dup".into(),
            component: UiComponentKind::Diagram,
            props: json!({
                "nodes": [{ "id": "n1", "label": "One" }, { "id": "n1", "label": "Dup" }]
            }),
            accessibility_summary: None,
        };
        assert!(validate_ui_block(&dup_diagram).is_err());

        let dangling_edge = UiBlock {
            protocol_version: UI_PROTOCOL_VERSION.into(),
            id: "dg-edge".into(),
            component: UiComponentKind::Diagram,
            props: json!({
                "nodes": [{ "id": "n1", "label": "One" }],
                "edges": [{ "from": "n1", "to": "missing_node" }]
            }),
            accessibility_summary: None,
        };
        assert!(validate_ui_block(&dangling_edge).is_err());

        // Out-of-range progress & indeterminate conflict
        let bad_prog = UiBlock {
            protocol_version: UI_PROTOCOL_VERSION.into(),
            id: "pr-bad".into(),
            component: UiComponentKind::Progress,
            props: json!({ "label": "Step", "status": "running", "value": 1.5 }),
            accessibility_summary: None,
        };
        assert!(validate_ui_block(&bad_prog).is_err());

        // Protocol version incompatibility
        let bad_ver = UiBlock {
            protocol_version: "2.0".into(),
            id: "ver-bad".into(),
            component: UiComponentKind::Metric,
            props: json!({ "label": "X", "value": "1" }),
            accessibility_summary: None,
        };
        assert!(validate_ui_block(&bad_ver).is_err());
    }

    #[test]
    fn transactional_ui_updates_rollback_and_enforce_lifecycle_security() {
        let mut store = UiLifecycleStore::new();
        let initial = UiBlock {
            protocol_version: UI_PROTOCOL_VERSION.into(),
            id: "prog-1".into(),
            component: UiComponentKind::Progress,
            props: json!({ "label": "Scanning", "status": "running", "value": 0.25 }),
            accessibility_summary: None,
        };
        assert!(
            store
                .apply_event(&UiStreamEvent::Ui {
                    block: initial.clone()
                })
                .is_ok()
        );
        // Duplicate insert rejected
        assert!(
            store
                .apply_event(&UiStreamEvent::Ui { block: initial })
                .is_err()
        );

        // Invalid patch fails atomically and preserves original value 0.25
        let bad_update = UiStreamEvent::UiUpdate {
            block_id: "prog-1".into(),
            patch: json!({ "props": { "value": 2.5 } }),
        };
        assert!(store.apply_event(&bad_update).is_err());
        assert_eq!(store.get("prog-1").unwrap().props["value"], 0.25);
        assert_eq!(store.revision("prog-1"), Some(1));

        // Valid transactional patch commits and increments revision
        let good_update = UiStreamEvent::UiUpdate {
            block_id: "prog-1".into(),
            patch: json!({ "props": { "status": "completed", "value": 1.0 } }),
        };
        assert!(store.apply_event(&good_update).is_ok());
        assert_eq!(store.get("prog-1").unwrap().props["value"], 1.0);
        assert_eq!(store.revision("prog-1"), Some(2));

        // Remove block, then verify update-after-remove & double-remove fail
        assert!(
            store
                .apply_event(&UiStreamEvent::UiRemove {
                    block_id: "prog-1".into()
                })
                .is_ok()
        );
        assert!(store.apply_event(&good_update).is_err());
        assert!(
            store
                .apply_event(&UiStreamEvent::UiRemove {
                    block_id: "prog-1".into()
                })
                .is_err()
        );
    }

    #[test]
    fn validates_stateful_interactions_compatibility_dedup_and_bounds() {
        let mut store = UiLifecycleStore::new();
        let ctrl = UiBlock {
            protocol_version: UI_PROTOCOL_VERSION.into(),
            id: "ctrl-scope".into(),
            component: UiComponentKind::Control,
            props: json!({
                "control_type": "select",
                "label": "Scope",
                "action": "set_diff_scope",
                "options": ["uncommitted", "branch"],
                "default_value": "uncommitted"
            }),
            accessibility_summary: None,
        };
        store
            .apply_event(&UiStreamEvent::Ui { block: ctrl })
            .unwrap();

        // Action mismatch rejected
        let wrong_action = UiInteractionPayload {
            block_id: "ctrl-scope".into(),
            request_id: "req-1".into(),
            action: "open_system_settings".into(),
            value: json!("screen_recording"),
            block_revision: Some(1),
        };
        assert!(store.process_interaction(&wrong_action).is_err());

        // Value outside declared select options rejected
        let bad_val = UiInteractionPayload {
            block_id: "ctrl-scope".into(),
            request_id: "req-2".into(),
            action: "set_diff_scope".into(),
            value: json!("all_remote_history"),
            block_revision: Some(1),
        };
        assert!(store.process_interaction(&bad_val).is_err());

        // Valid interaction accepted once, duplicate request_id rejected
        let ok_req = UiInteractionPayload {
            block_id: "ctrl-scope".into(),
            request_id: "req-3".into(),
            action: "set_diff_scope".into(),
            value: json!("branch"),
            block_revision: Some(1),
        };
        assert!(store.process_interaction(&ok_req).is_ok());
        assert!(store.process_interaction(&ok_req).is_err());

        // Interactions remain valid on completed turn blocks, but streaming mutations fail
        store.finish_turn();
        assert!(
            store
                .apply_event(&UiStreamEvent::UiRemove {
                    block_id: "ctrl-scope".into()
                })
                .is_err()
        );
        let after_finish_req = UiInteractionPayload {
            block_id: "ctrl-scope".into(),
            request_id: "req-4".into(),
            action: "set_diff_scope".into(),
            value: json!("uncommitted"),
            block_revision: Some(1),
        };
        assert!(store.process_interaction(&after_finish_req).is_ok());

        // Cancelled turn rejects stale interactions
        store.cancel_turn();
        let after_cancel_req = UiInteractionPayload {
            block_id: "ctrl-scope".into(),
            request_id: "req-5".into(),
            action: "set_diff_scope".into(),
            value: json!("branch"),
            block_revision: Some(1),
        };
        assert!(store.process_interaction(&after_cancel_req).is_err());
    }
}
