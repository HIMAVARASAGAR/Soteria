import React, { useEffect, useRef, useState } from "react";
import {
  Copy,
  Keyboard,
  List,
  Mic,
  MicOff,
  Pause,
  Play,
  RotateCcw,
  SlidersHorizontal,
  Square,
  Volume2,
  VolumeX,
  X,
} from "lucide-react";
import { daemonRpc, toggleWingmanWindow } from "../lib/ipc";
import { WindowsVoiceListener, type WingmanInputMode } from "../lib/voice";

interface TranscriptItem {
  id: string;
  role: "user" | "assistant" | "error";
  text: string;
  engine?: string;
  latencyMs?: number;
}

export const WingmanHUD: React.FC = () => {
  const [orbMode, setOrbMode] = useState(false);
  const [showDeck, setShowDeck] = useState(true);
  const [showDrawer, setShowDrawer] = useState(false);
  const [draft, setDraft] = useState("");
  const [muted, setMuted] = useState(false);
  const [ttsMuted, setTtsMuted] = useState(false);
  const [paused, setPaused] = useState(false);
  const [running, setRunning] = useState(false);
  const [speaking, setSpeaking] = useState(false);
  const [level, setLevel] = useState(0);
  const [inputMode, setInputMode] = useState<WingmanInputMode>("hands_free");
  const [transcript, setTranscript] = useState<TranscriptItem[]>([]);
  const [persistentReply, setPersistentReply] = useState<string>("");
  const [replyIsError, setReplyIsError] = useState<boolean>(false);
  const listenerRef = useRef<WindowsVoiceListener | null>(null);

  const submitPrompt = async (text: string, engine?: string, latencyMs?: number) => {
    const clean = text.trim();
    if (!clean) return;
    setDraft("");
    setPersistentReply("");
    setReplyIsError(false);
    setTranscript((prev) => [
      ...prev,
      { id: crypto.randomUUID(), role: "user", text: clean, engine, latencyMs },
    ]);
    setRunning(true);
    try {
      const res = await daemonRpc<{ reply?: string; message?: string; kind?: string }>("wingman.live_input", {
        text: clean,
      });
      if (res?.kind === "ignored") {
        return;
      }
      const reply = res?.reply || res?.message || "";
      if (reply) {
        setPersistentReply(reply);
        setReplyIsError(false);
        setTranscript((prev) => [
          ...prev,
          { id: crypto.randomUUID(), role: "assistant", text: reply },
        ]);
        if (!ttsMuted && "speechSynthesis" in window) {
          const u = new SpeechSynthesisUtterance(reply);
          window.speechSynthesis.speak(u);
        }
      }
    } catch (err) {
      const msg = err instanceof Error ? err.message : String(err);
      setPersistentReply(msg);
      setReplyIsError(true);
      setTranscript((prev) => [
        ...prev,
        {
          id: crypto.randomUUID(),
          role: "error",
          text: msg,
        },
      ]);
    } finally {
      setRunning(false);
    }
  };

  useEffect(() => {
    document.body.classList.add("wingman-window");
    const listener = new WindowsVoiceListener();
    listenerRef.current = listener;
    if (inputMode !== "type_only") {
      void listener
        .start(undefined, {
          onLevel: setLevel,
          onSpeechState: setSpeaking,
          onTranscript: (resp) => {
            void submitPrompt(resp.text, resp.engine_used, resp.latency_ms);
          },
          onError: (message) => {
            setTranscript((prev) => [
              ...prev,
              { id: crypto.randomUUID(), role: "error", text: message },
            ]);
          },
        })
        .catch(() => {});
    }
    return () => {
      listener.stop();
      document.body.classList.remove("wingman-window");
    };
  }, [inputMode]);

  const toggleMute = () => {
    const next = !muted;
    setMuted(next);
    listenerRef.current?.setMuted(next);
  };

  const togglePause = async () => {
    const next = !paused;
    setPaused(next);
    await daemonRpc(next ? "wingman.pause" : "wingman.resume").catch(() => {});
  };

  const stopAction = async () => {
    if (running) {
      await daemonRpc("wingman.cancel").catch(() => {});
      setRunning(false);
    } else {
      await toggleWingmanWindow();
    }
  };

  return (
    <div className="wingman-root">
      {orbMode ? (
        <button
          className="wingman-orb"
          onClick={() => setOrbMode(false)}
          title="Click to switch to typing pill"
          style={{
            boxShadow: speaking
              ? `0 0 0 ${2 + level * 6}px rgba(74, 168, 255, 0.35)`
              : "0 10px 28px rgba(0, 0, 0, 0.32)",
          }}
        >
          {muted ? <MicOff size={18} color="var(--danger)" /> : <Mic size={18} color="var(--wingman-accent)" />}
        </button>
      ) : (
        <div className="wingman-panel wingman-pill" data-tauri-drag-region>
          <input
            value={draft}
            onChange={(e) => setDraft(e.target.value)}
            placeholder={muted ? "Mic muted — type a command…" : "Control computer"}
            onKeyDown={(e) => {
              if (e.key === "Enter") void submitPrompt(draft);
              if (e.key === "Escape") void stopAction();
            }}
          />
          <button className="icon-btn" onClick={toggleMute} title="Mute mic (Ctrl+M)">
            {muted ? <MicOff size={15} color="var(--danger)" /> : <Mic size={15} />}
          </button>
          <button className="icon-btn" onClick={() => setShowDeck((v) => !v)} title="Control deck">
            <SlidersHorizontal size={14} />
          </button>
          <button className="icon-btn" onClick={() => setOrbMode(true)} title="Orb mode (Ctrl+D)">
            <Keyboard size={14} />
          </button>
          <button
            className="primary-btn"
            style={{ width: 32, height: 32, padding: 0 }}
            onClick={() => (draft.trim() ? void submitPrompt(draft) : void stopAction())}
            title={running ? "Stop Wingman" : "Close Wingman"}
          >
            <Square size={11} fill="currentColor" />
          </button>
        </div>
      )}

      {(persistentReply || running) && (
        <div
          className="wingman-panel"
          style={{
            width: "100%",
            maxWidth: 492,
            padding: "10px 12px",
            display: "flex",
            alignItems: "flex-start",
            justifyContent: "space-between",
            gap: 8,
            color: replyIsError ? "var(--danger)" : "var(--text-primary)",
            fontSize: 12.5,
            lineHeight: 1.4,
          }}
        >
          <div style={{ flex: 1, whiteSpace: "pre-wrap" }}>
            {persistentReply || "Thinking…"}
          </div>
          {persistentReply && (
            <div style={{ display: "flex", gap: 2 }}>
              <button
                className="icon-btn"
                onClick={() => void navigator.clipboard?.writeText(persistentReply)}
                title="Copy reply"
              >
                <Copy size={12} />
              </button>
              <button
                className="icon-btn"
                onClick={() => setPersistentReply("")}
                title="Dismiss reply"
              >
                <X size={12} />
              </button>
            </div>
          )}
        </div>
      )}

      {showDeck && (
        <div className="wingman-panel" style={{ width: "100%", maxWidth: 492, padding: "10px 12px", display: "flex", flexDirection: "column", gap: 8 }}>
          <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", gap: 8 }}>
            <div style={{ display: "flex", gap: 6 }}>
              <button className="glass-pill" style={{ cursor: "pointer" }} onClick={toggleMute}>
                {muted ? <MicOff size={12} color="var(--danger)" /> : <Mic size={12} color="var(--success)" />}
                {muted ? "Muted" : speaking ? "Hearing…" : "Live"}
              </button>
              <button className="glass-pill" style={{ cursor: "pointer" }} onClick={() => void togglePause()}>
                {paused ? <Play size={12} /> : <Pause size={12} />}
                {paused ? "Resume" : "Pause"}
              </button>
            </div>
            <div className="segmented" style={{ width: 210 }}>
              {(
                [
                  ["hands_free", "Live"],
                  ["push_to_talk", "PTT"],
                  ["type_only", "Type"],
                ] as [WingmanInputMode, string][]
              ).map(([m, label]) => (
                <button key={m} className={inputMode === m ? "active" : ""} onClick={() => setInputMode(m)}>
                  {label}
                </button>
              ))}
            </div>
          </div>

          <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", borderTop: "1px solid var(--hairline)", paddingTop: 6 }}>
            <span style={{ fontSize: 11.5, color: "var(--text-tertiary)" }}>
              Cloud Whisper · 1.65s endpoint · Win32
            </span>
            <div style={{ display: "flex", gap: 2 }}>
              <button className="icon-btn" onClick={() => setTtsMuted((v) => !v)} title="Toggle voice reply">
                {ttsMuted ? <VolumeX size={14} /> : <Volume2 size={14} />}
              </button>
              <button className="icon-btn" onClick={() => setShowDrawer((v) => !v)} title="Activity & Transcript">
                <List size={14} />
              </button>
            </div>
          </div>
        </div>
      )}

      {showDrawer && (
        <div className="wingman-panel" style={{ width: "100%", maxWidth: 492, maxHeight: 280, overflowY: "auto", padding: 12, display: "flex", flexDirection: "column", gap: 8 }}>
          <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center", fontSize: 12, fontWeight: 600 }}>
            <span>Activity & Transcript</span>
            <button className="icon-btn" onClick={() => setTranscript([])} title="Clear">
              <RotateCcw size={12} />
            </button>
          </div>
          {transcript.length === 0 ? (
            <div style={{ fontSize: 12, color: "var(--text-tertiary)", padding: "12px 0", textAlign: "center" }}>
              Speak or type a command to get started.
            </div>
          ) : (
            transcript.map((item) => (
              <div
                key={item.id}
                style={{
                  fontSize: 12,
                  padding: "7px 10px",
                  borderRadius: 10,
                  background: item.role === "user" ? "var(--selected)" : "var(--surface)",
                  color: item.role === "error" ? "var(--danger)" : "var(--text-primary)",
                }}
              >
                <div>{item.text}</div>
                {(item.engine || item.latencyMs !== undefined) && (
                  <div style={{ fontSize: 10.5, color: "var(--text-tertiary)", marginTop: 3 }}>
                    {item.engine ?? ""} {item.latencyMs !== undefined ? `· ${item.latencyMs}ms` : ""}
                  </div>
                )}
              </div>
            ))
          )}
        </div>
      )}
    </div>
  );
};
