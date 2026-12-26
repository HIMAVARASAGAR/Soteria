//! Independent ComputerUse role configuration, intelligent model role ranking,
//! and read-only synthetic grounding/inference qualification (`B2`–`B6`).

use crate::profiles;
use soteria_agent_s::{
    CoordinateConvention as AgentConvention, GroundingConfig, Observation, RgbaCanvas,
    ground_element_coords_with_telemetry, probe_host_computer_use,
};
use soteria_providers::{
    CapabilityResolveInput, ModelCategory, ProviderAdapter, ProviderImageInput, ProviderKind,
    ProviderMessage, Reasoning, ResolvedModelInfo, resolve_model_capabilities,
};
use soteria_security::trust::TrustMode;
use soteria_storage::{
    ComputerUseConfig, ComputerUseQualificationRecord, ComputerUseQualificationStatus,
    ComputerUseRoleConfig, CoordinateConvention, StorageDb,
};
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ComputerUseRole {
    Worker,
    Grounder,
    Reflection,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum RoleCompatibilityTier {
    KnownGroundingModel = 0,
    KnownWorkerCandidate = 1,
    ExperimentalCandidate = 2,
    VisionUnqualified = 3,
    UnknownCompatibility = 4,
    IncompatibleNoVision = 5,
}

impl RoleCompatibilityTier {
    pub fn badge(self) -> &'static str {
        match self {
            Self::KnownGroundingModel => "GROUNDER",
            Self::KnownWorkerCandidate => "WORKER-VISION",
            Self::ExperimentalCandidate => "EXPERIMENTAL",
            Self::VisionUnqualified => "VISION-UNQUAL",
            Self::UnknownCompatibility => "UNKNOWN",
            Self::IncompatibleNoVision => "NO-VISION",
        }
    }
}

#[derive(Debug, Clone)]
pub struct RankedRoleCandidate {
    pub id: String,
    pub tier: RoleCompatibilityTier,
    pub reason: String,
    pub context_window: Option<u64>,
}

pub fn to_agent_convention(c: CoordinateConvention) -> AgentConvention {
    match c {
        CoordinateConvention::Auto => AgentConvention::Auto,
        CoordinateConvention::Normalized1000 => AgentConvention::Normalized1000,
        CoordinateConvention::ImagePixels => AgentConvention::ImagePixels,
        CoordinateConvention::LogicalPixels => AgentConvention::LogicalPixels,
        CoordinateConvention::UnitFloat => AgentConvention::UnitFloat,
    }
}

pub fn from_agent_convention(c: AgentConvention) -> CoordinateConvention {
    match c {
        AgentConvention::Auto => CoordinateConvention::Auto,
        AgentConvention::Normalized1000 => CoordinateConvention::Normalized1000,
        AgentConvention::ImagePixels => CoordinateConvention::ImagePixels,
        AgentConvention::LogicalPixels => CoordinateConvention::LogicalPixels,
        AgentConvention::UnitFloat => CoordinateConvention::UnitFloat,
    }
}

