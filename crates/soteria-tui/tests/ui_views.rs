//! Ratatui `TestBackend` verification across breakpoints (`80x24`, `120x30`, `160x45`, `241x63`),
//! Paper full-canvas background fill invariant, wrapped scroll bounds, exact hitboxes,
//! turn-grouped presentation, Markdown, and interactive overlays.

use ratatui::{Terminal, backend::TestBackend, style::Color};
use soteria_core::theme::SoteriaPaletteId;
use soteria_providers::ReasoningSupportStatus;
use soteria_security::trust::{PermissionMode, TrustMode};
use soteria_tui::{
    AppStateSnapshot, ComposerState, FocusTarget, HitRegions, ModalState, RatatuiTheme,
    TranscriptHit, TranscriptItem, render_app,
};
use soteria_workbench::{
    ContextDemandInputs, build_context_accounting_report, probe_host_capabilities,
};
use std::collections::HashSet;

fn base_state(palette: SoteriaPaletteId) -> AppStateSnapshot {
    AppStateSnapshot {
        theme: RatatuiTheme::from_palette(palette, false),
        force_read_only: false,
        trust_mode: TrustMode::Trusted,
        permission_mode: PermissionMode::Ask,
        workspace_name: "demo-ws".into(),
        cwd_display: "/tmp/demo-ws".into(),
        branch: Some("main".into()),
        provider_label: Some("configured".into()),
        reasoning: Default::default(),
        reasoning_status: ReasoningSupportStatus::Unsupported,
        effort_label: "effort:unavailable".into(),
        model_label: Some("gpt-4o".into()),
        transcript: Vec::new(),
        expanded_tools: HashSet::new(),
        expand_details: false,
        exit_hint: None,
        active_turn_id: None,
        active_turn_spinner: None,
        queued_prompts: Vec::new(),
        pending_steer: None,
        composer: ComposerState::new(),
        conversation_change: None,
        model_discovery: None,
        completion_index: 0,
        scroll_from_bottom: 0,
        focus: FocusTarget::Composer,
        modal: ModalState::None,
        ui_store: soteria_core::ui_protocol::UiLifecycleStore::new(),
        last_tokens: Some((1200, 145)),
        modal_tx: None,
        notice_tx: None,
    }
}

fn buffer_text(term: &Terminal<TestBackend>) -> String {
    let buf = term.backend().buffer();
    let mut out = String::new();
    for y in 0..buf.area.height {
        for x in 0..buf.area.width {
            out.push_str(buf[(x, y)].symbol());
        }
        out.push('\n');
    }
    out
}

#[test]
fn paper_theme_paints_every_cell_background_with_zero_default_dark_gaps() {
    for (w, h) in [(80, 24), (120, 30), (160, 45), (241, 63)] {
        let backend = TestBackend::new(w, h);
        let mut term = Terminal::new(backend).unwrap();
        let state = base_state(SoteriaPaletteId::Paper);
        let mut hits = HitRegions::default();
        term.draw(|f| render_app(f, &state, &mut hits)).unwrap();

        let buf = term.backend().buffer();
        for y in 0..h {
            for x in 0..w {
                let bg = buf[(x, y)].bg;
                assert_ne!(
                    bg,
                    Color::Reset,
                    "cell ({x},{y}) at {w}x{h} had Color::Reset gap on Paper theme"
                );
            }
        }
    }
}

