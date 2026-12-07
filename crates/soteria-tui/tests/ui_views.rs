//! Ratatui `TestBackend` verification across breakpoints (`80x24`, `120x30`, `160x45`, `241x63`),
//! Paper full-canvas background fill invariant, wrapped scroll bounds, exact hitboxes,
//! turn-grouped presentation, Markdown, and interactive overlays.

use ratatui::{Terminal, backend::TestBackend, style::Color};
use soteria_core::theme::SoteriaPaletteId;
use soteria_providers::ReasoningSupportStatus;
use soteria_security::trust::TrustMode;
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
    s.modal = ModalState::ContextInspector { report };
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
