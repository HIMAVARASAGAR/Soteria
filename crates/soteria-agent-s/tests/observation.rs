//! Soteria offline window observation tests. No desktop access or network requests.
use async_trait::async_trait;
use soteria_agent_s::{
    AgentS3, AgentSConfig, AgentSRunReport, ComputerEnvironment, CoordinateConvention,
    GroundedCommand, GroundingConfig, Observation, RgbaCanvas, ScriptExecResult, TrustOnlyApprover,
};
use soteria_providers::{
    ProviderAdapter, ProviderChatRequest, ProviderError, ProviderKind, ProviderMessage, StreamChunk,
};
use soteria_security::trust::TrustMode;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::time::{Duration, Instant};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

struct Fixture {
    png: Vec<u8>,
    captures: AtomicUsize,
    reads: AtomicUsize,
    plans: AtomicUsize,
    checks: AtomicUsize,
    closed: AtomicUsize,
    delay: Duration,
    verdict: &'static str,
    action: &'static str,
    block_capture: bool,
    allow_input: bool,
    verify: bool,
}

impl Fixture {
    fn new() -> Self {
        Self {
            png: RgbaCanvas::filled(1280, 800, [22, 100, 200, 255]).encode_png(),
            captures: AtomicUsize::new(0),
            reads: AtomicUsize::new(0),
            plans: AtomicUsize::new(0),
            checks: AtomicUsize::new(0),
            closed: AtomicUsize::new(0),
            delay: Duration::ZERO,
            verdict: "VERIFIED: A blue panel is visible.",
            block_capture: false,
            allow_input: false,
            verify: true,
            action: "```python\nagent.done()\n```",
        }
    }

    async fn run(&self, steps: usize, cancel: CancellationToken) -> AgentSRunReport {
        let mut agent = AgentS3::new(
            AgentSConfig {
                worker_model: "fixture".into(),
                reflection_model: None,
                grounding_cfg: GroundingConfig {
                    width: 1000,
                    height: 1000,
                    model: "unused".into(),
                    convention: CoordinateConvention::Normalized1000,
                },
                max_steps: steps,
                max_trajectory_length: 4,
                enable_reflection: false,
                code_agent_budget: 0,
                verify_outcome_with_llm: self.verify,
            },
            self,
        );
        let approver = TrustOnlyApprover {
            trust_mode: TrustMode::Trusted,
        };
        agent
            .run_task(
                "What color is the panel?",
                self,
                self,
                self,
                &approver,
                cancel,
            )
            .await
            .unwrap()
    }
}

#[async_trait]
impl ComputerEnvironment for Fixture {
    fn platform_name(&self) -> &str {
        "darwin"
    }
    fn screen_dimensions(&self) -> (u32, u32) {
        (1280, 800)
    }
    fn code_controller_enabled(&self) -> bool {
        false
    }
    fn is_read_only(&self) -> bool {
        !self.allow_input
    }
    async fn ax_read_page(&self, _: usize) -> Option<String> {
        self.reads.fetch_add(1, Relaxed);
        Some("Fixture panel".into())
    }
    fn close_hud(&self) {
        self.closed.fetch_add(1, Relaxed);
    }
    async fn capture_observation(&self) -> Result<Observation, String> {
        self.captures.fetch_add(1, Relaxed);
        if self.block_capture {
            return Err("Blocked: selected window changed".into());
        }
        Ok(Observation {
            screenshot_png: self.png.clone(),
            width: 1280,
            height: 800,
        })
    }
    async fn execute_grounded(&self, _: &GroundedCommand) -> Result<String, String> {
        panic!("unexpected action")
    }
    async fn run_python(&self, _: &str) -> ScriptExecResult {
        panic!("unexpected script")
    }
    async fn run_bash(&self, _: &str, _: u64) -> ScriptExecResult {
        panic!("unexpected script")
    }
}

