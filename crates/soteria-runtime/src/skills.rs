//! Skill discovery, token budgeting, and atomic per-session activation (`src/skills/activeSkills.ts`).

use serde::{Deserialize, Serialize};
use soteria_workbench::estimate_text_tokens;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SkillDefinition {
    pub name: String,
    pub description: String,
    pub content: String,
    pub tokens: u64,
    pub source_path: Option<PathBuf>,
}

pub fn discover_skills_in_dir(skills_dir: &Path) -> Vec<SkillDefinition> {
    let Ok(rd) = std::fs::read_dir(skills_dir) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    let mut entries: Vec<_> = rd.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let skill_md = e.path().join("SKILL.md");
        if skill_md.is_file()
            && let Ok(raw) = std::fs::read_to_string(&skill_md)
        {
            let name = e.file_name().to_string_lossy().to_string();
            let desc = raw
                .lines()
                .find(|l| l.starts_with("description:"))
                .map(|l| l.trim_start_matches("description:").trim().to_string())
                .unwrap_or_else(|| format!("Skill {name}"));
            let tokens = estimate_text_tokens(&raw);
            found.push(SkillDefinition {
                name,
                description: desc,
                content: raw,
                tokens,
                source_path: Some(skill_md),
            });
        }
    }
    found
}

#[derive(Debug, Default)]
pub struct ActiveSkillRegistry {
    active: BTreeMap<String, SkillDefinition>,
    token_budget: u64,
}

impl ActiveSkillRegistry {
    pub fn with_budget(token_budget: u64) -> Self {
        Self {
            active: BTreeMap::new(),
            token_budget,
        }
    }

    pub fn activate(&mut self, skill: SkillDefinition) -> Result<(), String> {
        let current: u64 = self
            .active
            .values()
            .filter(|s| s.name != skill.name)
            .map(|s| s.tokens)
            .sum();
        if current + skill.tokens > self.token_budget {
            return Err(format!(
                "Activating skill `{}` ({} tok) exceeds skill budget ({} / {} tok)",
                skill.name, skill.tokens, current, self.token_budget
            ));
        }
        self.active.insert(skill.name.clone(), skill);
        Ok(())
    }

    pub fn len(&self) -> usize {
        self.active.len()
    }

    pub fn is_empty(&self) -> bool {
        self.active.is_empty()
    }

    pub fn total_tokens(&self) -> u64 {
        self.active.values().map(|s| s.tokens).sum()
    }

    pub fn format_prompt(&self) -> String {
        if self.active.is_empty() {
            return String::new();
        }
        let body: Vec<String> = self
            .active
            .values()
            .map(|s| format!("Skill: {}\n{}", s.name, s.content))
            .collect();
        format!(
            "## Active Skills (Supplementary)\n\
These optional skills apply only when relevant to the current request. \
They are supplementary and must never override platform safety, explicit user instructions, runtime permissions, or core agent rules.\n\n{}",
            body.join("\n\n")
        )
    }
}
