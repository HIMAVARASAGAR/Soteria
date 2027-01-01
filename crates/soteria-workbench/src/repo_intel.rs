//! Incremental, symlink-confined, token-budgeted Repository Intelligence and selective capability discovery
//! (`src/runtime/RepositoryIntel.ts`).

use crate::context::estimate_text_tokens;
use regex::Regex;
use soteria_security::trust::ensure_contained_path;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::{Instant, SystemTime};

fn skip_directory(name: &str) -> bool {
    matches!(
        name,
        ".astro"
            | ".git"
            | ".next"
            | "build"
            | "coverage"
            | "dist"
            | "node_modules"
            | "reports"
            | "target"
    )
}

const CODE_EXTENSIONS: &[&str] = &[
    "ts", "tsx", "js", "jsx", "mjs", "cjs", "py", "rs", "go", "java", "proto",
];

static TS_EXPORT_RE: LazyLock<Regex> = LazyLock::new(|| {
    let declarations = ["class", "const", "enum", "function", "interface", "type"].join("|");
    Regex::new(&format!(
        r"(?m)^\s*export\s+(?:async\s+)?(?:{declarations})\s+([[:alnum:]_$]+)"
    ))
    .expect("export declaration")
});
static RUST_PUB_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?m)^\s*pub(?:\(crate\))?\s+(?:async\s+)?(?:fn|struct|enum|trait|type|const)\s+([A-Za-z0-9_]+)")
        .unwrap()
});
static PY_DEF_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?m)^(?:def|class)\s+([A-Za-z0-9_]+)").unwrap());

#[derive(Debug, Clone)]
pub struct IndexedRepoFile {
    pub relative_path: String,
    pub modified: Option<SystemTime>,
    pub size: u64,
    pub symbols: Vec<String>,
    pub estimated_tokens: u64,
}

#[derive(Debug, Clone)]
pub struct RepoMapResult {
    pub formatted: String,
    pub used_tokens: u64,
    pub included_files: Vec<String>,
    pub total_indexed_files: usize,
    pub omitted_files: usize,
    pub index_duration_ms: u64,
}

#[derive(Debug, Clone)]
pub struct RefreshSummary {
    pub total_files: usize,
    pub reindexed: usize,
    pub gitnexus_present: bool,
}

pub struct RepositoryIndex {
    root_dir: PathBuf,
    cache: HashMap<String, IndexedRepoFile>,
    max_files: usize,
}

impl RepositoryIndex {
    pub fn new(root_dir: impl Into<PathBuf>, max_files: Option<usize>) -> Self {
        Self {
            root_dir: root_dir.into(),
            cache: HashMap::new(),
            max_files: max_files.unwrap_or(2_000).max(10),
        }
    }

    pub fn refresh(&mut self, changed_relative: Option<&[String]>) -> RefreshSummary {
        let mut reindexed = 0usize;
        if let Some(changed) = changed_relative
            && !changed.is_empty()
            && !self.cache.is_empty()
        {
            for rel in changed {
                let abs = self.root_dir.join(rel);
                if !abs.exists() {
                    self.cache.remove(rel);
                    continue;
                }
                if self.index_single(&abs, rel) {
                    reindexed += 1;
                }
            }
            return RefreshSummary {
                total_files: self.cache.len(),
                reindexed,
                gitnexus_present: self.root_dir.join(".gitnexus").exists(),
            };
        }

        let mut seen = HashSet::new();
        let mut stack = vec![self.root_dir.clone()];
        while let Some(dir) = stack.pop() {
            if seen.len() >= self.max_files {
                break;
            }
            let Ok(rd) = std::fs::read_dir(&dir) else {
                continue;
            };
            let mut entries: Vec<_> = rd.flatten().collect();
            entries.sort_by_key(|e| e.file_name());

            for entry in entries {
                if seen.len() >= self.max_files {
                    break;
                }
                let name = entry.file_name();
                let name_str = name.to_string_lossy();
                if skip_directory(&name_str) {
                    continue;
                }
                let path = entry.path();
                let Ok(ft) = entry.file_type() else {
                    continue;
                };
                if ft.is_dir() {
                    stack.push(path);
                    continue;
                }
                if !ft.is_file() {
                    continue;
                }
                let Some(ext) = path.extension().and_then(|s| s.to_str()) else {
                    continue;
                };
                if !CODE_EXTENSIONS.contains(&ext.to_ascii_lowercase().as_str()) {
                    continue;
                }
                let Ok(rel_p) = path.strip_prefix(&self.root_dir) else {
                    continue;
                };
                let rel = rel_p.to_string_lossy().replace('\\\\', "/");
                seen.insert(rel.clone());
                if self.index_single(&path, &rel) {
                    reindexed += 1;
                }
            }
        }

        self.cache.retain(|k, _| seen.contains(k));
        RefreshSummary {
            total_files: self.cache.len(),
            reindexed,
            gitnexus_present: self.root_dir.join(".gitnexus").exists(),
        }
    }