#[async_trait]
impl ProviderAdapter for Fixture {
    fn kind(&self) -> ProviderKind {
        ProviderKind::OpenAiCompatible
    }
    fn model(&self) -> &str {
        "fixture"
    }
    async fn stream_chat(
        &self,
        req: ProviderChatRequest,
        tx: mpsc::Sender<StreamChunk>,
        _: CancellationToken,
    ) -> Result<(), ProviderError> {
        assert_eq!(req.model, "fixture");
        assert!(req.tools.is_empty());
        let Some(ProviderMessage::UserMultimodal {
            content, images, ..
        }) = req.messages.last()
        else {
            panic!("expected an observation")
        };
        assert_eq!(images.len(), 1);
        let answer = if content.contains("Original User Instruction:") {
            assert!(content.contains("What color is the panel?"));
            assert!(content.contains("Fixture panel"));
            self.checks.fetch_add(1, Relaxed);
            self.verdict
        } else {
            if !self.allow_input {
                let ProviderMessage::System { content } = &req.messages[0] else {
                    panic!("missing system instructions")
                };
                assert!(content.contains("agent.read_page()"));
                assert!(!content.contains("agent.click("));
                assert!(!content.contains("agent.call_code_agent("));
            }
            self.plans.fetch_add(1, Relaxed);
            self.action
        };
        if !self.delay.is_zero() {
            tokio::time::sleep(self.delay).await;
        }
        tx.send(StreamChunk::TextDelta(answer.into()))
            .await
            .unwrap();
        Ok(())
    }
}

#[tokio::test]
async fn snapshot_requires_one_check_and_no_worker_or_action() {
    let f = Fixture::new();
    let report = f.run(1, CancellationToken::new()).await;
    assert_eq!(report.completion_status, "DONE");
    assert!(
        report
            .final_observation_summary
            .unwrap()
            .contains("blue panel")
    );
    assert_eq!(f.plans.load(Relaxed), 0);
    assert_eq!(f.checks.load(Relaxed), 1);
    assert_eq!(f.captures.load(Relaxed), 1);
    assert_eq!(f.reads.load(Relaxed), 1);
    assert_eq!(f.closed.load(Relaxed), 1);
    assert_eq!(report.telemetry.grounding_provider, "disabled");
    assert_eq!(report.steps.len(), 1);
}

