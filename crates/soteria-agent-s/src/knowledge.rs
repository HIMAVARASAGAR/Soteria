//! Hierarchical Subtask DAG parser & persistent Episodic/Narrative Experience Memory
//! derived from Agent S2 (`gui_agents/s2/agents/manager.py`, `core/knowledge.py`, `utils/common_utils.py`).

use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

static JSON_TAG_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?s)<json>(.*?)</json>").unwrap());
static JSON_FENCE_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?s)```json\s*(.*?)\s*```").unwrap());

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubtaskNode {
    pub name: String,
    pub info: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubtaskDag {
    pub nodes: Vec<SubtaskNode>,
    pub edges: Vec<[SubtaskNode; 2]>,
}

/// Parses `<json>{"dag":{"nodes":...,"edges":...}}</json>` or ```json fence fallback (`parse_dag`).
pub fn parse_dag(text: &str) -> Result<SubtaskDag, String> {
    let raw_json = JSON_TAG_RE
        .captures(text)
        .and_then(|c| c.get(1).map(|m| m.as_str().trim()))
        .or_else(|| {
            JSON_FENCE_RE
                .captures(text)
                .and_then(|c| c.get(1).map(|m| m.as_str().trim()))
        })
        .ok_or("DAG JSON not found in <json> tags or ```json``` fence")?;

    let val: serde_json::Value =
        serde_json::from_str(raw_json).map_err(|e| format!("Invalid DAG JSON: {e}"))?;
    let dag_val = val.get("dag").ok_or("Missing `dag` key in JSON payload")?;
    serde_json::from_value::<SubtaskDag>(dag_val.clone())
        .map_err(|e| format!("Malformed DAG structure: {e}"))
}

/// Computes topological execution queue for the subtask DAG (Kahn's algorithm).
pub fn topological_subtasks(dag: &SubtaskDag) -> Result<Vec<SubtaskNode>, String> {
    let mut in_deg: HashMap<&str, usize> = HashMap::new();
    let mut adj: HashMap<&str, Vec<&str>> = HashMap::new();
    for node in &dag.nodes {
        in_deg.insert(node.name.as_str(), 0);
        adj.entry(node.name.as_str()).or_default();
    }
    for [from, to] in &dag.edges {
        if let Some(d) = in_deg.get_mut(to.name.as_str()) {
            *d += 1;
        }
        adj.entry(from.name.as_str())
            .or_default()
            .push(to.name.as_str());
    }
    let mut ready: Vec<&str> = in_deg
        .iter()
        .filter(|(_, d)| **d == 0)
        .map(|(k, _)| *k)
        .collect();
    ready.sort();
    let mut ordered = Vec::new();
    while let Some(name) = ready.first().copied() {
        ready.remove(0);
        if let Some(node) = dag.nodes.iter().find(|n| n.name == name) {
            ordered.push(node.clone());
        }
        if let Some(nexts) = adj.get(name) {
            for &nxt in nexts {
                if let Some(d) = in_deg.get_mut(nxt) {
                    *d = d.saturating_sub(1);
                    if *d == 0 {
                        ready.push(nxt);
                        ready.sort();
                    }
                }
            }
        }
    }
    if ordered.len() != dag.nodes.len() {
        return Err("Subtask DAG contains a dependency cycle".into());
    }
    Ok(ordered)
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct MemoryBankFile {
    narrative: HashMap<String, String>,
    episodic: HashMap<String, String>,
}

/// Persistent dual Narrative & Episodic experience store (inspired by Agent S2 `KnowledgeBase`).
pub struct ExperienceMemoryStore {
    path: PathBuf,
    data: MemoryBankFile,
}

impl ExperienceMemoryStore {
    pub fn open(path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        let data = std::fs::read_to_string(&path)
            .ok()
            .and_then(|s| serde_json::from_str::<MemoryBankFile>(&s).ok())
            .unwrap_or_default();
        Self { path, data }
    }

    pub fn save_narrative(&mut self, task: &str, summary: &str) -> Result<(), String> {
        self.data
            .narrative
            .insert(task.to_string(), summary.to_string());
        self.flush()
    }

    pub fn save_episodic(&mut self, subtask_key: &str, summary: &str) -> Result<(), String> {
        self.data
            .episodic
            .insert(subtask_key.to_string(), summary.to_string());
        self.flush()
    }

    pub fn retrieve_narrative(&self, query: &str) -> Option<(String, String)> {
        best_match(query, &self.data.narrative)
    }

    pub fn retrieve_episodic(&self, query: &str) -> Option<(String, String)> {
        best_match(query, &self.data.episodic)
    }

    fn flush(&self) -> Result<(), String> {
        if let Some(parent) = Path::new(&self.path).parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let json = serde_json::to_string_pretty(&self.data).map_err(|e| e.to_string())?;
        std::fs::write(&self.path, json).map_err(|e| e.to_string())
    }
}

fn tokenize(s: &str) -> BTreeSet<String> {
    s.to_ascii_lowercase()
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| w.len() >= 2)
        .map(ToOwned::to_owned)
        .collect()
}

fn best_match(query: &str, map: &HashMap<String, String>) -> Option<(String, String)> {
    let q_toks = tokenize(query);
    if q_toks.is_empty() || map.is_empty() {
        return None;
    }
    let mut best: Option<(f64, &String, &String)> = None;
    for (k, v) in map {
        let k_toks = tokenize(k);
        if k_toks.is_empty() {
            continue;
        }
        let inter = q_toks.intersection(&k_toks).count() as f64;
        let union = q_toks.union(&k_toks).count() as f64;
        let score = inter / union.max(1.0);
        if score > 0.0 && best.as_ref().is_none_or(|(b, _, _)| score > *b) {
            best = Some((score, k, v));
        }
    }
    best.map(|(_, k, v)| (k.clone(), v.clone()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_subtask_dag_and_retrieves_experience() {
        let raw = r#"
<json>
{"dag": {"nodes": [{"name": "OpenApp", "info": "Open Calc"}, {"name": "SumCol", "info": "Sum B"}], "edges": [[{"name": "OpenApp", "info": "Open Calc"}, {"name": "SumCol", "info": "Sum B"}]]}}
</json>
"#;
        let dag = parse_dag(raw).unwrap();
        let topo = topological_subtasks(&dag).unwrap();
        assert_eq!(topo[0].name, "OpenApp");
        assert_eq!(topo[1].name, "SumCol");

        let p = std::env::temp_dir().join(format!("soteria-exp-{}.json", uuid::Uuid::new_v4()));
        let mut store = ExperienceMemoryStore::open(&p);
        store
            .save_narrative(
                "Export LibreOffice sheet as CSV",
                "Use File -> Save As -> CSV",
            )
            .unwrap();
        let hit = store
            .retrieve_narrative("Export spreadsheet to CSV file")
            .unwrap();
        assert!(hit.1.contains("Save As"));
        let _ = std::fs::remove_file(&p);
    }
}