#[test]
fn renders_all_cp7_overlays_without_panic_and_validates_text_content() {
    let backend = TestBackend::new(120, 35);
    let mut term = Terminal::new(backend).unwrap();
    let mut hits = HitRegions::default();

    // 1. Command Palette + autocomplete
    let mut s = base_state(SoteriaPaletteId::Lavender);
    s.composer.set_text("/au");
    term.draw(|f| render_app(f, &s, &mut hits)).unwrap();
    assert!(buffer_text(&term).contains("/audit"));

    s.composer.clear();
    s.modal = ModalState::CommandPalette {
        query: "theme".into(),
        selected_idx: 0,
    };
    term.draw(|f| render_app(f, &s, &mut hits)).unwrap();
    assert!(buffer_text(&term).contains("Command Palette"));
    assert!(buffer_text(&term).contains("/theme"));

    // 2. Theme Studio listing all 8 palettes
    s.modal = ModalState::ThemeStudio {
        saved_id: SoteriaPaletteId::Lavender,
        selected_idx: 2,
        palettes: SoteriaPaletteId::ALL.to_vec(),
    };
    term.draw(|f| render_app(f, &s, &mut hits)).unwrap();
    let txt = buffer_text(&term);
    assert!(txt.contains("Theme Studio"));
    assert!(txt.contains("Paper"));
    assert!(txt.contains("Obsidian"));
    assert!(txt.contains("Retro"));

    // 3. Context Inspector
    let report = build_context_accounting_report(
        "claude-sonnet-4-6",
        &ContextDemandInputs {
            system_prompt_tokens: 1200,
            conversation_history_tokens: 3400,
            ..Default::default()
        },
        Some((4810, 220)),
    );
    s.modal = ModalState::ContextInspector { report, scroll: 0 };
    term.draw(|f| render_app(f, &s, &mut hits)).unwrap();
    let ctxt = buffer_text(&term);
    assert!(ctxt.contains("4600 tok"));
    assert!(ctxt.contains("4810 in / 220 out"));

    // 4. Capabilities View & Config Drawer
    s.modal = ModalState::CapabilitiesView {
        report: probe_host_capabilities(),
        scroll: 0,
    };
    term.draw(|f| render_app(f, &s, &mut hits)).unwrap();
    assert!(buffer_text(&term).contains("Capabilities"));

    s.modal = ModalState::ConfigDrawer {
        filter: "trust".into(),
        searching: true,
        selected_idx: 0,
    };
    term.draw(|f| render_app(f, &s, &mut hits)).unwrap();
    assert!(!buffer_text(&term).contains("trust_mode"));

    // 5. Help & Conversation
    s.modal = ModalState::None;
    s.transcript.push(TranscriptItem::User {
        text: "Audit".into(),
    });
    s.transcript.push(TranscriptItem::Assistant {
        turn_id: Some("t1".into()),
        text: "**bold** and `code`".into(),
        thinking: None,
        thinking_expanded: false,
    });
    term.draw(|f| render_app(f, &s, &mut hits)).unwrap();
    assert!(buffer_text(&term).contains("bold and code"));
}