#[tokio::test]
async fn verifier_retries_transient_503_and_propagates_real_error() {
    struct FlakyVerifier {
        png: Vec<u8>,
        fail_count: AtomicUsize,
        calls: AtomicUsize,
        status: u16,
    }
    #[async_trait]
    impl ComputerEnvironment for FlakyVerifier {
        fn platform_name(&self) -> &str {
            "darwin"
        }
        fn screen_dimensions(&self) -> (u32, u32) {
            (1280, 800)
        }
        fn code_controller_enabled(&self) -> bool {
            false
        }
        fn is_read_only(&self) -> bool {
            true
        }
        async fn ax_read_page(&self, _: usize) -> Option<String> {
            Some("Fixture panel".into())
        }
        async fn capture_observation(&self) -> Result<Observation, String> {
            Ok(Observation {
                screenshot_png: self.png.clone(),
                width: 1280,
                height: 800,
            })
        }
        async fn execute_grounded(&self, _: &GroundedCommand) -> Result<String, String> {
            panic!("unexpected action")
        }
        async fn run_python(&self, _: &str) -> ScriptExecResult {
            panic!("unexpected script")
        }
        async fn run_bash(&self, _: &str, _: u64) -> ScriptExecResult {
            panic!("unexpected script")
        }
    }
    #[async_trait]
    impl ProviderAdapter for FlakyVerifier {
        fn kind(&self) -> ProviderKind {
            ProviderKind::OpenAiCompatible
        }
        fn model(&self) -> &str {
            "fixture"
        }
        async fn stream_chat(
            &self,
            _req: ProviderChatRequest,
            tx: mpsc::Sender<StreamChunk>,
            _: CancellationToken,
        ) -> Result<(), ProviderError> {
            let n = self.calls.fetch_add(1, Relaxed);
            if n < self.fail_count.load(Relaxed) {
                return Err(ProviderError::Http {
                    status: self.status,
                    message: "content safety screening is temporarily unavailable".into(),
                });
            }
            tx.send(StreamChunk::TextDelta(
                "VERIFIED: A blue panel is visible.".into(),
            ))
            .await
            .unwrap();
            Ok(())
        }
    }

    let png = RgbaCanvas::filled(1280, 800, [22, 100, 200, 255]).encode_png();
    let make_agent = |env: &FlakyVerifier| {
        AgentS3::new(
            AgentSConfig {
                worker_model: "fixture".into(),
                reflection_model: None,
                grounding_cfg: GroundingConfig {
                    width: 1000,
                    height: 1000,
                    model: "unused".into(),
                    convention: CoordinateConvention::Normalized1000,
                },
                max_steps: 1,
                max_trajectory_length: 4,
                enable_reflection: false,
                code_agent_budget: 0,
                verify_outcome_with_llm: true,
            },
            env,
        )
    };
    let approver = TrustOnlyApprover {
        trust_mode: TrustMode::Trusted,
    };

    // Transient 503 followed by success recovers on the single retry.
    let recovering = FlakyVerifier {
        png: png.clone(),
        fail_count: AtomicUsize::new(1),
        calls: AtomicUsize::new(0),
        status: 503,
    };
    let report = make_agent(&recovering)
        .run_task(
            "What color is the panel?",
            &recovering,
            &recovering,
            &recovering,
            &approver,
            CancellationToken::new(),
        )
        .await
        .unwrap();
    assert_eq!(report.completion_status, "DONE");
    assert_eq!(recovering.calls.load(Relaxed), 2);
    assert_eq!(report.telemetry.retries, 1);

    // Persistent 503 surfaces the actual provider error after 1 retry.
    let failing = FlakyVerifier {
        png: png.clone(),
        fail_count: AtomicUsize::new(5),
        calls: AtomicUsize::new(0),
        status: 503,
    };
    let report = make_agent(&failing)
        .run_task(
            "What color is the panel?",
            &failing,
            &failing,
            &failing,
            &approver,
            CancellationToken::new(),
        )
        .await
        .unwrap();
    assert_eq!(report.completion_status, "UNVERIFIED");
    assert_eq!(failing.calls.load(Relaxed), 2);
    assert_eq!(report.telemetry.retries, 1);
    let summary = report.final_observation_summary.unwrap();
    assert!(summary.contains("503"), "summary={summary}");
    assert!(
        summary.contains("content safety screening is temporarily unavailable"),
        "summary={summary}"
    );

    // Non-retryable 401 fails immediately without retrying.
    let auth_fail = FlakyVerifier {
        png,
        fail_count: AtomicUsize::new(5),
        calls: AtomicUsize::new(0),
        status: 401,
    };
    let report = make_agent(&auth_fail)
        .run_task(
            "What color is the panel?",
            &auth_fail,
            &auth_fail,
            &auth_fail,
            &approver,
            CancellationToken::new(),
        )
        .await
        .unwrap();
    assert_eq!(report.completion_status, "UNVERIFIED");
    assert_eq!(auth_fail.calls.load(Relaxed), 1);
    assert_eq!(report.telemetry.retries, 0);
    assert!(report.final_observation_summary.unwrap().contains("401"));
}

#[tokio::test]
async fn snapshot_never_treats_a_missing_or_conflicting_verdict_as_success() {
    let mut f = Fixture::new();
    for verdict in [
        "",
        "VERIFIED:",
        "Probably blue",
        "INCOMPLETE: Hidden",
        "VERIFIED: Yes.\nINCOMPLETE: No.",
    ] {
        f.verdict = verdict;
        let report = f.run(1, CancellationToken::new()).await;
        assert_eq!(report.completion_status, "UNVERIFIED");
        assert!(report.steps.is_empty());
    }
    assert_eq!(f.plans.load(Relaxed), 0);
    assert_eq!(f.checks.load(Relaxed), 5);
}

#[tokio::test]
async fn changed_target_and_pre_cancel_never_send_a_frame() {
    let mut f = Fixture::new();
    let cancel = CancellationToken::new();
    cancel.cancel();
    assert_eq!(f.run(1, cancel).await.completion_status, "CANCELLED");
    assert_eq!(f.captures.load(Relaxed), 0);
    f.block_capture = true;
    assert_eq!(
        f.run(1, CancellationToken::new()).await.completion_status,
        "BLOCKED"
    );
    assert_eq!(
        f.plans.load(Relaxed) + f.checks.load(Relaxed) + f.reads.load(Relaxed),
        0
    );
    assert_eq!(f.closed.load(Relaxed), 2);
}

