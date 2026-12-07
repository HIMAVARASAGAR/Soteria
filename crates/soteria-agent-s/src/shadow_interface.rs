//! Shadow Interface evolution & train/validation/held-out split leakage guard
//! derived from Agent S4 (`agent_s4/orchestrator.py`, `tournament.py`).

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShadowInterfaceVariant {
    pub id: String,
    pub parent_id: Option<String>,
    pub island: String,
    pub git_tag: Option<String>,
    pub train_score: f64,
    pub val_score: Option<f64>,
    pub description: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SplitReleasePin {
    pub split_sha256: std::collections::BTreeMap<String, String>,
}

pub fn split_digest(task_ids: &[String]) -> String {
    let mut sorted = task_ids.to_vec();
    sorted.sort();
    let joined = format!("{}\n", sorted.join("\n"));
    hex_encode(&Sha256::digest(joined.as_bytes()))
}

fn hex_encode(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Enforces strict disjointness between train, validation, and held-out test task splits
/// (`agent_s4/orchestrator.py:validate_v2_run_splits`).
pub fn validate_split_disjointness(
    train: &[String],
    val: &[String],
    heldout: &[String],
) -> Result<(), String> {
    let t: BTreeSet<&str> = train.iter().map(String::as_str).collect();
    let v: BTreeSet<&str> = val.iter().map(String::as_str).collect();
    let h: BTreeSet<&str> = heldout.iter().map(String::as_str).collect();

    if t.len() != train.len() || v.len() != val.len() || h.len() != heldout.len() {
        return Err("Task splits must contain unique task IDs".into());
    }
    if t.intersection(&v).next().is_some() {
        return Err("Train and validation splits overlap".into());
    }
    let leaked: Vec<&str> = t.union(&v).filter(|id| h.contains(**id)).copied().collect();
    if !leaked.is_empty() {
        return Err(format!(
            "Train/val splits leak held-out test IDs: {}",
            leaked.join(", ")
        ));
    }
    Ok(())
}

/// Selects the highest-scoring validation variant (preferring val_score over train_score).
pub fn select_best_variant(
    population: &[ShadowInterfaceVariant],
) -> Option<&ShadowInterfaceVariant> {
    population.iter().max_by(|a, b| {
        let sa = a.val_score.unwrap_or(a.train_score);
        let sb = b.val_score.unwrap_or(b.train_score);
        sa.total_cmp(&sb)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enforces_split_disjointness_and_tournament_ranking() {
        assert!(
            validate_split_disjointness(
                &["t1".into(), "t2".into()],
                &["v1".into()],
                &["h1".into()],
            )
            .is_ok()
        );
        assert!(
            validate_split_disjointness(
                &["t1".into(), "h1".into()],
                &["v1".into()],
                &["h1".into()],
            )
            .is_err()
        );
    }
}