#[test]
fn wrapped_transcript_bottom_is_always_reachable_and_hitboxes_match_rendered_rows() {
    let mut s = base_state(SoteriaPaletteId::Obsidian);
    s.transcript.push(TranscriptItem::User {
        text: "Analyze workspace".into(),
    });
    // Many wrapped lines before tool event, then final marker at very end.
    let long_prose = (0..18)
        .map(|i| format!("Paragraph {i}: {}", "word ".repeat(30)))
        .collect::<Vec<_>>()
        .join("\n\n");
    s.transcript.push(TranscriptItem::Assistant {
        turn_id: Some("turn-1".into()),
        text: long_prose,
        thinking: None,
        thinking_expanded: false,
    });
    s.transcript.push(TranscriptItem::ToolEvent {
        turn_id: Some("turn-1".into()),
        tool_use_id: "tu_read_1".into(),
        tool_name: "Read".into(),
        summary: "Cargo.toml".into(),
        arguments: None,
        progress_lines: Vec::new(),
        approval_note: None,
        duration_ms: None,
        started_at: None,
        detail: Some("1 | [workspace]".into()),
        status_glyph: '✓',
        is_error: false,
        is_running: false,
        expanded: false,
        streaming_chars: 0,
    });
    s.transcript.push(TranscriptItem::ToolEvent {
        turn_id: Some("turn-1".into()),
        tool_use_id: "tu_grep_2".into(),
        tool_name: "Grep".into(),
        summary: "4 matches".into(),
        arguments: None,
        progress_lines: Vec::new(),
        approval_note: None,
        duration_ms: None,
        started_at: None,
        detail: Some("crates/soteria-tui/src/app.rs:1".into()),
        status_glyph: '✓',
        is_error: false,
        is_running: false,
        expanded: false,
        streaming_chars: 0,
    });
    s.transcript.push(TranscriptItem::Assistant {
        turn_id: Some("turn-1".into()),
        text: "FINAL_BOTTOM_SENTINEL_MARKER".into(),
        thinking: None,
        thinking_expanded: false,
    });

    for (w, h) in [(80, 24), (120, 30), (160, 45), (241, 63)] {
        let backend = TestBackend::new(w, h);
        let mut term = Terminal::new(backend).unwrap();
        let mut hits = HitRegions::default();
        s.scroll_from_bottom = 0;
        term.draw(|f| render_app(f, &s, &mut hits)).unwrap();
        let txt = buffer_text(&term);
        assert!(
            txt.contains("FINAL_BOTTOM_SENTINEL_MARKER"),
            "newest response unreachable at {w}x{h}"
        );
        // Long turn scrolls the initial header off-screen, and grouped turn must never repeat "soteria" per tool.
        assert!(
            txt.lines().filter(|l| l.trim() == "soteria").count() <= 1,
            "unexpected repeated soteria headings at {w}x{h}"
        );

        let buf = term.backend().buffer();
        for (rect, hit) in &hits.transcript_hits {
            if let TranscriptHit::Tool(id) = hit {
                let mut row_txt = String::new();
                for x in rect.x..rect.x + rect.width {
                    row_txt.push_str(buf[(x, rect.y)].symbol());
                }
                if id == "tu_read_1" {
                    assert!(row_txt.contains("Read"), "hitbox row mismatch: {row_txt:?}");
                } else if id == "tu_grep_2" {
                    assert!(row_txt.contains("Grep"), "hitbox row mismatch: {row_txt:?}");
                }
            }
        }
    }

    // Short multi-tool turn fits entirely on screen and displays exactly one "soteria" turn header.
    let mut short = base_state(SoteriaPaletteId::Obsidian);
    short.transcript.push(TranscriptItem::User {
        text: "Check".into(),
    });
    short.transcript.push(TranscriptItem::Assistant {
        turn_id: Some("t-short".into()),
        text: String::new(),
        thinking: None,
        thinking_expanded: false,
    });
    short.transcript.push(TranscriptItem::ToolEvent {
        turn_id: Some("t-short".into()),
        tool_use_id: "tu1".into(),
        tool_name: "Read".into(),
        summary: "a.rs".into(),
        arguments: None,
        progress_lines: Vec::new(),
        approval_note: None,
        duration_ms: None,
        started_at: None,
        detail: None,
        status_glyph: '✓',
        is_error: false,
        is_running: false,
        expanded: false,
        streaming_chars: 0,
    });
    short.transcript.push(TranscriptItem::ToolEvent {
        turn_id: Some("t-short".into()),
        tool_use_id: "tu2".into(),
        tool_name: "Grep".into(),
        summary: "2 matches".into(),
        arguments: None,
        progress_lines: Vec::new(),
        approval_note: None,
        duration_ms: None,
        started_at: None,
        detail: None,
        status_glyph: '✓',
        is_error: false,
        is_running: false,
        expanded: false,
        streaming_chars: 0,
    });
    short.transcript.push(TranscriptItem::Assistant {
        turn_id: Some("t-short".into()),
        text: "Done.".into(),
        thinking: None,
        thinking_expanded: false,
    });
    let backend = TestBackend::new(100, 28);
    let mut term = Terminal::new(backend).unwrap();
    let mut hits = HitRegions::default();
    term.draw(|f| render_app(f, &short, &mut hits)).unwrap();
    let stxt = buffer_text(&term);
    assert_eq!(stxt.lines().filter(|l| l.trim() == "soteria").count(), 1);
}