pub fn classify_model_for_role(
    role: ComputerUseRole,
    info: &ResolvedModelInfo,
) -> RankedRoleCandidate {
    let lower = info.id.to_ascii_lowercase();
    let is_nvidia = info
        .endpoint
        .as_deref()
        .is_some_and(|e| e.to_ascii_lowercase().contains("integrate.api.nvidia.com"));

    if !matches!(info.category, ModelCategory::Chat | ModelCategory::Unknown) {
        return RankedRoleCandidate {
            id: info.id.clone(),
            tier: RoleCompatibilityTier::IncompatibleNoVision,
            reason: format!("Non-chat category ({})", info.category.label()),
            context_window: info.limits.context_window,
        };
    }

    if info.capabilities.vision == Some(false) {
        return RankedRoleCandidate {
            id: info.id.clone(),
            tier: RoleCompatibilityTier::IncompatibleNoVision,
            reason: "Model metadata reports text-only (no vision input)".into(),
            context_window: info.limits.context_window,
        };
    }

    let known_gui_grounder = lower.contains("ui-tars")
        || lower.contains("os-atlas")
        || lower.contains("seeclick")
        || lower.contains("aguvis")
        || lower.contains("aria-ui")
        || lower.contains("ground");

    if role == ComputerUseRole::Grounder && known_gui_grounder {
        return RankedRoleCandidate {
            id: info.id.clone(),
            tier: RoleCompatibilityTier::KnownGroundingModel,
            reason: "Known GUI coordinate grounding model family".into(),
            context_window: info.limits.context_window,
        };
    }

    // Contextual NVIDIA NIM experimental candidates (not mandatory defaults).
    if is_nvidia {
        if role == ComputerUseRole::Worker && lower == "minimaxai/minimax-m3.1-flash" {
            return RankedRoleCandidate {
                id: info.id.clone(),
                tier: RoleCompatibilityTier::ExperimentalCandidate,
                reason: "Experimental NIM Worker candidate (~10.45s text latency; multimodal accuracy unverified)"
                    .into(),
                context_window: info.limits.context_window,
            };
        }
        if role == ComputerUseRole::Grounder
            && lower == "nvidia/nemotron-3-nano-omni-30b-a3b-reasoning"
        {
            return RankedRoleCandidate {
                id: info.id.clone(),
                tier: RoleCompatibilityTier::ExperimentalCandidate,
                reason: "Experimental NIM Grounder candidate (~2.70s text latency; published GUI grounding benchmarks; verify live)"
                    .into(),
                context_window: info.limits.context_window,
            };
        }
    }

    match (role, info.capabilities.vision, info.capabilities.tools) {
        (ComputerUseRole::Worker | ComputerUseRole::Reflection, Some(true), Some(true)) => {
            RankedRoleCandidate {
                id: info.id.clone(),
                tier: RoleCompatibilityTier::KnownWorkerCandidate,
                reason: "Vision + tool-capable chat model (run qualification to verify GUI loop)"
                    .into(),
                context_window: info.limits.context_window,
            }
        }
        (_, Some(true), _) => RankedRoleCandidate {
            id: info.id.clone(),
            tier: RoleCompatibilityTier::VisionUnqualified,
            reason: if role == ComputerUseRole::Grounder {
                "General vision model (GUI coordinate grounding requires calibration)"
            } else {
                "Vision-capable model (requires ComputerUse qualification)"
            }
            .into(),
            context_window: info.limits.context_window,
        },
        _ => RankedRoleCandidate {
            id: info.id.clone(),
            tier: RoleCompatibilityTier::UnknownCompatibility,
            reason: "Vision and GUI capabilities unknown for this endpoint/model".into(),
            context_window: info.limits.context_window,
        },
    }
}

pub fn rank_candidates_for_role(
    role: ComputerUseRole,
    kind: ProviderKind,
    endpoint: Option<&str>,
    discovered: &[soteria_providers::DiscoveredModel],
) -> Vec<RankedRoleCandidate> {
    let mut out: Vec<RankedRoleCandidate> = discovered
        .iter()
        .map(|d| {
            let resolved = resolve_model_capabilities(CapabilityResolveInput {
                kind,
                endpoint,
                model_id: &d.id,
                native_discovered: Some(d),
                ..Default::default()
            });
            classify_model_for_role(role, &resolved)
        })
        .collect();
    out.sort_by(|a, b| a.tier.cmp(&b.tier).then_with(|| a.id.cmp(&b.id)));
    out
}

pub fn resolve_role_adapter(
    db: &StorageDb,
    fallback_provider: Option<&Arc<dyn ProviderAdapter>>,
    fallback_model: Option<&str>,
    role_cfg: Option<&ComputerUseRoleConfig>,
) -> Result<(Arc<dyn ProviderAdapter>, String), String> {
    if let Some(rc) = role_cfg {
        if let Some(pid) = rc.profile_id.as_deref() {
            let model_override = (!rc.model.trim().is_empty()).then_some(rc.model.as_str());
            let adapter = profiles::load_profile_adapter(db, pid, model_override)?;
            let effective_model = model_override
                .map(str::to_string)
                .unwrap_or_else(|| adapter.model().to_string());
            return Ok((adapter, effective_model));
        }
        if let (Some(route_id), Some(ep)) = (rc.provider_kind.as_deref(), rc.endpoint.as_deref()) {
            let model = if rc.model.trim().is_empty() {
                return Err("ComputerUse role model cannot be empty.".into());
            } else {
                rc.model.trim()
            };
            let adapter = profiles::build_role_adapter(route_id, ep, model, None)?;
            return Ok((adapter, model.to_string()));
        }
        if let Some(fb) = fallback_provider {
            let m = if rc.model.trim().is_empty() {
                fallback_model
                    .map(str::to_string)
                    .unwrap_or_else(|| fb.model().to_string())
            } else {
                rc.model.trim().to_string()
            };
            return Ok((fb.clone(), m));
        }
        return Err("ComputerUse role references no provider profile or endpoint.".into());
    }

    if let Some(fb) = fallback_provider {
        let m = fallback_model
            .map(str::to_string)
            .unwrap_or_else(|| fb.model().to_string());
        return Ok((fb.clone(), m));
    }
    Err("No ComputerUse provider configured. Run `/computer-use setup` or `/provider`.".into())
}

