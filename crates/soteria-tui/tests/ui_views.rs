//! CP7 Ratatui `TestBackend` verification across breakpoints (`80x24`, `120x35`, `160x45`),
//! Paper full-canvas background fill invariant, and all interactive overlays.

use ratatui::{Terminal, backend::TestBackend, style::Color};
use soteria_core::theme::SoteriaPaletteId;
use soteria_security::trust::TrustMode;
use soteria_tui::{
    AppStateSnapshot, FocusTarget, HitRegions, ModalState, RatatuiTheme, TranscriptItem, render_app,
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
        model_label: Some("gpt-4o".into()),
        transcript: Vec::new(),
        expanded_tools: HashSet::new(),
        expand_details: false,
        active_turn_spinner: None,
        input: String::new(),
        conversation_change: None,
        model_discovery: None,
        completion_index: 0,
        input_cursor_cols: 0,
        scroll_from_bottom: 0,
        focus: FocusTarget::Composer,
        modal: ModalState::None,
        last_tokens: Some((1200, 145)),
        modal_tx: None,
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
    for (w, h) in [(80, 24), (120, 35), (160, 45)] {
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
    s.input = "/au".into();
    term.draw(|f| render_app(f, &s, &mut hits)).unwrap();
    assert!(buffer_text(&term).contains("/audit"));

    s.input.clear();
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
    };
    term.draw(|f| render_app(f, &s, &mut hits)).unwrap();
    assert!(buffer_text(&term).contains("Host Capabilities"));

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
        text: "**bold** and `code`".into(),
        thinking: None,
    });
    term.draw(|f| render_app(f, &s, &mut hits)).unwrap();
    assert!(buffer_text(&term).contains("bold and code"));
}