#[test]
fn part_d_user_bg_wrapped_highlighting_and_ctrl_o_nested_tool_progress() {
    for palette in [SoteriaPaletteId::Lavender, SoteriaPaletteId::Paper] {
        let mut s = base_state(palette);
        let expected_user_bg = RatatuiTheme::from_palette(palette, false).user_bg;
        assert_ne!(
            expected_user_bg,
            RatatuiTheme::from_palette(palette, false).bg,
            "user_bg must be visibly distinct from canvas bg for {palette:?}"
        );
        s.transcript.push(TranscriptItem::User {
            text: "First wrapped line with plenty of content that wraps past fifty columns easily\nSecond paragraph line".into(),
        });
        s.transcript.push(TranscriptItem::ToolEvent {
            turn_id: Some("t-cu".into()),
            tool_use_id: "cu-1".into(),
            tool_name: "ComputerUse".into(),
            summary: "ComputerUse DONE (2 step(s))".into(),
            arguments: Some("{\"instruction\":\"open chrome\"}".into()),
            progress_lines: vec![
                "Step 1: ground(click_at) — coords=(668, 344)".into(),
                "Step 2: verify(done)".into(),
            ],
            approval_note: Some("Approved by user".into()),
            duration_ms: Some(1420),
            started_at: None,
            detail: Some("Task finished cleanly".into()),
            status_glyph: '✓',
            is_error: false,
            is_running: false,
            expanded: false,
            streaming_chars: 0,
        });

        let mut term = Terminal::new(TestBackend::new(60, 26)).unwrap();
        let mut hits = HitRegions::default();
        term.draw(|f| render_app(f, &s, &mut hits)).unwrap();
        let collapsed = buffer_text(&term);
        assert!(collapsed.contains("ComputerUse"));
        assert!(collapsed.contains("2 step(s)"));
        assert!(!collapsed.contains("open chrome"));
        assert!(!collapsed.contains("coords=(668, 344)"));

        // Verify wrapped user rows carry `expected_user_bg` across trailing columns too.
        let buf = term.backend().buffer();
        let mut found_user_bg = 0usize;
        for y in 0..26u16 {
            let cell = &buf[(50, y)];
            if cell.bg == expected_user_bg {
                found_user_bg += 1;
            }
        }
        assert!(
            found_user_bg >= 3,
            "wrapped user lines should keep subtle highlight background across wrapped width for {palette:?}"
        );

        // Ctrl+O expands arguments, approval/meta, nested steps, and output universally.
        s.expand_details = true;
        let mut hits2 = HitRegions::default();
        term.draw(|f| render_app(f, &s, &mut hits2)).unwrap();
        let expanded = buffer_text(&term);
        assert!(expanded.contains("instruction: open chrome"));
        assert!(expanded.contains("open chrome"));
        assert!(expanded.contains("Approved by user"));
        assert!(expanded.contains("elapsed=1420ms"));
        assert!(expanded.contains("Progress"));
        assert!(expanded.contains("coords=(668, 344)"));
        assert!(expanded.contains("Task finished cleanly"));
    }
}

