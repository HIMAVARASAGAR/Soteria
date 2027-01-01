import React, { useEffect, useState } from "react";
import { RefreshCw, X } from "lucide-react";
import { daemonRpc, type WingmanSTTStatus } from "../lib/ipc";
import { listAudioInputs, type AudioInputDevice, type WingmanInputMode, type WingmanSTTEngine } from "../lib/voice";

export interface AppSettings {
  theme: "dark" | "light";
  micDeviceId: string;
  inputMode: WingmanInputMode;
  sttEngine: WingmanSTTEngine;
  sttEndpoint: string;
  sttModel: string;
  endpointSilenceSeconds: number;
  vadSensitivity: number;
  vocabulary: string;
  ttsEnabled: boolean;
}

interface Props {
  settings: AppSettings;
  onChange: (next: AppSettings) => void;
  onClose: () => void;
}

type Tab = "general" | "models" | "voice" | "advanced";

export const SettingsModal: React.FC<Props> = ({ settings, onChange, onClose }) => {
  const [tab, setTab] = useState<Tab>("voice");
  const [mics, setMics] = useState<AudioInputDevice[]>([]);
  const [sttStatus, setSttStatus] = useState<WingmanSTTStatus | null>(null);

  const refreshAudio = async () => {
    setMics(await listAudioInputs().catch(() => []));
    try {
      const s = await daemonRpc<WingmanSTTStatus>("wingman.stt_status", {
        local_endpoint: settings.sttEndpoint || undefined,
      });
      setSttStatus(s);
    } catch {
      setSttStatus(null);
    }
  };

  useEffect(() => {
    if (tab === "voice") void refreshAudio();
  }, [tab]);

  const update = <K extends keyof AppSettings>(key: K, value: AppSettings[K]) => {
    onChange({ ...settings, [key]: value });
  };

  return (
    <div className="modal-backdrop" onClick={onClose}>
      <div className="settings-modal" onClick={(e) => e.stopPropagation()}>
        <div style={{ background: "var(--sidebar)", borderRight: "1px solid var(--hairline)", padding: 12, display: "flex", flexDirection: "column", gap: 4 }}>
          <div style={{ fontSize: 13.5, fontWeight: 600, padding: "6px 10px 10px" }}>Settings</div>
          {(
            [
              ["general", "General"],
              ["models", "Models"],
              ["voice", "Voice & Wingman"],
              ["advanced", "Advanced"],
            ] as [Tab, string][]
          ).map(([id, label]) => (
            <button
              key={id}
              className={`thread-row ${tab === id ? "active" : ""}`}
              onClick={() => setTab(id)}
            >
              {label}
            </button>
          ))}
        </div>

        <div style={{ display: "flex", flexDirection: "column", minHeight: 0 }}>
          <div className="topbar" style={{ borderBottom: "1px solid var(--hairline)", padding: "0 18px" }}>
            <span style={{ fontSize: 14, fontWeight: 600 }}>
              {tab === "general" ? "General" : tab === "models" ? "Models" : tab === "voice" ? "Voice & Wingman" : "Advanced"}
            </span>
            <button className="icon-btn" onClick={onClose}>
              <X size={15} />
            </button>
          </div>

          <div style={{ padding: 20, overflowY: "auto", display: "flex", flexDirection: "column", gap: 16 }}>
            {tab === "general" && (
              <>
                <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center" }}>
                  <div>
                    <div style={{ fontSize: 13, fontWeight: 500 }}>Appearance</div>
                    <div style={{ fontSize: 11.5, color: "var(--text-tertiary)" }}>Switch between Obsidian Dark and Daylight Light.</div>
                  </div>
                  <div className="segmented" style={{ width: 170 }}>
                    <button className={settings.theme === "dark" ? "active" : ""} onClick={() => update("theme", "dark")}>Dark</button>
                    <button className={settings.theme === "light" ? "active" : ""} onClick={() => update("theme", "light")}>Light</button>
                  </div>
                </div>
                <div style={{ fontSize: 12, color: "var(--text-tertiary)" }}>
                  Global Wingman Shortcut: <span className="kbd">Ctrl</span> + <span className="kbd">Space</span>
                </div>
              </>
            )}

            {tab === "voice" && (
              <>
                <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center", gap: 10 }}>
                  <span style={{ fontSize: 13, fontWeight: 500 }}>Microphone</span>
                  <div style={{ display: "flex", gap: 6, alignItems: "center" }}>
                    <select
                      value={settings.micDeviceId}
                      onChange={(e) => update("micDeviceId", e.target.value)}
                      style={{ background: "var(--elevated)", border: "1px solid var(--border-strong)", borderRadius: 8, padding: "5px 8px", fontSize: 12 }}
                    >
                      <option value="">System Default</option>
                      {mics.map((m) => (
                        <option key={m.deviceId} value={m.deviceId}>{m.label}</option>
                      ))}
                    </select>
                    <button className="icon-btn" onClick={() => void refreshAudio()} title="Refresh microphones">
                      <RefreshCw size={13} />
                    </button>
                  </div>
                </div>

                <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center" }}>
                  <span style={{ fontSize: 13, fontWeight: 500 }}>Input mode</span>
                  <div className="segmented" style={{ width: 270 }}>
                    <button className={settings.inputMode === "hands_free" ? "active" : ""} onClick={() => update("inputMode", "hands_free")}>Hands-Free</button>
                    <button className={settings.inputMode === "push_to_talk" ? "active" : ""} onClick={() => update("inputMode", "push_to_talk")}>Push-to-Talk</button>
                    <button className={settings.inputMode === "type_only" ? "active" : ""} onClick={() => update("inputMode", "type_only")}>Type Only</button>
                  </div>
                </div>

                <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center" }}>
                  <div>
                    <div style={{ fontSize: 13, fontWeight: 500 }}>Transcription engine</div>
                    <div style={{ fontSize: 11.5, color: "var(--text-tertiary)" }}>
                      {sttStatus?.cloud_whisper_ready
                        ? `Cloud Whisper ready (${sttStatus.cloud_provider ?? "API"} · ${sttStatus.cloud_default_model ?? "whisper"})`
                        : sttStatus?.local_whisper_ready
                          ? `Local Whisper ready (${sttStatus.local_whisper_backend ?? "local"})`
                          : "Configure Groq/OpenAI key in CLI/env or run local Whisper server."}
                    </div>
                  </div>
                  <select
                    value={settings.sttEngine}
                    onChange={(e) => update("sttEngine", e.target.value as WingmanSTTEngine)}
                    style={{ background: "var(--elevated)", border: "1px solid var(--border-strong)", borderRadius: 8, padding: "5px 8px", fontSize: 12 }}
                  >
                    <option value="cloud_whisper">Cloud Whisper</option>
                    <option value="local_whisper">Local Whisper</option>
                  </select>
                </div>

                <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center", gap: 12 }}>
                  <span style={{ fontSize: 13, fontWeight: 500 }}>Endpoint silence</span>
                  <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
                    <input
                      type="range"
                      min={0.6}
                      max={3.5}
                      step={0.05}
                      value={settings.endpointSilenceSeconds}
                      onChange={(e) => update("endpointSilenceSeconds", Number(e.target.value))}
                      style={{ width: 170 }}
                    />
                    <span style={{ fontFamily: "ui-monospace, monospace", fontSize: 11.5, width: 42, textAlign: "right" }}>
                      {settings.endpointSilenceSeconds.toFixed(2)}s
                    </span>
                  </div>
                </div>

                <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center", gap: 12 }}>
                  <span style={{ fontSize: 13, fontWeight: 500 }}>Mic sensitivity</span>
                  <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
                    <input
                      type="range"
                      min={0}
                      max={1}
                      step={0.05}
                      value={settings.vadSensitivity}
                      onChange={(e) => update("vadSensitivity", Number(e.target.value))}
                      style={{ width: 170 }}
                    />
                    <span style={{ fontFamily: "ui-monospace, monospace", fontSize: 11.5, width: 42, textAlign: "right" }}>
                      {Math.round(settings.vadSensitivity * 100)}%
                    </span>
                  </div>
                </div>

                <label style={{ display: "flex", flexDirection: "column", gap: 6, fontSize: 13, fontWeight: 500 }}>
                  Vocabulary hints
                  <input
                    value={settings.vocabulary}
                    onChange={(e) => update("vocabulary", e.target.value)}
                    placeholder="Soteria, Wingman, TypeScript, PowerShell..."
                    style={{ background: "var(--elevated)", border: "1px solid var(--border-strong)", borderRadius: 8, padding: "7px 10px", fontSize: 12.5, fontWeight: 400 }}
                  />
                </label>

                <label style={{ display: "flex", justifyContent: "space-between", alignItems: "center", fontSize: 13, fontWeight: 500 }}>
                  Voice replies (TTS)
                  <input
                    type="checkbox"
                    checked={settings.ttsEnabled}
                    onChange={(e) => update("ttsEnabled", e.target.checked)}
                  />
                </label>
              </>
            )}

            {tab === "models" && (
              <div style={{ fontSize: 12.5, color: "var(--text-secondary)", lineHeight: 1.6 }}>
                Model profiles and API keys are managed by the unified Rust daemon (`soteria.exe`).
                Run <code>soteria</code> in Windows Terminal to add/edit provider profiles stored securely in Windows Credential Manager / daemon storage.
              </div>
            )}

            {tab === "advanced" && (
              <div style={{ fontSize: 12.5, color: "var(--text-secondary)", lineHeight: 1.6 }}>
                <div><strong>Version:</strong> 0.19.0-beta.4 (Windows Tauri v2)</div>
                <div><strong>IPC:</strong> Windows Named Pipe (<code>\\.\pipe\soteria-&lt;user&gt;</code>)</div>
                <div><strong>Capture exclusion:</strong> <code>WDA_EXCLUDEFROMCAPTURE</code> enabled on Wingman overlay</div>
                <div><strong>Computer Use:</strong> Win32 <code>SendInput</code> + <code>EnumWindows</code> + <code>ShellExecuteW</code></div>
              </div>
            )}
          </div>
        </div>
      </div>
    </div>
  );
};