#[tokio::test]
async fn snapshot_cancel_does_not_wait_for_a_stuck_provider() {
    let mut f = Fixture::new();
    f.delay = Duration::from_secs(60);
    let cancel = CancellationToken::new();
    let run = async {
        let (report, ()) = tokio::join!(f.run(1, cancel.clone()), async {
            while f.checks.load(Relaxed) == 0 {
                tokio::task::yield_now().await;
            }
            cancel.cancel();
        });
        report
    };
    let report = tokio::time::timeout(Duration::from_secs(2), run)
        .await
        .unwrap();
    assert_eq!(report.completion_status, "CANCELLED");
    assert_eq!(f.closed.load(Relaxed), 1);
}

#[tokio::test]
async fn multi_step_requests_keep_the_worker_and_reject_mutations() {
    let mut f = Fixture::new();
    let report = f.run(3, CancellationToken::new()).await;
    assert_eq!(report.completion_status, "DONE");
    assert_eq!(f.plans.load(Relaxed), 1);
    assert_eq!(f.checks.load(Relaxed), 1);
    f.action = "```python\nagent.read_page()\nagent.click('panel')\n```";
    let report = f.run(3, CancellationToken::new()).await;
    assert_eq!(report.completion_status, "BLOCKED");
    assert_eq!(f.plans.load(Relaxed), 2);
    assert_eq!(f.checks.load(Relaxed), 1);
}

#[tokio::test]
async fn no_snapshot_shortcut_for_interactive_or_unverified_runs() {
    let mut f = Fixture::new();
    f.allow_input = true;
    assert_ne!(
        f.run(1, CancellationToken::new()).await.completion_status,
        "DONE"
    );
    f.allow_input = false;
    f.verify = false;
    f.run(1, CancellationToken::new()).await;
    assert_eq!(f.plans.load(Relaxed), 2);
    assert_eq!(f.checks.load(Relaxed), 0);
}

#[tokio::test]
#[ignore = "synthetic timings, run with --release --ignored --nocapture"]
async fn observation_benchmark() {
    let mut fixture = Fixture::new();
    fixture.delay = Duration::from_millis(100);
    for steps in [1, 3] {
        let mut samples = Vec::new();
        let mut payload = 0;
        for _ in 0..11 {
            let started = Instant::now();
            let report = fixture.run(steps, CancellationToken::new()).await;
            samples.push(started.elapsed().as_micros());
            assert_eq!(report.completion_status, "DONE");
            payload = report.telemetry.total_payload_bytes;
        }
        samples.sort_unstable();
        println!(
            "budget={steps} n=11 delay_ms=100 plans={} checks={} payload={payload} median_us={} samples={samples:?}",
            fixture.plans.swap(0, Relaxed),
            fixture.checks.swap(0, Relaxed),
            samples[5]
        );
    }
    for (w, h) in [(1280, 800), (2560, 1600), (3024, 1964)] {
        let mut canvas = RgbaCanvas::filled(w, h, [250, 250, 250, 255]);
        for y in (32..h - 32).step_by(36) {
            for x in (22..w - 40).step_by(14) {
                let ink = (x ^ y) as u8;
                canvas.draw_line(
                    x as i32,
                    y as i32,
                    x as i32 + 5,
                    y as i32 + 8,
                    [ink, 45, ink, 255],
                    2,
                );
            }
        }
        let bytes = canvas.encode_png();
        let mut samples = Vec::new();
        let mut crc = 0;
        for _ in 0..15 {
            let started = Instant::now();
            let decoded = RgbaCanvas::decode_png(std::hint::black_box(&bytes)).unwrap();
            let scaled = if w > 1280 {
                decoded.downscale_max_dim(1280)
            } else {
                decoded
            };
            let output = scaled.encode_png();
            samples.push(started.elapsed().as_micros());
            crc = crc32fast::hash(&output);
        }
        samples.sort_unstable();
        println!(
            "{w}x{h} n=15 median_us={} crc={crc:08x} samples={samples:?}",
            samples[7]
        );
    }
}