#[test]
fn part_b_guided_computer_use_setup_wizard_renders_candidates_and_qualification() {
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    use soteria_runtime::{
        AgentSessionRuntime,
        computer_use::{
            ComputerUseQualificationReport, ComputerUseRole, RankedRoleCandidate,
            RoleCompatibilityTier,
        },
    };
    use soteria_storage::{
        ComputerUseQualificationRecord, ComputerUseQualificationStatus, CoordinateConvention,
        StorageDb,
    };
    use soteria_tui::management::{ManagementModal, ManagementTab, SetupStep, key};

    let root = std::env::temp_dir().join(format!(
        "soteria-cu-wizard-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let ws = root.join("ws");
    let cfg = root.join("cfg");
    std::fs::create_dir_all(&ws).unwrap();
    let db = StorageDb::open_in_dir(&cfg).unwrap();
    let rt = AgentSessionRuntime::new(db);
    let session = rt.create_session(&ws, TrustMode::ReadOnly, None).unwrap();

    let mut modal = ManagementModal::new(ManagementTab::ComputerUse, &session);
    modal.start_setup(&session);
    assert!(modal.setup.is_some());

    let mut s = base_state(SoteriaPaletteId::Obsidian);
    s.modal = ModalState::Management(Box::new(modal));

    let mut term = Terminal::new(TestBackend::new(112, 34)).unwrap();
    let mut hits = HitRegions::default();
    term.draw(|f| render_app(f, &s, &mut hits)).unwrap();
    let step1 = buffer_text(&term);
    assert!(step1.contains("Step 1/6"));
    assert!(step1.contains("Ollama"));

    // Advance wizard through candidate ranking -> grounding -> reflection/coords -> qualification -> save.
    if let ModalState::Management(m) = &mut s.modal {
        let wiz = m.setup.as_mut().unwrap();
        wiz.step = SetupStep::WorkerModel;
        m.finish_setup_candidates(
            ComputerUseRole::Worker,
            Ok(vec![RankedRoleCandidate {
                id: "moonshotai/kimi-k2.5".into(),
                tier: RoleCompatibilityTier::KnownWorkerCandidate,
                reason: "vision+reasoning planner".into(),
                context_window: Some(262_144),
            }]),
        );
    }
    term.draw(|f| render_app(f, &s, &mut hits)).unwrap();
    let step2 = buffer_text(&term);
    assert!(step2.contains("WORKER-VISION"));
    assert!(step2.contains("moonshotai/kimi-k2.5"));

    // Select Worker model -> moves to GroundingSource
    key(
        &mut s,
        &session,
        KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE),
    );
    if let ModalState::Management(m) = &mut s.modal {
        let wiz = m.setup.as_mut().unwrap();
        assert_eq!(wiz.step, SetupStep::GroundingSource);
        wiz.step = SetupStep::GroundingModel;
        m.finish_setup_candidates(
            ComputerUseRole::Grounder,
            Ok(vec![RankedRoleCandidate {
                id: "nvidia/nemotron-3-nano-omni-30b-a3b-reasoning".into(),
                tier: RoleCompatibilityTier::ExperimentalCandidate,
                reason: "NVIDIA multimodal experimental grounder".into(),
                context_window: Some(256_000),
            }]),
        );
    }
    term.draw(|f| render_app(f, &s, &mut hits)).unwrap();
    let step4 = buffer_text(&term);
    assert!(step4.contains("EXPERIMENTAL"));
    assert!(step4.contains("nemotron-3-nano-omni-30b-a3b-reasoning"));

    // Select Grounder model -> ReflectionAndCoords
    key(
        &mut s,
        &session,
        KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE),
    );
    if let ModalState::Management(m) = &mut s.modal {
        assert_eq!(
            m.setup.as_ref().unwrap().step,
            SetupStep::ReflectionAndCoords
        );
        let wiz = m.setup.as_mut().unwrap();
        wiz.step = SetupStep::QualifyAndSave;
        let configuration_key = session.computer_use_qualification_key(&wiz.draft);
        m.finish_setup_qualification(
            &session,
            ComputerUseQualificationReport {
                record: ComputerUseQualificationRecord {
                    status: ComputerUseQualificationStatus::Qualified,
                    configuration_key,
                    worker_latency_ms: Some(120),
                    grounding_latency_ms: Some(95),
                    grounding_accuracy_px: Some(0.5),
                    detected_convention: CoordinateConvention::Normalized1000,
                    verified_at: Some("2026-12-07T00:00:00Z".into()),
                    notes: vec!["Synthetic target passed".into()],
                },
                lines: vec!["Grounding error: 0.5px (Normalized1000)".into()],
            },
        );
    }
    term.draw(|f| render_app(f, &s, &mut hits)).unwrap();
    let step6 = buffer_text(&term);
    assert!(step6.contains("Step 6/6"));
    assert!(step6.contains("qualified"));
    assert!(step6.contains("0.5px"));

    // Long reports must scroll independently of the three final actions.
    if let ModalState::Management(m) = &mut s.modal {
        let wiz = m.setup.as_mut().unwrap();
        wiz.qual_report
            .as_mut()
            .unwrap()
            .lines
            .extend((1..=20).map(|i| format!("Synthetic check {i}")));
    }
    let mut small = Terminal::new(TestBackend::new(64, 20)).unwrap();
    small.draw(|f| render_app(f, &s, &mut hits)).unwrap();
    assert!(hits.modal_max_scroll.unwrap() > 0);
    assert!(buffer_text(&small).contains("› Run read-only qualification"));
    for _ in 0..10 {
        key(
            &mut s,
            &session,
            KeyEvent::new(KeyCode::PageDown, KeyModifiers::NONE),
        );
    }
    small.draw(|f| render_app(f, &s, &mut hits)).unwrap();
    let end = buffer_text(&small);
    assert!(
        end.contains("Synthetic check 20") && end.contains("Save ComputerUse configuration"),
        "{end}"
    );

    // Save with 's' -> persists independent roles + qualification status into SQLite.
    key(
        &mut s,
        &session,
        KeyEvent::new(KeyCode::Char('s'), KeyModifiers::NONE),
    );
    let persisted = session.computer_use_config();
    assert_eq!(
        persisted.worker.as_ref().unwrap().model,
        "moonshotai/kimi-k2.5"
    );
    assert_eq!(
        persisted.grounding.as_ref().unwrap().model,
        "nvidia/nemotron-3-nano-omni-30b-a3b-reasoning"
    );
    assert_eq!(
        persisted.qualification.unwrap().status,
        ComputerUseQualificationStatus::Qualified
    );

    // Quick follow-chat option clears pinned worker/grounding immediately.
    if let ModalState::Management(m) = &mut s.modal {
        m.start_setup(&session);
    }
    term.draw(|f| render_app(f, &s, &mut hits)).unwrap();
    assert!(buffer_text(&term).contains("Follow active chat model"));
    key(
        &mut s,
        &session,
        KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE),
    );
    let reset = session.computer_use_config();
    assert!(reset.worker.is_none());
    assert!(reset.grounding.is_none());

    // Pressing 's' on Step 6 while qualification is still loading saves and exits.
    if let ModalState::Management(m) = &mut s.modal {
        m.start_setup(&session);
        let wiz = m.setup.as_mut().unwrap();
        wiz.step = SetupStep::QualifyAndSave;
        wiz.loading = true;
    }
    key(
        &mut s,
        &session,
        KeyEvent::new(KeyCode::Char('s'), KeyModifiers::NONE),
    );
    if let ModalState::Management(m) = &s.modal {
        assert!(m.setup.is_none());
    }
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn setup_wizard_scroll_keeps_far_selection_visible_and_live_preview_renders() {
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    use soteria_providers::{
        DiscoveredModel, ModelCapabilities, ModelCategory, ProviderKind, ReasoningSupportStatus,
    };
    use soteria_runtime::{
        AgentSessionRuntime,
        computer_use::{ComputerUseRole, RankedRoleCandidate, RoleCompatibilityTier},
    };
    use soteria_storage::{ComputerUseRoleConfig, StorageDb};
    use soteria_tui::management::{ManagementModal, ManagementTab, SetupStep, key};
    use soteria_tui::model_picker::ModelPicker;

    let root = std::env::temp_dir().join(format!(
        "soteria-ui-scroll-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let db = StorageDb::open_in_dir(&root).unwrap();
    let rt = AgentSessionRuntime::new(db);
    let session = rt.create_session(&root, TrustMode::Trusted, None).unwrap();

    let mut s = base_state(SoteriaPaletteId::Obsidian);
    let mut modal = ManagementModal::new(ManagementTab::ComputerUse, &session);
    modal.start_setup(&session);
    if let Some(wiz) = &mut modal.setup {
        wiz.draft.worker = Some(ComputerUseRoleConfig {
            profile_id: None,
            provider_kind: Some("openai".into()),
            endpoint: Some("https://integrate.api.nvidia.com/v1".into()),
            model: String::new(),
        });
        wiz.step = SetupStep::WorkerModel;
    }
    let many_candidates: Vec<RankedRoleCandidate> = (0..45)
        .map(|i| RankedRoleCandidate {
            id: format!("org/model-candidate-{i:02}"),
            tier: RoleCompatibilityTier::KnownWorkerCandidate,
            reason: "vision+tools planner".into(),
            context_window: Some(131_072),
        })
        .collect();
    modal.finish_setup_candidates(ComputerUseRole::Worker, Ok(many_candidates));
    s.modal = ModalState::Management(Box::new(modal));

    let backend = TestBackend::new(110, 26);
    let mut term = Terminal::new(backend).unwrap();
    let mut hits = HitRegions::default();

    // Scroll down via PageDown x4 to index 32 — selected item must remain visible in viewport!
    for _ in 0..4 {
        key(
            &mut s,
            &session,
            KeyEvent::new(KeyCode::PageDown, KeyModifiers::NONE),
        );
    }
    if let ModalState::Management(m) = &s.modal {
        assert_eq!(m.setup.as_ref().unwrap().model_idx, 32);
    }
    term.draw(|f| render_app(f, &s, &mut hits)).unwrap();
    let wizard_txt = buffer_text(&term);
    assert!(
        wizard_txt.contains("org/model-candidate-32"),
        "expected scrolled selected model-candidate-32 in buffer:\n{wizard_txt}"
    );
    assert!(
        wizard_txt.contains("Showing "),
        "expected scroll indicator footer in wizard:\n{wizard_txt}"
    );

    // Verify ModelPicker renders CTX & column headers cleanly
    let picker = ModelPicker {
        models: vec![DiscoveredModel {
            id: "stepfun-ai/step-5-preview".into(),
            provider: ProviderKind::OpenAiCompatible,
            category: ModelCategory::Chat,
            capabilities: ModelCapabilities {
                chat: Some(true),
                reasoning: Some(true),
                vision: Some(true),
                tools: Some(true),
            },
            context_window: Some(1_048_576),
            reasoning_support: ReasoningSupportStatus::Supported,
            metadata_source: "models.dev",
        }],
        ..Default::default()
    };
    s.modal = ModalState::ModelPicker(picker);
    term.draw(|f| render_app(f, &s, &mut hits)).unwrap();
    let picker_txt = buffer_text(&term);
    assert!(picker_txt.contains("MODEL"));
    assert!(picker_txt.contains("1.0M"));
    assert!(picker_txt.contains("stepfun-ai/step-5-preview"));

    // Verify running ComputerUse renders Live Preview strip
    s.modal = ModalState::None;
    s.transcript.push(TranscriptItem::ToolEvent {
        turn_id: Some("t-cu".into()),
        tool_use_id: "tu-cu".into(),
        tool_name: "ComputerUse".into(),
        summary: "agent-browser [background]".into(),
        arguments: None,
        progress_lines: vec![
            "target=agent-browser | channel=AgentBrowser | mode=background".into(),
            "Step 1/8: Type(\"soteria\", enter=True)".into(),
        ],
        approval_note: None,
        duration_ms: None,
        started_at: None,
        detail: None,
        status_glyph: '⠋',
        is_error: false,
        is_running: true,
        expanded: false,
        streaming_chars: 0,
    });
    term.draw(|f| render_app(f, &s, &mut hits)).unwrap();
    let cu_txt = buffer_text(&term);
    assert!(
        cu_txt.contains("Live Preview"),
        "missing Live Preview:\n{cu_txt}"
    );
    assert!(cu_txt.contains("Type(\"soteria\", enter=True)"));

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn permission_modes_and_long_approvals_stay_reviewable() {
    use soteria_core::workbench::ExecutionTier;
    use soteria_security::approval::build_structured_approval_request;
    for (width, height) in [(60, 20), (80, 24), (120, 30)] {
        let mut state = base_state(SoteriaPaletteId::Obsidian);
        let mut term = Terminal::new(TestBackend::new(width, height)).unwrap();
        let mut hits = HitRegions::default();
        state.force_read_only = true;
        state.trust_mode = TrustMode::ReadOnly;
        state.permission_mode = PermissionMode::ReadOnly;
        state.modal = ModalState::PermissionsPicker {
            selected: 0,
            grants: vec![],
        };
        term.draw(|f| render_app(f, &state, &mut hits)).unwrap();
        let text = buffer_text(&term);
        for label in [
            "Read-only",
            "Tool grants · none",
            "[locked] Ask every time",
            "Allow edits for session",
            "Full access (workspace)",
        ] {
            assert!(text.contains(label), "{text}");
        }
        assert_eq!(hits.modal_buttons.len(), 4);

        let approval = build_structured_approval_request(
            "r",
            "s",
            "Bash",
            "t",
            &serde_json::json!({"command":format!("echo {} end-of-command","x".repeat(1250))}),
            Some("/tmp"),
            ExecutionTier::Host,
            None,
        );
        for scroll in [0, 1000] {
            state.modal = ModalState::Approval {
                request: Box::new(approval.clone()),
                selected_idx: 2,
                scroll,
            };
            term.draw(|f| render_app(f, &state, &mut hits)).unwrap();
            let text = buffer_text(&term);
            assert!(text.contains("PgUp/PgDn"), "{text}");
            assert!(text.contains("› Allow routine Bash for session"), "{text}");
            assert_eq!(hits.modal_buttons.len(), 3);
            assert!(hits.modal_buttons.windows(2).all(|r| r[0].0.y < r[1].0.y));
            if scroll == 0 {
                assert!(text.contains("Execute Bash"))
            } else {
                assert!(text.contains("Reversible"), "{text}")
            }
        }
    }
}

#[test]
fn long_model_lists_keep_focus_and_active_model_distinct_across_themes() {
    use ratatui::style::Modifier;
    use soteria_providers::{DiscoveredModel, ModelCapabilities, ModelCategory, ProviderKind};
    use soteria_tui::model_picker::ModelPicker;
    let models = (0..40)
        .map(|i| DiscoveredModel {
            id: format!("demo-{i}"),
            provider: ProviderKind::OpenAiCompatible,
            category: ModelCategory::Chat,
            capabilities: ModelCapabilities {
                chat: Some(true),
                vision: Some(true),
                tools: None,
                reasoning: Some(false),
            },
            context_window: Some(128000),
            reasoning_support: ReasoningSupportStatus::Unsupported,
            metadata_source: "fixture",
        })
        .collect::<Vec<_>>();
    for (palette, mono) in SoteriaPaletteId::ALL
        .into_iter()
        .map(|p| (p, false))
        .chain([(SoteriaPaletteId::Paper, true)])
    {
        let mut state = base_state(palette);
        state.theme = RatatuiTheme::from_palette(palette, mono);
        state.model_label = Some("demo-38".into());
        state.modal = ModalState::ModelPicker(ModelPicker {
            models: models.clone(),
            selected: 39,
            ..Default::default()
        });
        for (w, h) in [(52, 16), (64, 20), (80, 24), (112, 34), (160, 45)] {
            let mut term = Terminal::new(TestBackend::new(w, h)).unwrap();
            let mut hits = HitRegions::default();
            term.draw(|f| render_app(f, &state, &mut hits)).unwrap();
            let text = buffer_text(&term);
            for s in ["● demo-38", "›   demo-39", "40 / 40", "Esc Close", "128k"] {
                assert!(text.contains(s), "{s} at {w}x{h}\n{text}");
            }
            if w >= 80 {
                assert!(text.contains("VISION  TOOLS   REASONING"), "{text}")
            }
            assert!(hits.modal_buttons.len() < 40);
            let &(rect, idx) = hits.modal_buttons.last().unwrap();
            assert_eq!(idx, 39);
            assert!(rect.right() <= w && rect.bottom() <= h);
            let buf = term.backend().buffer();
            assert_eq!(buf[(rect.x + 1, rect.y)].symbol(), "›");
            for x in [rect.x, rect.right() - 1] {
                let cell = &buf[(x, rect.y)];
                if mono {
                    assert!(cell.modifier.contains(Modifier::REVERSED));
                } else {
                    assert_eq!(cell.bg, state.theme.selection);
                }
            }
            assert!(hits.model_tabs.iter().any(|(_, v)| v.is_none()));
        }
    }
}

#[test]
fn command_search_handles_empty_results_and_clears_stale_mouse_regions() {
    let mut term = Terminal::new(TestBackend::new(64, 20)).unwrap();
    let mut s = base_state(SoteriaPaletteId::Jade);
    let mut hits = HitRegions::default();
    s.composer.set_text("/");
    s.completion_index = 15;
    term.draw(|f| render_app(f, &s, &mut hits)).unwrap();
    assert_eq!(hits.command_rows.len(), 6);
    let buf = term.backend().buffer();
    let (r, _) = hits
        .command_rows
        .iter()
        .find(|(r, _)| buf[(r.x + 1, r.y)].symbol() == "›")
        .unwrap();
    assert_eq!(buf[(r.x + 3, r.y)].symbol(), "/");
    let query = format!("{}end", "東京".repeat(32));
    s.modal = ModalState::CommandPalette {
        query,
        selected_idx: 0,
    };
    term.draw(|f| render_app(f, &s, &mut hits)).unwrap();
    let text = buffer_text(&term);
    assert!(
        text.contains("No matching commands") && text.contains("end▏"),
        "{text}"
    );
    assert!(hits.command_rows.is_empty() && hits.composer.is_none());
    s.modal = ModalState::CommandPalette {
        query: "/theme".into(),
        selected_idx: 0,
    };
    term.draw(|f| render_app(f, &s, &mut hits)).unwrap();
    assert_eq!(hits.command_rows.len(), 1);
    assert_eq!(hits.command_rows[0].1, "/theme");
}

#[test]
fn management_masks_token_prompts_and_disables_background_clicks() {
    use soteria_tui::management::{ManagementModal, ManagementTab, PromptKind};
    let mut term = Terminal::new(TestBackend::new(80, 24)).unwrap();
    let mut state = base_state(SoteriaPaletteId::Paper);
    let mut hits = HitRegions::default();
    for (tab, kind) in [
        (
            ManagementTab::Mcp,
            PromptKind::McpToken {
                name: "server".into(),
            },
        ),
        (
            ManagementTab::Connectors,
            PromptKind::ConnectorToken {
                id: "connector".into(),
            },
        ),
    ] {
        state.modal = ModalState::Management(Box::new(ManagementModal {
            tab,
            selected: 0,
            status: String::new(),
            prompt: Some((kind, "fixture_only_value".into())),
            snapshot: Default::default(),
            setup: None,
        }));
        term.draw(|f| render_app(f, &state, &mut hits)).unwrap();
        let screen = buffer_text(&term);
        assert!(screen.contains("••••••••") && !screen.contains("fixture_only_value"));
        assert!(hits.management_tabs.is_empty() && hits.modal_buttons.is_empty());
    }
}
