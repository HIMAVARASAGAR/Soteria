use super::*;
#[cfg(target_os = "macos")]
use tokio::io::{AsyncReadExt, AsyncWriteExt};

#[test]
fn request_scope_and_typed_operations_are_closed() {
    let c = Controller::default();
    assert!(c.approval("click", &json!({"element":0})).is_err());
    assert!(
        c.approval(
            "observe",
            &json!({"target_app":"com.apple.TextEdit","url":"file:///etc/hosts"})
        )
        .is_err()
    );
    for url in [
        "file:///tmp/foo",
        "data:text/plain,hello",
        "https://name:pw@example.org",
        "http://10.1.1.2",
        "https://169.254.169.254",
    ] {
        assert!(browser::destination(url).is_err(), "{url}");
    }
    let tools = specs().collect::<Vec<_>>();
    assert_eq!(tools.len(), 9);
    for args in [
        json!({"element":1,"view_id":"123","javascript":"alert(1)"}),
        json!({"element":"1","view_id":"123"}),
    ] {
        assert!(
            crate::session::validate_tool_call_arguments(&tools, "computer_click", &args).is_err()
        )
    }
}

#[test]
fn native_input_requires_exact_opt_in_and_a_supported_element() {
    let view: View = serde_json::from_value(json!({
        "title":"Draft","width":800,"height":600,
        "elements":[{"uid":"private-id","role":"AXTextField","rect":[4,3,60,22],
        "enabled":true,"actions":["type"],"label":"Name","value":"private-value"}]
    }))
    .unwrap();
    assert!(!view.public().to_string().contains("private"));
    let mut c = Controller {
        target: "com.example.Test".into(),
        id: "one".into(),
        view: Some(view),
        ..Default::default()
    };
    let args = json!({"view_id":"one","element":0,"text":"Sam"});
    assert!(c.approval("type", &args).is_err());
    c.control.push("com.example".into());
    assert!(c.approval("type", &args).is_err());
    c.control.push("com.example.Test".into());
    let detail = c.approval("type", &args).unwrap().unwrap();
    assert!(detail["control_reason"].as_str().unwrap().contains("Sam"));
    assert!(c.approval("click", &args).is_ok());
    assert!(
        c.approval("click", &json!({"view_id":"one","x":120,"y":80}))
            .is_ok()
    );
    assert!(
        c.approval("click", &json!({"view_id":"one","x":800,"y":80}))
            .is_err()
    );
    c.view.as_mut().unwrap().elements[0].enabled = false;
    assert!(c.approval("click", &args).is_err());
    c.view.as_mut().unwrap().elements[0].enabled = true;
    let mut invalid = args;
    for value in ["control\nline".to_owned(), "x".repeat(513)] {
        invalid["text"] = value.into();
        assert!(c.approval("type", &invalid).is_err());
    }
    c.reset();
    assert!(c.approval("type", &invalid).is_err());

    // Wildcard "*" desktop control (Wingman / Soteria.app) enables cross-app native input
    // and friendly human app name resolution without requiring --control-app CLI flags.
    assert_eq!(resolve_app_target("Safari").unwrap(), "com.apple.Safari");
    assert_eq!(
        resolve_app_target("Apple Notes").unwrap(),
        "com.apple.Notes"
    );
    assert_eq!(resolve_app_target("desktop").unwrap(), "desktop");
    assert!(resolve_app_target("Soteria").is_err());

    let view2: View = serde_json::from_value(json!({
        "title":"Notes","width":900,"height":700,
        "elements":[{"uid":"n1","role":"AXButton","rect":[20,30,80,28],
        "enabled":true,"actions":["click"],"label":"New Note","value":null}]
    }))
    .unwrap();
    let wingman = Controller {
        target: "com.apple.Notes".into(),
        id: "v2".into(),
        view: Some(view2.clone()),
        control: vec!["*".into()],
        operating_mode: WingmanOperatingMode::SecondCursor,
        ..Default::default()
    };
    assert!(
        wingman
            .approval("click", &json!({"view_id":"v2","element":0}))
            .unwrap()
            .is_some()
    );
    assert!(
        wingman
            .approval(
                "annotate",
                &json!({"kind":"highlight","view_id":"v2","element":0,"label":"Click New Note"})
            )
            .unwrap()
            .is_none()
    );

    // Guide and Dry-Run modes convert click/type intents into non-mutating visual guidance without requiring mutation approval.
    assert_eq!(
        WingmanOperatingMode::from_wire(Some("guide"), true),
        WingmanOperatingMode::Guide
    );
    assert_eq!(
        WingmanOperatingMode::from_wire(Some("dry_run"), true),
        WingmanOperatingMode::DryRun
    );
    assert_eq!(
        WingmanOperatingMode::from_wire(Some("drive"), true),
        WingmanOperatingMode::Drive
    );
    assert!(!WingmanOperatingMode::Drive.prefer_background());
    assert!(WingmanOperatingMode::SecondCursor.prefer_background());
    for non_mut in [WingmanOperatingMode::Guide, WingmanOperatingMode::DryRun] {
        let guide_ctrl = Controller {
            target: "com.apple.Notes".into(),
            id: "v2".into(),
            view: Some(view2.clone()),
            control: Vec::new(),
            operating_mode: non_mut,
            ..Default::default()
        };
        assert!(
            guide_ctrl
                .approval("click", &json!({"view_id":"v2","element":0}))
                .unwrap()
                .is_none()
        );
    }

    // 1-Step Wingman Fast-Path: allows direct target_app + label / key / text actions without a prior observe round-trip,
    // while keeping closed-world failure when control_apps is empty.
    let fast_wingman = Controller::for_wingman(vec!["*".into()]);
    let fast_click = fast_wingman
        .approval("click", &json!({"target_app":"Notes","label":"New Note"}))
        .unwrap()
        .unwrap();
    assert_eq!(fast_click["target_app"], "com.apple.Notes");
    assert!(
        fast_click["control_reason"]
            .as_str()
            .unwrap()
            .contains("New Note")
    );
    assert!(
        fast_wingman
            .approval("click", &json!({"target_app":"Notes"}))
            .is_err(),
        "click without label, element, or (x, y) must be rejected"
    );
    let fast_type = fast_wingman
        .approval(
            "type",
            &json!({"target_app":"Safari","label":"Search","text":"rust async","enter":true}),
        )
        .unwrap()
        .unwrap();
    assert_eq!(fast_type["target_app"], "com.apple.Safari");
    assert_eq!(view2.resolve_label_for_op("new note", "click").unwrap(), 0);
    assert_eq!(view2.resolve_label_for_op("New", "click").unwrap(), 0);
    assert!(view2.resolve_label_for_op("Nonexistent", "click").is_err());
}

