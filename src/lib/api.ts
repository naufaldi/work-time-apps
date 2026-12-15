import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type { AuthMode, AuthView, CommandError, GapAnswer, Snapshot } from "./types";

const SNAPSHOT_EVENT = "timer://snapshot";
const CONFIRM_QUIT_EVENT = "app://confirm-quit";
const AUTH_EVENT = "auth://state";

/** True in the UI-only browser preview, where the Rust engine runs behind an HTTP bridge. */
export const isPreview = typeof window !== "undefined" && !("__TAURI_INTERNALS__" in window);

export function isCommandError(e: unknown): e is CommandError {
  return typeof e === "object" && e !== null && "code" in e && "message" in e;
}

export function errorMessage(e: unknown): string {
  if (isCommandError(e)) return e.message;
  return "Something went wrong. Try again.";
}

async function call<T>(cmd: string, body?: Record<string, unknown>): Promise<T> {
  if (!isPreview) return invoke<T>(cmd, body);
  const res = await fetch(`/api/${cmd}`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify(body ?? {}),
  });
  const json = (await res.json()) as T;
  if (!res.ok) throw json;
  return json;
}

export const api = {
  getSnapshot: () => call<Snapshot>("get_snapshot"),
  startFocus: (taskId: string | null) => call<Snapshot>("start_focus", { args: { taskId } }),
  pause: () => call<Snapshot>("pause"),
  resume: () => call<Snapshot>("resume"),
  finish: () => call<Snapshot>("finish"),
  startBreak: () => call<Snapshot>("start_break"),
  setExtraFocus: (gapId: string, minutes: number) =>
    call<Snapshot>("set_extra_focus", { args: { gapId, minutes } }),
  resolveGap: (answer: GapAnswer) => call<Snapshot>("resolve_gap", { args: { answer } }),
  createTask: (title: string, estimate: number | null) =>
    call<Snapshot>("task_create", { args: { title, estimate } }),
  setTaskDone: (taskId: string, done: boolean) =>
    call<Snapshot>("task_set_done", { args: { taskId, done } }),
  requestQuit: () => call<void>("request_quit"),
  confirmQuit: () => call<void>("confirm_quit"),
  authState: () => call<AuthView>("auth_state"),
  authStart: (mode: AuthMode) => call<AuthView>("auth_start", { args: { mode } }),
  authCancel: () => call<AuthView>("auth_cancel"),
  authSignOut: (deleteData: boolean) => call<AuthView>("auth_sign_out", { args: { deleteData } }),
  previewAdvance: (ms: number) => call<Snapshot>("preview_advance", { ms }),
};

/** Subscribes to Rust events; returns a cleanup that unlistens once the listener is ready. */
export function subscribe(handlers: {
  onSnapshot: (s: Snapshot) => void;
  onConfirmQuit: () => void;
  onAuth: (a: AuthView) => void;
}): () => void {
  if (isPreview) {
    const id = window.setInterval(() => {
      api.getSnapshot().then(handlers.onSnapshot, () => undefined);
    }, 1000);
    return () => window.clearInterval(id);
  }
  let active = true;
  const pending = [
    listen<Snapshot>(SNAPSHOT_EVENT, (e) => handlers.onSnapshot(e.payload)),
    listen(CONFIRM_QUIT_EVENT, () => handlers.onConfirmQuit()),
    listen<AuthView>(AUTH_EVENT, (e) => handlers.onAuth(e.payload)),
  ];
  return () => {
    if (!active) return;
    active = false;
    for (const p of pending) p.then((unlisten) => unlisten());
  };
}
