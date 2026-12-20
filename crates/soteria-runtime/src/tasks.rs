//! Shared in-memory task graph with stable string-key ordering.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskStatus {
    Pending,
    InProgress,
    Completed,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskItem {
    pub id: String,
    pub subject: String,
    pub description: String,
    pub active_form: Option<String>,
    pub owner: Option<String>,
    pub status: TaskStatus,
    pub blocks: Vec<String>,
    pub blocked_by: Vec<String>,
}

#[derive(Default)]
struct Graph {
    records: BTreeMap<String, TaskItem>,
}

impl Graph {
    // Only forward edges retain the full graph after a completion.
    fn reaches<'a>(&'a self, origin: &'a str, goal: &str) -> bool {
        let mut queue = VecDeque::from([origin]);
        let mut seen = HashSet::from([origin]);
        while let Some(key) = queue.pop_front() {
            for next in &self.records[key].blocks {
                if next == goal {
                    return true;
                }
                if seen.insert(next.as_str()) {
                    queue.push_back(next)
                }
            }
        }
        false
    }

    fn link(&mut self, from: &str, to: &str) -> Result<(), String> {
        if from == to {
            return Err("Task cannot block itself".into());
        }
        if [from, to].iter().any(|id| !self.records.contains_key(*id)) {
            return Err("Unknown task ID in dependency".into());
        }
        if self.reaches(to, from) {
            return Err("Dependency would introduce a task cycle".into());
        }
        fn include(ids: &mut Vec<String>, id: &str) {
            if !ids.iter().any(|s| s == id) {
                ids.push(id.to_owned());
            }
        }
        include(&mut self.records.get_mut(from).unwrap().blocks, to);
        include(&mut self.records.get_mut(to).unwrap().blocked_by, from);
        Ok(())
    }
}

#[derive(Clone, Default)]
pub struct TaskStore {
    inner: Arc<Mutex<Graph>>,
}

impl TaskStore {
    fn graph(&self) -> std::sync::MutexGuard<'_, Graph> {
        self.inner.lock().expect("task store mutex")
    }

    pub fn create(&self, subject: &str, description: &str, active_form: Option<&str>) -> TaskItem {
        let mut graph = self.graph();
        // Records are append-only. Completed IDs remain reserved.
        let id = (graph.records.len() + 1).to_string();
        graph
            .records
            .entry(id.clone())
            .or_insert_with(|| TaskItem {
                id,
                status: TaskStatus::Pending,
                owner: None,
                description: description.into(),
                subject: subject.into(),
                active_form: active_form.map(str::to_owned),
                blocks: vec![],
                blocked_by: vec![],
            })
            .clone()
    }

    pub fn add_dependency(&self, blocker_id: &str, blocked_id: &str) -> Result<(), String> {
        self.graph().link(blocker_id, blocked_id)
    }

    pub fn update_status(
        &self,
        id: &str,
        status: TaskStatus,
        owner: Option<&str>,
    ) -> Result<TaskItem, String> {
        let mut graph = self.graph();
        let Some(record) = graph.records.get_mut(id) else {
            return Err(format!("Task `{id}` not found"));
        };
        if let Some(name) = owner {
            record.owner = Some(name.into());
        }
        record.status = status;
        let snapshot = record.clone();
        if matches!(status, TaskStatus::Completed) {
            for key in &snapshot.blocks {
                if let Some(child) = graph.records.get_mut(key) {
                    child.blocked_by.retain(|parent| parent != id);
                }
            }
        }
        Ok(snapshot)
    }

    fn select(&self, include: impl Fn(&TaskItem) -> bool) -> Vec<TaskItem> {
        self.graph()
            .records
            .values()
            .filter(|record| include(record))
            .cloned()
            .collect()
    }
    pub fn list(&self) -> Vec<TaskItem> {
        self.select(|_| true)
    }
    pub fn ready_tasks(&self) -> Vec<TaskItem> {
        self.select(|record| {
            record.blocked_by.is_empty() && matches!(record.status, TaskStatus::Pending)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn diamond_keeps_history_and_releases_each_parent_once() {
        let store = TaskStore::default();
        for name in ["start", "left", "right", "merge"] {
            store.create(name, "", None);
        }
        for (a, b) in [("1", "2"), ("1", "3"), ("2", "4"), ("3", "4"), ("2", "4")] {
            store.add_dependency(a, b).unwrap();
        }
        assert_eq!(store.list()[3].blocked_by, ["2", "3"]);
        store
            .update_status("1", TaskStatus::Completed, Some("worker"))
            .unwrap();
        assert!(store.add_dependency("4", "1").is_err());
        store
            .update_status("2", TaskStatus::Completed, None)
            .unwrap();
        assert_eq!(store.ready_tasks()[0].id, "3");
        store
            .update_status("3", TaskStatus::Completed, None)
            .unwrap();
        assert_eq!(store.ready_tasks()[0].id, "4");
        assert_eq!(
            store
                .update_status("1", TaskStatus::Pending, None)
                .unwrap()
                .owner
                .as_deref(),
            Some("worker")
        );
        assert!(store.list()[1].blocked_by.is_empty());
        store.add_dependency("1", "2").unwrap();
        assert_eq!(store.list()[1].blocked_by, ["1"]);
    }

    #[test]
    fn clones_share_order_and_rejections_are_atomic() {
        let store = TaskStore::default();
        let other = store.clone();
        for _ in 0..11 {
            other.create("sample", "", Some("running"));
        }
        assert_eq!(store.list()[1].id, "10");
        assert!(store.add_dependency("1", "missing").is_err());
        assert!(store.add_dependency("2", "2").is_err());
        assert_eq!(other.ready_tasks().len(), 11);
        assert!(other.list().iter().all(|t| t.blocks.is_empty()));
    }
}