#[cfg(target_os = "macos")]
#[tokio::test]
#[ignore = "opt-in local fixture with private WebKit, no real windows, sites or models"]
async fn local_webkit_control() {
    tokio::time::timeout(Duration::from_secs(25), exercise())
        .await
        .expect("private browser timed out");
}

#[cfg(target_os = "macos")]
async fn checkout_page() -> (String, tokio::task::JoinHandle<()>) {
    let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/", server.local_addr().unwrap());
    let serving = tokio::spawn(async move {
        while let Ok((mut stream, _)) = server.accept().await {
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                if stream.read(&mut buf).await.unwrap_or(0) == 0 {
                    return;
                }
                let page = r#"<!doctype html><title>Checkout</title><body style="min-height:2800px">
<form onsubmit="event.preventDefault();document.querySelector('h1').innerText='Submitted'">
<h1>Test</h1><input placeholder="Name"><input type=password value="private">
<button type=button id="save" onclick="setTimeout(()=>document.querySelector('h1').innerText='Saved',180)">Save</button>
<button type=button onclick="const el=document.getElementById('save');el.replaceWith(el.cloneNode(true))">Replace</button>
<button disabled>Hidden</button><button>Other</button><button>Other</button></form>
<p style="position:absolute;top:660px">Scroll here</p>"#;
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    page.len(),
                    page
                );
                let _ = stream.write_all(response.as_bytes()).await;
            });
        }
    });
    (url, serving)
}

