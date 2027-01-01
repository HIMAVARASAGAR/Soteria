import React, { useState } from "react";
import { ChevronDown, ChevronRight, RefreshCw, X } from "lucide-react";
import type { WorkspaceDiffReport } from "../lib/ipc";

interface Props {
  report: WorkspaceDiffReport | null;
  scope: "agent" | "uncommitted" | "branch";
  loading: boolean;
  onScopeChange: (scope: "agent" | "uncommitted" | "branch") => void;
  onRefresh: () => void;
  onClose: () => void;
}

export const ChangesInspector: React.FC<Props> = ({
  report,
  scope,
  loading,
  onScopeChange,
  onRefresh,
  onClose,
}) => {
  const [expanded, setExpanded] = useState<Record<string, boolean>>({});

  return (
    <aside className="inspector">
      <div className="topbar" style={{ borderBottom: "1px solid var(--hairline)" }}>
        <span style={{ fontSize: 12.5, fontWeight: 600 }}>Changes</span>
        <div style={{ display: "flex", gap: 2 }}>
          <button className="icon-btn" onClick={onRefresh} title="Refresh diff">
            <RefreshCw size={13} />
          </button>
          <button className="icon-btn" onClick={onClose} title="Close inspector">
            <X size={13} />
          </button>
        </div>
      </div>

      <div style={{ padding: 10 }}>
        <div className="segmented">
          {(["agent", "uncommitted", "branch"] as const).map((s) => (
            <button
              key={s}
              className={scope === s ? "active" : ""}
              onClick={() => onScopeChange(s)}
            >
              {s === "agent" ? "Agent" : s === "uncommitted" ? "Uncommitted" : "Branch"}
            </button>
          ))}
        </div>
      </div>

      <div style={{ padding: "0 12px 12px", flex: 1, overflowY: "auto", display: "flex", flexDirection: "column", gap: 8 }}>
        {loading && !report ? (
          <div style={{ fontSize: 12, color: "var(--text-tertiary)", padding: 12 }}>
            Checking changes…
          </div>
        ) : !report || report.files.length === 0 ? (
          <div style={{ fontSize: 12, color: "var(--text-tertiary)", padding: 12, textAlign: "center" }}>
            {scope === "agent"
              ? "No agent edits in this thread yet."
              : report?.is_git === false
                ? "Not a Git repository."
                : "Working tree is clean."}
          </div>
        ) : (
          <>
            <div style={{ display: "flex", justifyContent: "space-between", fontSize: 12, padding: "2px 4px" }}>
              <span style={{ color: "var(--text-secondary)" }}>
                {report.file_count} {report.file_count === 1 ? "file" : "files"}
              </span>
              <span className="diff-mini">
                <span className="diff-add">+{report.total_added}</span>
                <span className="diff-del">-{report.total_removed}</span>
              </span>
            </div>
            {report.files.map((file, idx) => {
              const isOpen = expanded[file.path] ?? idx === 0;
              return (
                <div className="diff-card" key={file.path}>
                  <button
                    className="thread-row"
                    style={{ borderRadius: 0, padding: "7px 8px" }}
                    onClick={() => setExpanded((prev) => ({ ...prev, [file.path]: !isOpen }))}
                  >
                    {isOpen ? <ChevronDown size={12} /> : <ChevronRight size={12} />}
                    <span className="thread-title" style={{ fontSize: 11.5 }}>{file.path}</span>
                    <span className="diff-mini">
                      <span className="diff-add">+{file.added}</span>
                      <span className="diff-del">-{file.removed}</span>
                    </span>
                  </button>
                  {isOpen &&
                    file.hunks.map((h, hIdx) => (
                      <div key={hIdx} style={{ borderTop: "1px solid var(--hairline)" }}>
                        <div className="diff-line" style={{ color: "var(--text-tertiary)", background: "var(--canvas)" }}>
                          {h.header}
                        </div>
                        {h.lines.map((l, lIdx) => (
                          <div
                            key={lIdx}
                            className={`diff-line ${l.kind === "add" ? "add" : l.kind === "del" ? "del" : ""}`}
                          >
                            {l.kind === "add" ? "+" : l.kind === "del" ? "-" : " "}
                            {l.text}
                          </div>
                        ))}
                      </div>
                    ))}
                </div>
              );
            })}
          </>
        )}
      </div>
    </aside>
  );
};
