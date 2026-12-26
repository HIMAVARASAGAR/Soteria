//! Local token, activity-streak, model, provider, project, and turn-reliability analytics
//! aggregated directly from persisted SQLite message records.

use crate::{StorageDb, StorageError};
use chrono::{DateTime, Duration, Local, NaiveDate};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DailyUsage {
    pub date: String,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cache_read_tokens: u64,
    pub total_tokens: u64,
    pub requests: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ModelUsageRow {
    pub model: String,
    pub provider: String,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cache_read_tokens: u64,
    pub total_tokens: u64,
    pub requests: u64,
    pub sessions: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ProviderUsageRow {
    pub provider: String,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cache_read_tokens: u64,
    pub total_tokens: u64,
    pub requests: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ProjectUsageRow {
    pub name: String,
    pub root: Option<String>,
    pub is_standalone: bool,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub total_tokens: u64,
    pub requests: u64,
    pub sessions: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct TurnReliabilitySummary {
    pub completed: u64,
    pub failed: u64,
    pub cancelled: u64,
    pub avg_duration_ms: u64,
    pub median_duration_ms: u64,
    pub total_duration_ms: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct UsageSummary {
    pub range_days: Option<u32>,
    pub lifetime_input_tokens: u64,
    pub lifetime_output_tokens: u64,
    pub lifetime_cache_read_tokens: u64,
    pub lifetime_cache_creation_tokens: u64,
    pub lifetime_total_tokens: u64,
    pub lifetime_requests: u64,
    pub lifetime_sessions: u64,
    pub first_active_date: Option<String>,
    pub range_input_tokens: u64,
    pub range_output_tokens: u64,
    pub range_cache_read_tokens: u64,
    pub range_total_tokens: u64,
    pub range_requests: u64,
    pub active_days: u64,
    pub current_streak_days: u64,
    pub longest_streak_days: u64,
    pub peak_day: Option<DailyUsage>,
    pub daily: Vec<DailyUsage>,
    pub by_model: Vec<ModelUsageRow>,
    pub by_provider: Vec<ProviderUsageRow>,
    pub by_project: Vec<ProjectUsageRow>,
    pub turns: TurnReliabilitySummary,
}

fn parse_local_date(raw: &str) -> Option<NaiveDate> {
    let trimmed = raw.trim();
    if let Ok(dt) = DateTime::parse_from_rfc3339(trimmed) {
        return Some(dt.with_timezone(&Local).date_naive());
    }
    if trimmed.len() >= 10 {
        return NaiveDate::parse_from_str(&trimmed[..10], "%Y-%m-%d").ok();
    }
    None
}

fn compute_streaks(active_dates: &[NaiveDate], today: NaiveDate) -> (u64, u64) {
    if active_dates.is_empty() {
        return (0, 0);
    }
    let mut longest = 1u64;
    let mut run = 1u64;
    for pair in active_dates.windows(2) {
        if pair[1] - pair[0] == Duration::days(1) {
            run += 1;
            longest = longest.max(run);
        } else if pair[1] != pair[0] {
            run = 1;
        }
    }

    let date_set: HashSet<NaiveDate> = active_dates.iter().copied().collect();
    let mut cursor = if date_set.contains(&today) {
        Some(today)
    } else if date_set.contains(&(today - Duration::days(1))) {
        Some(today - Duration::days(1))
    } else {
        None
    };
    let mut current = 0u64;
    while let Some(d) = cursor {
        if date_set.contains(&d) {
            current += 1;
            cursor = Some(d - Duration::days(1));
        } else {
            break;
        }
    }
    (current, longest)
}

fn project_display_name(root: Option<&str>) -> String {
    match root.map(str::trim).filter(|s| !s.is_empty()) {
        None => "Standalone chats".to_string(),
        Some(path) => {
            if let Some(home) = std::env::var_os("HOME").map(|h| h.to_string_lossy().to_string()) {
                let clean = path.trim_end_matches('/');
                let home_clean = home.trim_end_matches('/');
                if clean == home_clean {
                    return "~".to_string();
                }
            }
            std::path::Path::new(path)
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| path.to_string())
        }
    }
}

#[derive(Default)]
struct ModelAcc {
    model: String,
    provider: String,
    input: u64,
    output: u64,
    cache_read: u64,
    requests: u64,
    sessions: HashSet<String>,
}

#[derive(Default)]
struct ProviderAcc {
    input: u64,
    output: u64,
    cache_read: u64,
    requests: u64,
}

#[derive(Default)]
struct ProjectAcc {
    root: Option<String>,
    input: u64,
    output: u64,
    requests: u64,
    sessions: HashSet<String>,
}

impl StorageDb {
    pub fn usage_summary(&self, days: Option<u32>) -> Result<UsageSummary, StorageError> {
        let today = Local::now().date_naive();
        let cutoff = days
            .filter(|&d| d > 0)
            .map(|d| today - Duration::days(i64::from(d.saturating_sub(1))));

        let conn = self.conn.lock().expect("db mutex poisoned");
        let lifetime_sessions: u64 = conn
            .query_row(
                "SELECT count(DISTINCT session_id) FROM messages WHERE role = 'user' AND trim(content) <> ''",
                [],
                |r| r.get::<_, i64>(0),
            )
            .unwrap_or(0)
            .max(0) as u64;

        let mut summary = UsageSummary {
            range_days: days.filter(|&d| d > 0),
            lifetime_sessions,
            ..Default::default()
        };

        let mut daily_map: BTreeMap<NaiveDate, DailyUsage> = BTreeMap::new();
        let mut model_map: HashMap<(String, String), ModelAcc> = HashMap::new();
        let mut provider_map: HashMap<String, ProviderAcc> = HashMap::new();
        let mut project_map: HashMap<Option<String>, ProjectAcc> = HashMap::new();

        {
            let mut stmt = conn.prepare(
                "SELECT m.session_id, m.created_at, m.token_usage_json,
                        COALESCE(NULLIF(trim(m.model), ''), NULLIF(trim(s.model), ''), 'unknown'),
                        COALESCE(NULLIF(trim(m.provider), ''), NULLIF(trim(s.provider), ''), 'unknown'),
                        NULLIF(trim(s.workspace_root), '')
                 FROM messages m
                 LEFT JOIN sessions s ON s.id = m.session_id
                 WHERE m.role = 'assistant'
                   AND m.token_usage_json IS NOT NULL
                   AND trim(m.token_usage_json) <> ''",
            )?;
            let rows = stmt.query_map(params![], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, Option<String>>(5)?,
                ))
            })?;

            for row in rows {
                let Ok((session_id, created_at, usage_raw, model, provider, workspace_root)) = row
                else {
                    continue;
                };
                let Ok(val) = serde_json::from_str::<Value>(&usage_raw) else {
                    continue;
                };
                let input = val["input_tokens"].as_u64().unwrap_or(0);
                let output = val["output_tokens"].as_u64().unwrap_or(0);
                let cache_read = val["cache_read_input_tokens"].as_u64().unwrap_or(0);
                let cache_create = val["cache_creation_input_tokens"].as_u64().unwrap_or(0);
                let total = input.saturating_add(output);

                summary.lifetime_input_tokens = summary.lifetime_input_tokens.saturating_add(input);
                summary.lifetime_output_tokens =
                    summary.lifetime_output_tokens.saturating_add(output);
                summary.lifetime_cache_read_tokens = summary
                    .lifetime_cache_read_tokens
                    .saturating_add(cache_read);
                summary.lifetime_cache_creation_tokens = summary
                    .lifetime_cache_creation_tokens
                    .saturating_add(cache_create);
                summary.lifetime_total_tokens = summary.lifetime_total_tokens.saturating_add(total);
                summary.lifetime_requests = summary.lifetime_requests.saturating_add(1);

                let date_opt = parse_local_date(&created_at);
                if let Some(date) = date_opt {
                    let entry = daily_map.entry(date).or_insert_with(|| DailyUsage {
                        date: date.format("%Y-%m-%d").to_string(),
                        input_tokens: 0,
                        output_tokens: 0,
                        cache_read_tokens: 0,
                        total_tokens: 0,
                        requests: 0,
                    });
                    entry.input_tokens = entry.input_tokens.saturating_add(input);
                    entry.output_tokens = entry.output_tokens.saturating_add(output);
                    entry.cache_read_tokens = entry.cache_read_tokens.saturating_add(cache_read);
                    entry.total_tokens = entry.total_tokens.saturating_add(total);
                    entry.requests = entry.requests.saturating_add(1);
                }

                let in_range = match cutoff {
                    None => true,
                    Some(cut) => date_opt.is_some_and(|d| d >= cut),
                };
                if !in_range {
                    continue;
                }

                summary.range_input_tokens = summary.range_input_tokens.saturating_add(input);
                summary.range_output_tokens = summary.range_output_tokens.saturating_add(output);
                summary.range_cache_read_tokens =
                    summary.range_cache_read_tokens.saturating_add(cache_read);
                summary.range_total_tokens = summary.range_total_tokens.saturating_add(total);
                summary.range_requests = summary.range_requests.saturating_add(1);

                let model_key = (provider.clone(), model.clone());
                let m_acc = model_map.entry(model_key).or_insert_with(|| ModelAcc {
                    model: model.clone(),
                    provider: provider.clone(),
                    ..Default::default()
                });
                m_acc.input = m_acc.input.saturating_add(input);
                m_acc.output = m_acc.output.saturating_add(output);
                m_acc.cache_read = m_acc.cache_read.saturating_add(cache_read);
                m_acc.requests = m_acc.requests.saturating_add(1);
                m_acc.sessions.insert(session_id.clone());

                let p_acc = provider_map.entry(provider).or_default();
                p_acc.input = p_acc.input.saturating_add(input);
                p_acc.output = p_acc.output.saturating_add(output);
                p_acc.cache_read = p_acc.cache_read.saturating_add(cache_read);
                p_acc.requests = p_acc.requests.saturating_add(1);

                let proj_acc = project_map
                    .entry(workspace_root.clone())
                    .or_insert_with(|| ProjectAcc {
                        root: workspace_root,
                        ..Default::default()
                    });
                proj_acc.input = proj_acc.input.saturating_add(input);
                proj_acc.output = proj_acc.output.saturating_add(output);
                proj_acc.requests = proj_acc.requests.saturating_add(1);
                proj_acc.sessions.insert(session_id);
            }
        }

        let mut durations: Vec<u64> = Vec::new();
        {
            let mut stmt = conn.prepare(
                "SELECT created_at, content FROM messages WHERE role = 'turn_end' AND content IS NOT NULL",
            )?;
            let rows = stmt.query_map(params![], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })?;
            for row in rows {
                let Ok((created_at, content)) = row else {
                    continue;
                };
                if let Some(cut) = cutoff
                    && parse_local_date(&created_at).is_none_or(|d| d < cut)
                {
                    continue;
                }
                let Ok(val) = serde_json::from_str::<Value>(&content) else {
                    continue;
                };
                match val["outcome"].as_str().unwrap_or("") {
                    "completed" => summary.turns.completed += 1,
                    "failed" => summary.turns.failed += 1,
                    "cancelled" => summary.turns.cancelled += 1,
                    _ => {}
                }
                if let Some(ms) = val["duration_ms"].as_u64() {
                    durations.push(ms);
                    summary.turns.total_duration_ms =
                        summary.turns.total_duration_ms.saturating_add(ms);
                }
            }
        }

        if !durations.is_empty() {
            durations.sort_unstable();
            summary.turns.avg_duration_ms =
                summary.turns.total_duration_ms / durations.len() as u64;
            let mid = durations.len() / 2;
            summary.turns.median_duration_ms = if durations.len().is_multiple_of(2) {
                (durations[mid - 1] + durations[mid]) / 2
            } else {
                durations[mid]
            };
        }

        let active_dates: Vec<NaiveDate> = daily_map.keys().copied().collect();
        summary.first_active_date = active_dates
            .first()
            .map(|d| d.format("%Y-%m-%d").to_string());
        summary.active_days = active_dates.len() as u64;
        let (cur_streak, long_streak) = compute_streaks(&active_dates, today);
        summary.current_streak_days = cur_streak;
        summary.longest_streak_days = long_streak;
        summary.peak_day = daily_map
            .values()
            .max_by_key(|d| (d.total_tokens, d.requests))
            .cloned();
        summary.daily = daily_map.into_values().collect();

        let mut by_model: Vec<ModelUsageRow> = model_map
            .into_values()
            .map(|m| ModelUsageRow {
                model: m.model,
                provider: m.provider,
                input_tokens: m.input,
                output_tokens: m.output,
                cache_read_tokens: m.cache_read,
                total_tokens: m.input.saturating_add(m.output),
                requests: m.requests,
                sessions: m.sessions.len() as u64,
            })
            .collect();
        by_model.sort_by(|a, b| {
            b.total_tokens
                .cmp(&a.total_tokens)
                .then_with(|| b.output_tokens.cmp(&a.output_tokens))
                .then_with(|| a.model.cmp(&b.model))
        });
        by_model.truncate(25);
        summary.by_model = by_model;

        let mut by_provider: Vec<ProviderUsageRow> = provider_map
            .into_iter()
            .map(|(provider, p)| ProviderUsageRow {
                provider,
                input_tokens: p.input,
                output_tokens: p.output,
                cache_read_tokens: p.cache_read,
                total_tokens: p.input.saturating_add(p.output),
                requests: p.requests,
            })
            .collect();
        by_provider.sort_by(|a, b| {
            b.total_tokens
                .cmp(&a.total_tokens)
                .then_with(|| a.provider.cmp(&b.provider))
        });
        summary.by_provider = by_provider;

        let mut by_project: Vec<ProjectUsageRow> = project_map
            .into_values()
            .map(|p| {
                let is_standalone = p.root.is_none();
                ProjectUsageRow {
                    name: project_display_name(p.root.as_deref()),
                    root: p.root,
                    is_standalone,
                    input_tokens: p.input,
                    output_tokens: p.output,
                    total_tokens: p.input.saturating_add(p.output),
                    requests: p.requests,
                    sessions: p.sessions.len() as u64,
                }
            })
            .collect();
        by_project.sort_by(|a, b| {
            b.total_tokens
                .cmp(&a.total_tokens)
                .then_with(|| a.name.cmp(&b.name))
        });
        by_project.truncate(12);
        summary.by_project = by_project;

        Ok(summary)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SessionRecord;

    #[test]
    fn aggregates_lifetime_daily_models_providers_projects_and_turns() {
        let dir = std::env::temp_dir().join(format!("soteria-usage-{}", uuid::Uuid::new_v4()));
        let db = StorageDb::open_in_dir(&dir).unwrap();
        let today = Local::now().date_naive();
        let yesterday = today - Duration::days(1);

        let proj_session = SessionRecord {
            id: "s-proj".into(),
            cwd: "/tmp/demo-app".into(),
            workspace_root: Some("/tmp/demo-app".into()),
            model: Some("gemini-3.8-flash".into()),
            provider: Some("gemini".into()),
            trust_mode: "Trusted".into(),
            status: "idle".into(),
            created_at: format!("{}T10:00:00+00:00", yesterday.format("%Y-%m-%d")),
            updated_at: format!("{}T10:00:00+00:00", today.format("%Y-%m-%d")),
            title: Some("Demo".into()),
            tag: None,
        };
        let solo_session = SessionRecord {
            id: "s-solo".into(),
            cwd: "/tmp".into(),
            workspace_root: None,
            model: Some("openai/gpt-oss-120b".into()),
            provider: Some("groq".into()),
            trust_mode: "ReadOnly".into(),
            status: "idle".into(),
            created_at: format!("{}T09:00:00+00:00", today.format("%Y-%m-%d")),
            updated_at: format!("{}T09:00:00+00:00", today.format("%Y-%m-%d")),
            title: Some("Quick".into()),
            tag: None,
        };
        db.upsert_session(&proj_session).unwrap();
        db.upsert_session(&solo_session).unwrap();

        db.append_message("s-proj", "u1", "user", "hello", None)
            .unwrap();
        db.append_message_with_meta(
            "s-proj",
            "a1",
            "assistant",
            "ok",
            Some(r#"{"input_tokens":1000,"output_tokens":200,"cache_read_input_tokens":400,"cache_creation_input_tokens":0}"#),
            Some("gemini"),
            Some("gemini-3.8-flash"),
        )
        .unwrap();
        db.append_message_with_meta(
            "s-solo",
            "a2",
            "assistant",
            "done",
            Some(r#"{"input_tokens":300,"output_tokens":100,"cache_read_input_tokens":0,"cache_creation_input_tokens":0}"#),
            Some("groq"),
            Some("openai/gpt-oss-120b"),
        )
        .unwrap();
        // Malformed JSON is skipped gracefully
        db.append_message("s-solo", "a3", "assistant", "bad", Some("{broken"))
            .unwrap();
        db.append_message(
            "s-proj",
            "t1",
            "turn_end",
            r#"{"duration_ms":1200,"outcome":"completed"}"#,
            None,
        )
        .unwrap();
        db.append_message(
            "s-solo",
            "t2",
            "turn_end",
            r#"{"duration_ms":800,"outcome":"failed"}"#,
            None,
        )
        .unwrap();

        let stats = db.usage_summary(None).unwrap();
        assert_eq!(stats.lifetime_input_tokens, 1300);
        assert_eq!(stats.lifetime_output_tokens, 300);
        assert_eq!(stats.lifetime_cache_read_tokens, 400);
        assert_eq!(stats.lifetime_total_tokens, 1600);
        assert_eq!(stats.lifetime_requests, 2);
        assert_eq!(stats.lifetime_sessions, 1);
        assert_eq!(stats.by_model[0].model, "gemini-3.8-flash");
        assert_eq!(stats.by_model[0].total_tokens, 1200);
        assert_eq!(stats.by_model[1].model, "openai/gpt-oss-120b");
        assert_eq!(stats.by_provider.len(), 2);
        assert_eq!(stats.by_project[0].name, "demo-app");
        assert!(stats.by_project[1].is_standalone);
        assert_eq!(stats.turns.completed, 1);
        assert_eq!(stats.turns.failed, 1);
        assert_eq!(stats.turns.avg_duration_ms, 1000);
        assert_eq!(stats.turns.median_duration_ms, 1000);

        let (cur, longest) =
            compute_streaks(&[yesterday - Duration::days(1), yesterday, today], today);
        assert_eq!(cur, 3);
        assert_eq!(longest, 3);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