#[cfg(target_os = "macos")]
async fn exercise() {
    let (url, serving) = checkout_page().await;
    let mut c = Controller::default();
    let token = CancellationToken::new();
    async fn call(
        c: &mut Controller,
        op: &str,
        mut args: Value,
        cancel: &CancellationToken,
    ) -> Value {
        if op != "observe" {
            args["view_id"] = c.id.clone().into()
        }
        let out = c
            .execute(op, &args, Path::new("."), cancel)
            .await
            .unwrap_or_else(|e| panic!("{op}: {e}"));
        assert!(!out.contains("private"));
        let result: Value = serde_json::from_str(&out).unwrap();
        eprintln!("{op} {} ms", result["elapsed_ms"]);
        result
    }
    fn index(c: &Controller, label: &str) -> usize {
        c.view
            .as_ref()
            .unwrap()
            .elements
            .iter()
            .position(|e| e.label == label)
            .unwrap_or_else(|| panic!("{label}: {:?}", c.view))
    }
    let first = call(
        &mut c,
        "observe",
        json!({"target_app":"browser","url":url,"vision":true}),
        &token,
    )
    .await;
    assert!(c.take_image().is_some());
    assert!(c.take_image().is_none());
    let found = call(&mut c, "find", json!({"label":"Other"}), &token).await;
    assert_eq!(found["matches"].as_array().unwrap().len(), 2);
    assert_eq!(
        call(&mut c, "verify", json!({"label":"Other"}), &token).await["verified"],
        false
    );
    assert!(
        c.approval("click", &json!({"element":0,"view_id":first["view_id"]}))
            .is_err()
    );
    let disabled = index(&c, "Hidden");
    assert!(
        c.approval("click", &json!({"element":disabled,"view_id":c.id}))
            .is_err()
    );
    let save = index(&c, "Save");
    let stale = json!({"element":save,"view_id":c.id});
    let preview = c.preview.clone().unwrap();
    preview.call(json!({"type":"test-toggle"})).await.unwrap();
    assert!(!preview.current(c.epoch));
    assert!(
        tokio::time::timeout(Duration::from_millis(30), c.ready(&token))
            .await
            .is_err()
    );
    preview.call(json!({"type":"test-toggle"})).await.unwrap();
    c.ready(&token).await.unwrap();
    assert!(
        c.execute("click", &stale, Path::new("."), &token)
            .await
            .unwrap_err()
            .contains("Target changed")
    );
    call(&mut c, "observe", json!({"target_app":"browser"}), &token).await;
    // Simulate an intervening page update that replaces a button with an
    // identical-looking node. Neither text nor geometry can distinguish it.
    let stale = json!({"element":index(&c,"Save"),"view_id":c.id});
    let replace = json!({"element":index(&c,"Replace")});
    let (_, request) = check_action(c.view.as_ref().unwrap(), &replace, "click", false).unwrap();
    let Some(Surface::Browser(browser)) = &c.surface else {
        unreachable!()
    };
    assert_eq!(browser.evaluate(request).await.unwrap()["dispatched"], true);
    assert!(
        c.execute("click", &stale, Path::new("."), &token)
            .await
            .unwrap_err()
            .contains("Target changed")
    );
    call(&mut c, "observe", json!({"target_app":"browser"}), &token).await;
    let name = index(&c, "Name");
    let typed = call(
        &mut c,
        "type",
        json!({"text":"  Test  User  ","element":name}),
        &token,
    )
    .await;
    assert_eq!(typed["verified"], true);
    let save = index(&c, "Save");
    let clicked = call(&mut c, "click", json!({"element":save}), &token).await;
    assert_eq!(clicked["verified"], false);
    let waited = call(&mut c, "wait_for", json!({"label":"Saved"}), &token).await;
    assert_eq!(waited["verified"], true);
    let name = index(&c, "Name");
    call(
        &mut c,
        "press",
        json!({"key":"Enter","element":name}),
        &token,
    )
    .await;
    let verified = call(&mut c, "verify", json!({"label":"Submitted"}), &token).await;
    assert_eq!(verified["verified"], true);
    let page = index(&c, "Page");
    let scrolled = call(
        &mut c,
        "scroll",
        json!({"direction":"down","element":page}),
        &token,
    )
    .await;
    assert_eq!(scrolled["verified"], true);
    assert!(preview.call(json!({"type":"test-stop"})).await.is_err());
    assert!(token.is_cancelled());
    assert!(
        c.execute(
            "scroll",
            &json!({"direction":"up","element":0,"view_id":c.id}),
            Path::new("."),
            &token
        )
        .await
        .is_err()
    );
    c.reset();
    serving.abort();
}