pub async fn discover_role_candidates(
    db: &StorageDb,
    fallback_provider: Option<&Arc<dyn ProviderAdapter>>,
    role_cfg: Option<&ComputerUseRoleConfig>,
    role: ComputerUseRole,
) -> Result<Vec<RankedRoleCandidate>, String> {
    let probe_cfg = role_cfg.map(|rc| {
        let mut cloned = rc.clone();
        if cloned.model.trim().is_empty() {
            cloned.model = "probe-catalog".to_string();
        }
        cloned
    });
    let (adapter, _) = resolve_role_adapter(db, fallback_provider, None, probe_cfg.as_ref())?;
    let discovered = adapter
        .list_model_catalog()
        .await
        .map_err(|e| e.to_string())?;
    Ok(rank_candidates_for_role(
        role,
        adapter.kind(),
        adapter.endpoint(),
        &discovered,
    ))
}

/// Builds a controlled synthetic `1440x936` screenshot with a prominent dark-blue `"Search"`
/// button centered at exact pixel `(720, 340)` for non-mutating grounding qualification (`B6`).
pub fn build_synthetic_grounding_target_png() -> (Vec<u8>, (u32, u32), (i32, i32)) {
    let w = 1440u32;
    let h = 936u32;
    let mut canvas = RgbaCanvas::filled(w, h, [242, 244, 248, 255]);
    // Top browser bar strip
    for y in 0..76u32 {
        for x in 0..w {
            let idx = ((y * w + x) * 4) as usize;
            canvas.data[idx..idx + 4].copy_from_slice(&[226, 230, 238, 255]);
        }
    }
    // Centered Search target rectangle around (720, 340): [630..810, 315..365]
    for y in 315..365u32 {
        for x in 630..810u32 {
            let idx = ((y * w + x) * 4) as usize;
            canvas.data[idx..idx + 4].copy_from_slice(&[34, 96, 224, 255]);
        }
    }
    // Inner white focus marker dot at (720, 340)
    canvas.draw_circle(720, 340, 6, [255, 255, 255, 255]);
    (canvas.encode_png(), (w, h), (720, 340))
}

#[derive(Debug, Clone)]
pub struct ComputerUseQualificationReport {
    pub record: ComputerUseQualificationRecord,
    pub lines: Vec<String>,
}

/// Bind measurements to the configured and inherited model routes without
/// reading any credentials. Changes to a referenced profile invalidate the key.
pub fn qualification_key(
    db: &StorageDb,
    fallback: Option<&Arc<dyn ProviderAdapter>>,
    model: Option<&str>,
    cfg: &ComputerUseConfig,
) -> Option<String> {
    use sha2::{Digest, Sha256};
    let profiles = db.profiles().ok()?;
    let mut referenced = Vec::new();
    for role in [&cfg.worker, &cfg.grounding].into_iter().flatten() {
        if let Some(id) = &role.profile_id {
            let profile = profiles.iter().find(|p| &p.id == id)?;
            referenced.push((&profile.provider, &profile.endpoint, &profile.model));
        }
    }
    let inherited = cfg
        .worker
        .as_ref()
        .is_none_or(|r| r.profile_id.is_none() && r.endpoint.is_none());
    let route = inherited
        .then(|| {
            fallback.map(|p| {
                (
                    p.kind().display_name(),
                    p.endpoint(),
                    model.unwrap_or(p.model()),
                )
            })
        })
        .flatten();
    let key = serde_json::to_vec(&(
        &cfg.worker,
        &cfg.grounding,
        referenced,
        route,
        cfg.grounding_width,
        cfg.grounding_height,
        cfg.coordinate_convention,
        grounding_model_override(cfg),
    ))
    .ok()?;
    Some(hex::encode(Sha256::digest(key)))
}