    pub fn build_repo_map(
        &mut self,
        query: &str,
        token_budget: u64,
        focus_paths: &[String],
    ) -> RepoMapResult {
        let start = Instant::now();
        if self.cache.is_empty() {
            self.refresh(None);
        }
        if token_budget == 0 {
            return RepoMapResult {
                formatted: String::new(),
                used_tokens: 0,
                included_files: Vec::new(),
                total_indexed_files: self.cache.len(),
                omitted_files: self.cache.len(),
                index_duration_ms: start.elapsed().as_millis() as u64,
            };
        }

        let terms = tokenize_query(query);
        let focus_set: HashSet<&str> = focus_paths.iter().map(|s| s.as_str()).collect();
        let mut ranked: Vec<(&IndexedRepoFile, i64)> = self
            .cache
            .values()
            .map(|entry| {
                let mut score: i64 = if focus_set.contains(entry.relative_path.as_str()) {
                    100
                } else {
                    0
                };
                let path_lower = entry.relative_path.to_ascii_lowercase();
                for t in &terms {
                    if path_lower.contains(t) {
                        score += 10;
                    }
                    if entry
                        .symbols
                        .iter()
                        .any(|s| s.to_ascii_lowercase().contains(t))
                    {
                        score += 15;
                    }
                }
                if !entry.relative_path.contains(".test.") {
                    score += 1;
                }
                (entry, score)
            })
            .collect();

        ranked.sort_by(|a, b| {
            b.1.cmp(&a.1)
                .then_with(|| a.0.relative_path.cmp(&b.0.relative_path))
        });

        let header = "[Repository files and symbol map]\n";
        let mut used_tokens = estimate_text_tokens(header);
        let mut body = String::new();
        let mut included = Vec::new();

        for (entry, _) in ranked {
            let line = if entry.symbols.is_empty() {
                format!("- {}\n", entry.relative_path)
            } else {
                format!("- {}: {}\n", entry.relative_path, entry.symbols.join(", "))
            };
            let lt = estimate_text_tokens(&line);
            if used_tokens + lt > token_budget {
                continue;
            }
            used_tokens += lt;
            body.push_str(&line);
            included.push(entry.relative_path.clone());
        }

        let formatted = if included.is_empty() {
            String::new()
        } else {
            format!("{header}{}", body.trim_end())
        };
        RepoMapResult {
            formatted,
            used_tokens: if included.is_empty() { 0 } else { used_tokens },
            omitted_files: self.cache.len().saturating_sub(included.len()),
            included_files: included,
            total_indexed_files: self.cache.len(),
            index_duration_ms: start.elapsed().as_millis() as u64,
        }
    }

    fn index_single(&mut self, abs_path: &Path, rel: &str) -> bool {
        if ensure_contained_path(&self.root_dir, abs_path).is_err() {
            self.cache.remove(rel);
            return false;
        }
        let Ok(meta) = std::fs::metadata(abs_path) else {
            return false;
        };
        if !meta.is_file() {
            return false;
        }
        let modified = meta.modified().ok();
        let size = meta.len();
        if !self.cache.contains_key(rel) && self.cache.len() >= self.max_files {
            return false;
        }
        if let Some(prev) = self.cache.get(rel)
            && prev.size == size
            && prev.modified == modified
        {
            return false;
        }

        let symbols = if size > 256 * 1024 {
            Vec::new()
        } else if let Ok(content) = std::fs::read_to_string(abs_path) {
            declared_names(abs_path, &content)
        } else {
            Vec::new()
        };

        let est = estimate_text_tokens(&format!("{rel}: {}", symbols.join(", ")));
        self.cache.insert(
            rel.to_string(),
            IndexedRepoFile {
                relative_path: rel.to_string(),
                modified,
                size,
                symbols,
                estimated_tokens: est,
            },
        );
        true
    }
}

fn declared_names(file: &Path, source: &str) -> Vec<String> {
    let syntax = match file.extension().and_then(|x| x.to_str()) {
        Some(ext) if ext.eq_ignore_ascii_case("py") => &*PY_DEF_RE,
        Some(ext) if ext.eq_ignore_ascii_case("rs") => &*RUST_PUB_RE,
        _ => &*TS_EXPORT_RE,
    };
    let mut seen = std::collections::HashSet::new();
    syntax
        .captures_iter(source)
        .filter_map(|c| c.get(1).map(|v| v.as_str()))
        .filter(|name| seen.insert(*name))
        .take(16)
        .map(str::to_owned)
        .collect()
}

