//! Persistent Task DAG manager (`src/utils/tasks.ts`).

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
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

#[derive(Clone, Default)]
pub struct TaskStore {
    inner: Arc<Mutex<(u64, BTreeMap<String, TaskItem>)>>,
}

impl TaskStore {
    pub fn create(&self, subject: &str, description: &str, active_form: Option<&str>) -> TaskItem {
        let mut g = self.inner.lock().expect("task store mutex");
        g.0 += 1;
        let id = g.0.to_string();
        let item = TaskItem {
            id: id.clone(),
            subject: subject.to_string(),
            description: description.to_string(),
            active_form: active_form.map(String::from),
            owner: None,
            status: TaskStatus::Pending,
            blocks: Vec::new(),
            blocked_by: Vec::new(),
        };
        g.1.insert(id, item.clone());
        item
    }

    pub fn add_dependency(&self, blocker_id: &str, blocked_id: &str) -> Result<(), String> {
        if blocker_id == blocked_id {
            return Err("Task cannot block itself".into());
        }
        let mut g = self.inner.lock().expect("task store mutex");
        if !g.1.contains_key(blocker_id) || !g.1.contains_key(blocked_id) {
            return Err("Unknown task ID in dependency".into());
        }
        if would_create_cycle(&g.1, blocked_id, blocker_id) {
            return Err("Dependency would introduce a task cycle".into());
        }
        if let Some(b) = g.1.get_mut(blocker_id)
            && !b.blocks.contains(&blocked_id.to_string())
        {
            b.blocks.push(blocked_id.to_string());
        }
        if let Some(t) = g.1.get_mut(blocked_id)
            && !t.blocked_by.contains(&blocker_id.to_string())
        {
            t.blocked_by.push(blocker_id.to_string());
        }
        Ok(())
    }

    pub fn update_status(
        &self,
        id: &str,
        status: TaskStatus,
        owner: Option<&str>,
    ) -> Result<TaskItem, String> {
        let mut g = self.inner.lock().expect("task store mutex");
        let item =
            g.1.get_mut(id)
                .ok_or_else(|| format!("Task `{id}` not found"))?;
        item.status = status;
        if let Some(o) = owner {
            item.owner = Some(o.to_string());
        }
        let updated = item.clone();
        if status == TaskStatus::Completed {
            for (_, other) in g.1.iter_mut() {
                other.blocked_by.retain(|b| b != id);
            }
        }
        Ok(updated)
    }

    pub fn list(&self) -> Vec<TaskItem> {
        self.inner
            .lock()
            .expect("task store mutex")
            .1
            .values()
            .cloned()
            .collect()
    }

    /// Returns unblocked `Pending` tasks ready for concurrent scheduling in the DAG.
    pub fn ready_tasks(&self) -> Vec<TaskItem> {
        self.inner
            .lock()
            .expect("task store mutex")
            .1
            .values()
            .filter(|t| t.status == TaskStatus::Pending && t.blocked_by.is_empty())
            .cloned()
            .collect()
    }
}

fn would_create_cycle(tasks: &BTreeMap<String, TaskItem>, start: &str, target: &str) -> bool {
    let mut stack = vec![start.to_string()];
    let mut visited = HashSet::new();
    while let Some(cur) = stack.pop() {
        if cur == target {
            return true;
        }
        if !visited.insert(cur.clone()) {
            continue;
        }
        if let Some(item) = tasks.get(&cur) {
            stack.extend(item.blocks.iter().cloned());
        }
    }
    false
}
