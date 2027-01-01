import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

export interface DaemonStatus {
  connected: boolean;
  endpoint: string;
}

export interface SessionItem {
  id: string;
  cwd: string;
  workspaceRoot?: string | null;
  title?: string | null;
  model?: string | null;
  provider?: string | null;
  updatedAt: string;
  agentAdded?: number;
  agentRemoved?: number;
  agentFiles?: number;
}

export interface ProjectGroup {
  root: string;
  name: string;
  branch?: string | null;
  diff_added: number;
  diff_removed: number;
  diff_files: number;
  agent_added: number;
  agent_removed: number;
  agent_files: number;
  sessions: SessionItem[];
}

export interface DiffLine {
  kind: "add" | "del" | "ctx";
  old_line?: number | null;
  new_line?: number | null;
  text: string;
}

export interface DiffHunk {
  header: string;
  lines: DiffLine[];
}

export interface DiffFileEntry {
  path: string;
  status: string;
  added: number;
  removed: number;
  hunks: DiffHunk[];
}

export interface WorkspaceDiffReport {
  is_git: boolean;
  root: string;
  branch?: string | null;
  base_branch?: string | null;
  scope: "agent" | "uncommitted" | "branch" | string;
  total_added: number;
  total_removed: number;
  file_count: number;
  untracked_count: number;
  truncated: boolean;
  files: DiffFileEntry[];
}

export interface WingmanSTTStatus {
  apple_enhanced: boolean;
  apple_on_device: boolean;
  cloud_whisper_ready: boolean;
  cloud_provider?: string | null;
  cloud_default_model?: string | null;
  local_whisper_ready: boolean;
  local_whisper_backend?: string | null;
  local_whisper_hint?: string | null;
}

export interface WingmanTranscribeResponse {
  ok: boolean;
  text: string;
  engine_used: string;
  latency_ms: number;
  error_kind?: string | null;
  message?: string | null;
}

export async function daemonConnect(): Promise<DaemonStatus> {
  return invoke<DaemonStatus>("daemon_connect");
}

export async function daemonRpc<T = unknown>(
  method: string,
  params: Record<string, unknown> = {},
): Promise<T> {
  return invoke<T>("daemon_rpc", { method, params });
}

export async function toggleWingmanWindow(): Promise<boolean> {
  return invoke<boolean>("toggle_wingman_window");
}

export async function onDaemonEvent(
  handler: (event: { method: string; params: Record<string, unknown> }) => void,
): Promise<UnlistenFn> {
  return listen("soteria://daemon-event", (ev) => {
    handler(ev.payload as { method: string; params: Record<string, unknown> });
  });
}