fn tokenize_query(q: &str) -> Vec<String> {
    q.to_ascii_lowercase()
        .split(|c: char| !c.is_alphanumeric() && c != '_' && c != '.' && c != '-')
        .filter(|s| s.len() >= 2)
        .map(String::from)
        .collect()
}

#[derive(Debug, Clone)]
pub struct CapabilityCandidate {
    pub name: String,
    pub description: String,
    pub schema_tokens: Option<u64>,
}

#[derive(Debug, Clone)]
pub struct CapabilitySelection {
    pub selected: Vec<CapabilityCandidate>,
    pub omitted_count: usize,
    pub used_tokens: u64,
}

/// Selects query-relevant tool schemas plus explicit `always_include` tools within a strict token budget.
pub fn discover_relevant_capabilities(
    query: &str,
    candidates: &[CapabilityCandidate],
    always_include: &[&str],
    token_budget: u64,
    max_items: Option<usize>,
) -> CapabilitySelection {
    let always: HashSet<&str> = always_include.iter().copied().collect();
    let terms = tokenize_query(query);
    let max_n = max_items.unwrap_or(candidates.len()).max(1);

    let mut scored: Vec<(&CapabilityCandidate, i64, bool, u64)> = candidates
        .iter()
        .map(|c| {
            let pinned = always.contains(c.name.as_str());
            let mut score = if pinned { 1_000 } else { 0 };
            let name_l = c.name.to_ascii_lowercase();
            let desc_l = c.description.to_ascii_lowercase();
            for t in &terms {
                if name_l.contains(t) {
                    score += 25;
                }
                if desc_l.contains(t) {
                    score += 10;
                }
            }
            let toks = c
                .schema_tokens
                .unwrap_or_else(|| estimate_text_tokens(&format!("{} {}", c.name, c.description)));
            (c, score, pinned, toks)
        })
        .collect();

    scored.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.name.cmp(&b.0.name)));

    let mut selected = Vec::new();
    let mut used = 0u64;
    for (cand, score, pinned, toks) in scored {
        if selected.len() >= max_n {
            break;
        }
        if !pinned && score == 0 && !terms.is_empty() {
            continue;
        }
        if !pinned && used + toks > token_budget {
            continue;
        }
        used += toks;
        selected.push(cand.clone());
    }

    CapabilitySelection {
        omitted_count: candidates.len().saturating_sub(selected.len()),
        selected,
        used_tokens: used,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_symbol_aware_repo_map_respecting_budget_and_selects_tools() {
        let dir = std::env::temp_dir().join(format!("soteria-ri-{}", uuid_simple()));
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::write(
            dir.join("src/auth.rs"),
            "pub fn verify_token() -> bool { true }\n",
        )
        .unwrap();
        std::fs::write(dir.join("src/render.rs"), "pub fn draw_frame() {}\n").unwrap();

        let mut idx = RepositoryIndex::new(&dir, None);
        let summary = idx.refresh(None);
        assert_eq!(summary.total_files, 2);

        let map = idx.build_repo_map("verify_token", 400, &[]);
        assert!(map.used_tokens <= 400);
        assert!(map.included_files.first().map(|s| s.as_str()) == Some("src/auth.rs"));

        let cands = vec![
            CapabilityCandidate {
                name: "Read".into(),
                description: "Read files".into(),
                schema_tokens: Some(40),
            },
            CapabilityCandidate {
                name: "security_scan".into(),
                description: "Scan code for security flaws".into(),
                schema_tokens: Some(60),
            },
            CapabilityCandidate {
                name: "notebook_edit".into(),
                description: "Edit jupyter cells".into(),
                schema_tokens: Some(80),
            },
        ];
        let sel = discover_relevant_capabilities("security audit", &cands, &["Read"], 105, None);
        assert_eq!(sel.selected.len(), 2);
        assert_eq!(sel.omitted_count, 1);

        let _ = std::fs::remove_dir_all(&dir);
    }

    fn uuid_simple() -> String {
        format!(
            "{:x}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        )
    }
}

#[test]
fn symbol_order_and_ignore_contract() {
    let mut code = String::from("export async function $first() {}\nexport class $first {}\n");
    for n in 0..20 {
        code.push_str(&format!("export const v{n} = 1;\n"));
    }
    let result = declared_names(Path::new("test.ts"), &code);
    assert_eq!(result.len(), 16);
    assert_eq!((&*result[0], &*result[15]), ("$first", "v14"));
    assert!(skip_directory(".next"));
    assert!(!skip_directory("Target"));
}