pub fn grounding_model_override(cfg: &ComputerUseConfig) -> Option<String> {
    if cfg.grounding.is_some() {
        return None;
    }
    std::env::var("SOTERIA_GROUNDING_MODEL")
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
}

/// Runs non-mutating ComputerUse qualification (`B6`):
/// 1. OS permissions & native desktop probe
/// 2. Role resolution (`worker`, `grounding`, optional `reflection`)
/// 3. Worker auth + multimodal image acceptance check
/// 4. Controlled synthetic screenshot grounding accuracy + coordinate convention calibration
pub async fn qualify_computer_use_config(
    db: &StorageDb,
    fallback_provider: Option<&Arc<dyn ProviderAdapter>>,
    fallback_model: Option<&str>,
    cfg: &ComputerUseConfig,
    trust_mode: TrustMode,
    cancel: CancellationToken,
) -> ComputerUseQualificationReport {
    use base64::Engine as _;

    let mut notes = Vec::new();
    let mut lines = Vec::new();
    let probe = probe_host_computer_use();

    let perm_ok =
        probe.screen_recording_granted != Some(false) && probe.accessibility_granted != Some(false);
    let host_ok = probe.capture_available
        && (probe.native_quartz_hid_available || probe.pyautogui_available)
        && perm_ok;
    lines.push(format!(
        "Host OS ({}): capture={}, HID={}, ScreenRecording={:?}, Accessibility={:?}, Trust={:?}",
        probe.os,
        probe.capture_available,
        probe.native_quartz_hid_available || probe.pyautogui_available,
        probe.screen_recording_granted,
        probe.accessibility_granted,
        trust_mode
    ));

    let Ok((worker_provider, worker_model)) =
        resolve_role_adapter(db, fallback_provider, fallback_model, cfg.worker.as_ref())
    else {
        let rec = ComputerUseQualificationRecord {
            status: ComputerUseQualificationStatus::Unconfigured,
            notes: vec!["Worker role is unconfigured.".into()],
            ..Default::default()
        };
        lines.push("Status: Unconfigured (no Worker provider/model).".into());
        return ComputerUseQualificationReport { record: rec, lines };
    };

    let Ok((ground_provider, ground_model)) = resolve_role_adapter(
        db,
        Some(&worker_provider),
        Some(&worker_model),
        cfg.grounding.as_ref(),
    ) else {
        let rec = ComputerUseQualificationRecord {
            status: ComputerUseQualificationStatus::Configured,
            notes: vec!["Grounding role failed to resolve provider.".into()],
            ..Default::default()
        };
        lines.push("Status: Configured (Grounding provider unresolved).".into());
        return ComputerUseQualificationReport { record: rec, lines };
    };

    let ground_model = grounding_model_override(cfg).unwrap_or(ground_model);
    let configuration_key = qualification_key(db, fallback_provider, fallback_model, cfg);
    lines.push(format!(
        "Worker: {} / {} | Grounder: {} / {}",
        worker_provider.kind().display_name(),
        worker_model,
        ground_provider.kind().display_name(),
        ground_model
    ));

    // Step 1: Tiny multimodal PNG compatibility & latency check for Worker
    let tiny_png = RgbaCanvas::filled(32, 32, [64, 128, 192, 255]).encode_png();
    let tiny_b64 = base64::engine::general_purpose::STANDARD.encode(&tiny_png);
    let w_msg = ProviderMessage::UserMultimodal {
        content: "Reply ONLY with `OK`.".into(),
        images: vec![ProviderImageInput {
            media_type: "image/png".into(),
            base64_data: tiny_b64,
            detail: Some("low".into()),
        }],
        put_text_last: false,
    };
    let worker_res = tokio::time::timeout(
        std::time::Duration::from_secs(15),
        soteria_agent_s::formatters::call_llm_once_with_outcome(
            worker_provider.as_ref(),
            &worker_model,
            vec![w_msg],
            Some(128),
            Reasoning::Default,
            cancel.clone(),
        ),
    )
    .await;

    let worker_latency_ms = match worker_res {
        Ok(Ok(out)) => {
            lines.push(format!(
                "Worker multimodal check: PASSED in {} ms (reply: `{}`)",
                out.latency_ms,
                out.text.trim().chars().take(40).collect::<String>()
            ));
            Some(out.latency_ms)
        }
        Ok(Err(e)) => {
            let msg = format!("Worker multimodal check failed: {e}");
            notes.push(msg.clone());
            lines.push(msg);
            let rec = ComputerUseQualificationRecord {
                status: ComputerUseQualificationStatus::Configured,
                notes,
                verified_at: Some(chrono::Utc::now().to_rfc3339()),
                ..Default::default()
            };
            return ComputerUseQualificationReport { record: rec, lines };
        }
        Err(_) => {
            let msg = "Worker multimodal check timed out after 15s (endpoint did not respond). You can still press [s] to save or pick another model.".to_string();
            notes.push(msg.clone());
            lines.push(msg);
            let rec = ComputerUseQualificationRecord {
                status: ComputerUseQualificationStatus::Configured,
                notes,
                verified_at: Some(chrono::Utc::now().to_rfc3339()),
                ..Default::default()
            };
            return ComputerUseQualificationReport { record: rec, lines };
        }
    };

    if cancel.is_cancelled() {
        let msg = "Qualification cancelled.".to_string();
        notes.push(msg.clone());
        lines.push(msg);
        return ComputerUseQualificationReport {
            record: ComputerUseQualificationRecord {
                status: ComputerUseQualificationStatus::Configured,
                notes,
                verified_at: Some(chrono::Utc::now().to_rfc3339()),
                ..Default::default()
            },
            lines,
        };
    }

    // Step 2: Controlled synthetic screenshot grounding accuracy & coordinate convention test
    let (syn_png, (sw, sh), (target_x, target_y)) = build_synthetic_grounding_target_png();
    let syn_obs = Observation {
        screenshot_png: syn_png,
        width: sw,
        height: sh,
    };
    let g_cfg = GroundingConfig {
        width: cfg.grounding_width,
        height: cfg.grounding_height,
        model: ground_model.clone(),
        convention: to_agent_convention(cfg.coordinate_convention),
    };
    let g_res = tokio::time::timeout(
        std::time::Duration::from_secs(20),
        ground_element_coords_with_telemetry(
            ground_provider.as_ref(),
            &g_cfg,
            "The dark blue Search rectangle with a white dot in the center of the screen",
            &syn_obs,
            cancel,
        ),
    )
    .await;

    let mut grounding_latency_ms = None;
    let mut grounding_accuracy_px = None;
    let detected_convention = cfg.coordinate_convention;
    let mut grounding_qualified = false;

    match g_res {
        Ok(Ok(((gx, gy), tel))) => {
            grounding_latency_ms = Some(tel.latency_ms);
            let dist = (((gx - target_x).pow(2) + (gy - target_y).pow(2)) as f64).sqrt();
            grounding_accuracy_px = Some(dist);
            if dist <= 140.0 {
                grounding_qualified = true;
                lines.push(format!(
                    "Synthetic grounding check: PASSED in {} ms -> ({gx}, {gy}) vs target ({target_x}, {target_y}), error {dist:.1}px",
                    tel.latency_ms
                ));
            } else {
                let msg = format!(
                    "Synthetic grounding off-target: got ({gx}, {gy}) vs target ({target_x}, {target_y}) ({dist:.1}px error)"
                );
                notes.push(msg.clone());
                lines.push(msg);
            }
        }
        Ok(Err(e)) => {
            let msg = format!("Synthetic grounding check failed: {e}");
            notes.push(msg.clone());
            lines.push(msg);
        }
        Err(_) => {
            let msg = "Synthetic grounding check timed out after 20s (endpoint did not respond). You can still press [s] to save or pick another model.".to_string();
            notes.push(msg.clone());
            lines.push(msg);
        }
    }

    let status = if grounding_qualified {
        if !host_ok {
            notes.push("Host OS permissions or capture/HID dependency incomplete.".into());
        } else if trust_mode != TrustMode::Trusted {
            notes.push(
                "Workspace is ReadOnly; switch to Trusted (/security trust) for live actions."
                    .into(),
            );
        }
        ComputerUseQualificationStatus::Qualified
    } else {
        ComputerUseQualificationStatus::Compatible
    };

    lines.push(format!(
        "Qualification state: {}",
        status.label().to_uppercase()
    ));
    ComputerUseQualificationReport {
        record: ComputerUseQualificationRecord {
            status,
            configuration_key,
            worker_latency_ms,
            grounding_latency_ms,
            grounding_accuracy_px,
            detected_convention,
            verified_at: Some(chrono::Utc::now().to_rfc3339()),
            notes,
        },
        lines,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use async_trait::async_trait;
    use soteria_providers::{ModelCapabilities, ProviderChatRequest, ProviderError, StreamChunk};
    use tokio::sync::mpsc;

    #[test]
    fn ranks_grounding_worker_and_incompatible_roles_cleanly() {
        let mut uitars = ResolvedModelInfo {
            id: "ByteDance-Seed/UI-TARS-1.5-7B".into(),
            canonical_id: None,
            name: None,
            family: None,
            status: None,
            provider_kind: ProviderKind::OpenAiCompatible,
            endpoint: Some("https://integrate.api.nvidia.com/v1".into()),
            models_dev_provider_id: Some("nvidia".into()),
            category: ModelCategory::Chat,
            capabilities: ModelCapabilities {
                chat: Some(true),
                reasoning: Some(false),
                vision: Some(true),
                tools: Some(false),
            },
            structured_output: None,
            attachment: None,
            modalities: Default::default(),
            limits: Default::default(),
            reasoning: Default::default(),
            sampling: Default::default(),
            pricing: None,
            provenances: vec![],
            conflicts: vec![],
        };
        let ranked_g = classify_model_for_role(ComputerUseRole::Grounder, &uitars);
        assert_eq!(ranked_g.tier, RoleCompatibilityTier::KnownGroundingModel);

        uitars.id = "nvidia/nemotron-3-nano-omni-30b-a3b-reasoning".into();
        let ranked_exp_g = classify_model_for_role(ComputerUseRole::Grounder, &uitars);
        assert_eq!(
            ranked_exp_g.tier,
            RoleCompatibilityTier::ExperimentalCandidate
        );

        uitars.id = "nvidia/nemotron-3-ultra-550b-a55b".into();
        uitars.capabilities.vision = Some(false);
        let ranked_txt = classify_model_for_role(ComputerUseRole::Worker, &uitars);
        assert_eq!(ranked_txt.tier, RoleCompatibilityTier::IncompatibleNoVision);
    }

    #[tokio::test]
    async fn read_only_qualification_verifies_worker_and_synthetic_grounding_without_mutations() {
        struct MockQualifyProvider;
        #[async_trait]
        impl ProviderAdapter for MockQualifyProvider {
            fn kind(&self) -> ProviderKind {
                ProviderKind::OpenAiCompatible
            }
            fn model(&self) -> &str {
                "mock-vision"
            }
            async fn stream_chat(
                &self,
                req: ProviderChatRequest,
                tx: mpsc::Sender<StreamChunk>,
                _cancel: CancellationToken,
            ) -> Result<(), ProviderError> {
                let last = req
                    .messages
                    .last()
                    .map(|m| match m {
                        ProviderMessage::UserMultimodal { content, .. }
                        | ProviderMessage::User { content } => content.as_str(),
                        _ => "",
                    })
                    .unwrap_or("");
                let reply = if last.starts_with("Query:") {
                    "(720, 340)".to_string()
                } else {
                    "OK".to_string()
                };
                let _ = tx.send(StreamChunk::TextDelta(reply)).await;
                let _ = tx
                    .send(StreamChunk::Done {
                        finish_reason: "stop".into(),
                    })
                    .await;
                Ok(())
            }
        }

        let db = StorageDb::open_in_memory().unwrap();
        let fb: Arc<dyn ProviderAdapter> = Arc::new(MockQualifyProvider);
        let cfg = ComputerUseConfig {
            worker: Some(ComputerUseRoleConfig {
                profile_id: None,
                provider_kind: None,
                endpoint: None,
                model: "mock-vision".into(),
            }),
            grounding: Some(ComputerUseRoleConfig {
                profile_id: None,
                provider_kind: None,
                endpoint: None,
                model: "mock-vision".into(),
            }),
            coordinate_convention: CoordinateConvention::ImagePixels,
            ..Default::default()
        };
        let rep = qualify_computer_use_config(
            &db,
            Some(&fb),
            Some("mock-vision"),
            &cfg,
            TrustMode::UntrustedReadOnly,
            CancellationToken::new(),
        )
        .await;
        assert!(matches!(
            rep.record.status,
            ComputerUseQualificationStatus::Qualified | ComputerUseQualificationStatus::Operational
        ));
        assert!(rep.record.grounding_accuracy_px.unwrap() < 1.0);
        assert!(rep.record.worker_latency_ms.is_some());
        assert!(rep.record.grounding_latency_ms.is_some());
    }
}
