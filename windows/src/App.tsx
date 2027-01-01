import React, { useEffect, useState } from "react";
import {
  ArrowUp,
  FolderGit2,
  GitBranch,
  Plus,
  Settings,
  Sparkles,
  Square,
} from "lucide-react";
import {
  daemonConnect,
  daemonRpc,
  onDaemonEvent,
  toggleWingmanWindow,
  type ProjectGroup,
  type SessionItem,
  type WorkspaceDiffReport,
} from "./lib/ipc";
import { SoteriaLogo } from "./components/SoteriaLogo";
import { ChangesInspector } from "./components/ChangesInspector";
import { SettingsModal, type AppSettings } from "./components/SettingsModal";

interface ChatMessage {
  id: string;
  role: "user" | "assistant";
  content: string;
}

const DEFAULT_SETTINGS: AppSettings = {
  theme: "dark",
  micDeviceId: "",
  inputMode: "hands_free",
  sttEngine: "cloud_whisper",
  sttEndpoint: "",
  sttModel: "",
  endpointSilenceSeconds: 1.65,
  vadSensitivity: 0.55,
  vocabulary: "",
  ttsEnabled: false,
};

export const App: React.FC = () => {
  const [connected, setConnected] = useState(false);
  const [connError, setConnError] = useState<string | null>(null);
  const [projects, setProjects] = useState<ProjectGroup[]>([]);
  const [chats, setChats] = useState<SessionItem[]>([]);
  const [activeSession, setActiveSession] = useState<SessionItem | null>(null);
  const [messages, setMessages] = useState<ChatMessage[]>([]);
  const [draft, setDraft] = useState("");
  const [streaming, setStreaming] = useState(false);
  const [showInspector, setShowInspector] = useState(false);
  const [diffScope, setDiffScope] = useState<"agent" | "uncommitted" | "branch">("agent");
  const [diffReport, setDiffReport] = useState<WorkspaceDiffReport | null>(null);
  const [diffLoading, setDiffLoading] = useState(false);
  const [showSettings, setShowSettings] = useState(false);
  const [settings, setSettings] = useState<AppSettings>(() => {
    try {
      const saved = localStorage.getItem("soteria.windows.settings");
      return saved ? { ...DEFAULT_SETTINGS, ...JSON.parse(saved) } : DEFAULT_SETTINGS;
    } catch {
      return DEFAULT_SETTINGS;
    }
  });

  useEffect(() => {
    document.documentElement.setAttribute("data-theme", settings.theme);
    try {
      localStorage.setItem("soteria.windows.settings", JSON.stringify(settings));
    } catch {
      // ignore storage errors
    }
  }, [settings]);

  const refreshSidebar = async () => {
    const res = await daemonRpc<{ projects: ProjectGroup[]; chats: SessionItem[] }>("workspace.list", {
      limit: 100,
    });
    setProjects(res.projects ?? []);
    setChats(res.chats ?? []);
  };

  const refreshDiff = async (session: SessionItem | null = activeSession, scope = diffScope) => {
    if (!session) {
      setDiffReport(null);
      return;
    }
    setDiffLoading(true);
    try {
      if (scope === "agent") {
        const rep = await daemonRpc<WorkspaceDiffReport>("thread.agent_diff", {
          session_id: session.id,
        });
        setDiffReport(rep);
      } else if (session.workspaceRoot) {
        const rep = await daemonRpc<WorkspaceDiffReport>("workspace.diff", {
          workspace_root: session.workspaceRoot,
          scope,
        });
        setDiffReport(rep);
      }
    } finally {
      setDiffLoading(false);
    }
  };

  useEffect(() => {
    let unlisten: (() => void) | undefined;
    (async () => {
      try {
        await daemonConnect();
        setConnected(true);
        setConnError(null);
        await refreshSidebar();
      } catch (err) {
        setConnError(err instanceof Error ? err.message : String(err));
      }
      unlisten = await onDaemonEvent(({ method, params }) => {
        if (method !== "runtime.event") return;
        const type = String(params.type ?? "");
        if (type === "text_delta" || type === "assistant_delta") {
          const delta = String(params.delta ?? params.text ?? "");
          if (!delta) return;
          setMessages((prev) => {
            const copy = [...prev];
            const last = copy[copy.length - 1];
            if (last && last.role === "assistant") {
              copy[copy.length - 1] = { ...last, content: last.content + delta };
            } else {
              copy.push({ id: crypto.randomUUID(), role: "assistant", content: delta });
            }
            return copy;
          });
        } else if (type === "turn_completed") {
          setStreaming(false);
          void refreshSidebar();
          void refreshDiff();
        }
      });
    })();
    return () => {
      unlisten?.();
    };
  }, []);

  const selectSession = async (session: SessionItem) => {
    setActiveSession(session);
    const res = await daemonRpc<{ messages?: Array<{ id?: string; role: string; content: string }> }>(
      "session.history",
      { session_id: session.id },
    ).catch(() => ({ messages: [] }));
    const loaded: ChatMessage[] = (res.messages ?? [])
      .filter((m) => m.role === "user" || m.role === "assistant")
      .map((m, i) => ({
        id: m.id ?? `${session.id}-${i}`,
        role: m.role as "user" | "assistant",
        content: m.content ?? "",
      }));
    setMessages(loaded);
    const hasAgent = (session.agentAdded ?? 0) > 0 || (session.agentRemoved ?? 0) > 0;
    const nextScope = hasAgent ? "agent" : "uncommitted";
    setDiffScope(nextScope);
    void refreshDiff(session, nextScope);
  };

  const newThread = async () => {
    setActiveSession(null);
    setMessages([]);
    setDiffReport(null);
  };

  const sendPrompt = async () => {
    const text = draft.trim();
    if (!text || streaming) return;
    setDraft("");
    setMessages((prev) => [...prev, { id: crypto.randomUUID(), role: "user", content: text }]);
    setStreaming(true);
    try {
      let sid = activeSession?.id;
      if (!sid) {
        const created = await daemonRpc<{ session?: SessionItem; id?: string }>("session.create", {});
        sid = created.session?.id ?? created.id;
        if (created.session) setActiveSession(created.session);
      }
      if (!sid) throw new Error("Failed to create thread");
      await daemonRpc("turn.send", { session_id: sid, text });
    } catch (err) {
      setStreaming(false);
      setMessages((prev) => [
        ...prev,
        { id: crypto.randomUUID(), role: "assistant", content: `Error: ${err instanceof Error ? err.message : String(err)}` },
      ]);
    }
  };

  const agentAdded = diffScope === "agent" && diffReport ? diffReport.total_added : activeSession?.agentAdded ?? 0;
  const agentRemoved = diffScope === "agent" && diffReport ? diffReport.total_removed : activeSession?.agentRemoved ?? 0;

  return (
    <div className="app-shell">
      <aside className="sidebar">
        <div className="brand-row">
          <SoteriaLogo size={18} state={streaming ? "thinking" : "idle"} />
          <span>Soteria</span>
        </div>

        <button className="nav-action" onClick={() => void newThread()}>
          <Plus size={14} /> New thread
        </button>
        <button className="nav-action" onClick={() => void toggleWingmanWindow()}>
          <Sparkles size={14} color="var(--wingman-accent)" /> Wingman (Ctrl+Space)
        </button>

        <div className="sidebar-scroll">
          {projects.length > 0 && <div className="section-label">Projects</div>}
          {projects.map((p) => (
            <div key={p.root}>
              <div className="thread-row" style={{ fontWeight: 500, color: "var(--text-primary)" }}>
                <FolderGit2 size={13} />
                <span className="thread-title">{p.name}</span>
                {(p.agent_added > 0 || p.agent_removed > 0) && (
                  <span className="diff-mini">
                    {p.agent_added > 0 && <span className="diff-add">+{p.agent_added}</span>}
                    {p.agent_removed > 0 && <span className="diff-del">-{p.agent_removed}</span>}
                  </span>
                )}
              </div>
              {p.sessions.map((s) => (
                <button
                  key={s.id}
                  className={`thread-row ${activeSession?.id === s.id ? "active" : ""}`}
                  style={{ paddingLeft: 26 }}
                  onClick={() => void selectSession(s)}
                >
                  <span className="thread-title">{s.title || "New thread"}</span>
                  {((s.agentAdded ?? 0) > 0 || (s.agentRemoved ?? 0) > 0) && (
                    <span className="diff-mini">
                      {(s.agentAdded ?? 0) > 0 && <span className="diff-add">+{s.agentAdded}</span>}
                      {(s.agentRemoved ?? 0) > 0 && <span className="diff-del">-{s.agentRemoved}</span>}
                    </span>
                  )}
                </button>
              ))}
            </div>
          ))}

          {chats.length > 0 && <div className="section-label">Threads</div>}
          {chats.map((c) => (
            <button
              key={c.id}
              className={`thread-row ${activeSession?.id === c.id ? "active" : ""}`}
              onClick={() => void selectSession(c)}
            >
              <span className="thread-title">{c.title || "New chat"}</span>
            </button>
          ))}
        </div>

        <div className="sidebar-footer">
          <div style={{ display: "flex", alignItems: "center", gap: 6, fontSize: 11, color: "var(--text-tertiary)", paddingLeft: 6 }}>
            <span className="status-dot" style={{ background: connected ? "var(--success)" : "var(--warning)" }} />
            <span>{connected ? "Connected" : "Offline"}</span>
          </div>
          <button className="icon-btn" onClick={() => setShowSettings(true)} title="Settings">
            <Settings size={15} />
          </button>
        </div>
      </aside>

      <main className="main-pane">
        <div className="topbar">
          <span style={{ fontSize: 12.5, color: "var(--text-secondary)", fontWeight: 500 }}>
            {activeSession?.title || ""}
          </span>
          <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
            {(agentAdded > 0 || agentRemoved > 0) && (
              <button
                className="glass-pill"
                style={{ cursor: "pointer" }}
                onClick={() => {
                  setDiffScope("agent");
                  setShowInspector(true);
                  void refreshDiff(activeSession, "agent");
                }}
              >
                <span className="diff-mini">
                  {agentAdded > 0 && <span className="diff-add">+{agentAdded}</span>}
                  {agentRemoved > 0 && <span className="diff-del">-{agentRemoved}</span>}
                </span>
              </button>
            )}
            <button
              className="glass-pill"
              style={{ cursor: "pointer" }}
              onClick={() => {
                setShowInspector((v) => !v);
                void refreshDiff();
              }}
            >
              <GitBranch size={12} /> Changes
            </button>
          </div>
        </div>

        <div className="chat-scroll">
          <div className="chat-column">
            {connError && (
              <div style={{ fontSize: 12.5, color: "var(--warning)", padding: "10px 14px", borderRadius: 10, border: "1px solid var(--hairline)", background: "var(--surface)" }}>
                Daemon offline: {connError}
              </div>
            )}

            {messages.length === 0 ? (
              <div className="empty-state">
                <SoteriaLogo size={44} state="idle" />
                <div style={{ fontSize: 20, fontWeight: 600, letterSpacing: "-0.02em" }}>
                  What are we building today?
                </div>
                <div style={{ fontSize: 13, color: "var(--text-tertiary)", maxWidth: 420 }}>
                  Full coding agent, per-thread diffs, and Windows Wingman voice control powered by Soteria&apos;s Rust engine.
                </div>
              </div>
            ) : (
              messages.map((m) =>
                m.role === "user" ? (
                  <div className="msg-user" key={m.id}>{m.content}</div>
                ) : (
                  <div className="msg-assistant" key={m.id}>
                    <div style={{ marginTop: 2, flexShrink: 0 }}>
                      <SoteriaLogo size={18} state="idle" />
                    </div>
                    <div style={{ minWidth: 0, flex: 1 }}>{m.content}</div>
                  </div>
                ),
              )
            )}
          </div>
        </div>

        <div className="composer-wrap">
          <div className="composer">
            <textarea
              value={draft}
              onChange={(e) => setDraft(e.target.value)}
              placeholder="Ask Soteria anything…"
              onKeyDown={(e) => {
                if (e.key === "Enter" && !e.shiftKey) {
                  e.preventDefault();
                  void sendPrompt();
                }
              }}
            />
            <div className="composer-bar">
              <span style={{ fontSize: 11.5, color: "var(--text-tertiary)" }}>
                {activeSession?.model || "Default model"}
              </span>
              <button
                className="primary-btn"
                disabled={!streaming && !draft.trim()}
                onClick={() => {
                  if (streaming && activeSession) {
                    void daemonRpc("turn.cancel", { session_id: activeSession.id });
                  } else {
                    void sendPrompt();
                  }
                }}
              >
                {streaming ? <Square size={11} fill="currentColor" /> : <ArrowUp size={13} />}
              </button>
            </div>
          </div>
        </div>
      </main>

      {showInspector && (
        <ChangesInspector
          report={diffReport}
          scope={diffScope}
          loading={diffLoading}
          onScopeChange={(s) => {
            setDiffScope(s);
            void refreshDiff(activeSession, s);
          }}
          onRefresh={() => void refreshDiff()}
          onClose={() => setShowInspector(false)}
        />
      )}

      {showSettings && (
        <SettingsModal
          settings={settings}
          onChange={setSettings}
          onClose={() => setShowSettings(false)}
        />
      )}
    </div>
  );
};