#[cfg(target_os = "macos")]
#[tokio::test]
#[ignore = "offscreen WebKit, mock chat provider and synthetic approvals only"]
async fn local_webkit_chat_flow() {
    use crate::session::AgentSessionRuntime;
    use soteria_core::{events::RuntimeEvent, workbench::ApprovalChoice};
    use soteria_providers::{
        ProviderAdapter, ProviderChatRequest, ProviderError, ProviderKind, StreamChunk,
        ToolCallItem,
    };
    use soteria_security::trust::{PermissionMode, TrustMode};
    use soteria_storage::StorageDb;
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };
    use tokio::sync::mpsc;

    struct Chat {
        url: String,
        step: AtomicUsize,
    }
    #[async_trait::async_trait]
    impl ProviderAdapter for Chat {
        fn kind(&self) -> ProviderKind {
            ProviderKind::OpenAiCompatible
        }
        fn model(&self) -> &str {
            "fixture-model"
        }
        async fn stream_chat(
            &self,
            req: ProviderChatRequest,
            tx: mpsc::Sender<StreamChunk>,
            _cancel: CancellationToken,
        ) -> Result<(), ProviderError> {
            let step = self.step.fetch_add(1, Ordering::Relaxed);
            assert_eq!(req.tools.iter().filter(|t| known(&t.name)).count(), 8);
            let images = req
                .messages
                .iter()
                .filter(|m| matches!(m, ProviderMessage::UserMultimodal { .. }))
                .count();
            assert_eq!(
                images,
                usize::from(step == 1),
                "one ephemeral image after explicit consent"
            );
            let last = req
                .messages
                .iter()
                .rev()
                .find_map(|m| {
                    if let ProviderMessage::Tool {
                        content, is_error, ..
                    } = m
                    {
                        assert!(!is_error, "{content}");
                        assert!(content.contains("<untrusted-external-content "));
                        assert!(!content.contains("private"));
                        Some(
                            content
                                .lines()
                                .find_map(|s| serde_json::from_str::<Value>(s).ok())
                                .expect("structured observation"),
                        )
                    } else {
                        None
                    }
                })
                .unwrap_or_default();
            let (name, arguments) = match step {
                0 => (
                    "computer_observe",
                    json!({"target_app":"browser","url":self.url,"vision":true}),
                ),
                1 => {
                    let save = last["observation"]["elements"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .find(|e| e["label"] == "Save")
                        .unwrap();
                    (
                        "computer_click",
                        json!({"view_id":last["view_id"],"element":save["element"]}),
                    )
                }
                2 => {
                    assert_eq!(last["dispatched"], true);
                    assert_eq!(last["verified"], false);
                    (
                        "computer_wait_for",
                        json!({"view_id":last["view_id"],"label":"Saved"}),
                    )
                }
                3 => {
                    assert_eq!(last["verified"], true);
                    tx.send(StreamChunk::TextDelta("Observed Saved".into()))
                        .await
                        .unwrap();
                    tx.send(StreamChunk::Done {
                        finish_reason: "stop".into(),
                    })
                    .await
                    .unwrap();
                    return Ok(());
                }
                _ => panic!("unexpected provider call"),
            };
            tx.send(StreamChunk::ToolCall(ToolCallItem {
                id: format!("mock-{step}"),
                name: name.into(),
                arguments,
                thought_signature: None,
            }))
            .await
            .unwrap();
            tx.send(StreamChunk::Done {
                finish_reason: "tool_calls".into(),
            })
            .await
            .unwrap();
            Ok(())
        }
    }
    let (url, server) = checkout_page().await;
    let chat = Arc::new(Chat {
        url,
        step: AtomicUsize::new(0),
    });
    let runtime = AgentSessionRuntime::new(StorageDb::open_in_memory().unwrap());
    let root = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
    std::fs::create_dir(&root).unwrap();
    let session = runtime
        .create_session(&root, TrustMode::Trusted, Some(chat.clone()))
        .unwrap();
    session
        .set_permission_mode(PermissionMode::Ask, false)
        .unwrap();
    let mut events = session.subscribe();
    let approvals = async {
        loop {
            if let RuntimeEvent::PermissionRequested {
                request_id,
                approval,
                ..
            } = events.recv().await.unwrap()
            {
                assert_eq!(approval.tool_name, "ComputerUse");
                assert_eq!(
                    approval.choices,
                    vec![
                        ApprovalChoice::Deny,
                        ApprovalChoice::AllowOnce,
                        ApprovalChoice::AllowSession
                    ]
                );
                assert!(
                    approval.reason.contains("Inspect http://127.0.0.1"),
                    "{}",
                    approval.reason
                );
                assert!(session.resolve_permission(&request_id, ApprovalChoice::AllowSession));
                break;
            }
        }
    };
    let turn = async {
        session
            .submit_user_turn("Save the fixture and verify it")
            .await
            .unwrap()
    };
    let (answer, ()) = tokio::time::timeout(Duration::from_secs(25), async {
        tokio::join!(turn, approvals)
    })
    .await
    .expect("fixture timed out");
    assert_eq!(answer, "Observed Saved");
    assert_eq!(chat.step.load(Ordering::Relaxed), 4);
    server.abort();
    std::fs::remove_dir_all(root).unwrap();
}
