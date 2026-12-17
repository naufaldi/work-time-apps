import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type {
  AuthMode,
  AuthView,
  CalendarView,
  CommandError,
  DrinkInput,
  ExportFormat,
  GapAnswer,
  HistoryWeek,
  MiniAction,
  MiniView,
  NotifyView,
  SavedExport,
  Scenery,
  Serving,
  Snapshot,
  SyncView,
  WaterKind,
  WaterSettings,
} from "./types";

const SNAPSHOT_EVENT = "timer://snapshot";
const CONFIRM_QUIT_EVENT = "app://confirm-quit";
const AUTH_EVENT = "auth://state";
const CALENDAR_EVENT = "calendar://state";

const PREVIEW_CALENDAR: CalendarView = {
  status: "unavailable",
  epoch: 0,
  email: null,
  meetings: [],
  fetchedAtMs: null,
  stale: false,
  message: "Calendar isn't available in the browser preview.",
};
const previewCalendar = () => Promise.resolve(PREVIEW_CALENDAR);

/** The browser preview has no OS to notify through, so it says so instead of pretending. */
const PREVIEW_NOTIFY: NotifyView = {
  enabled: false,
  platform: "preview",
  permission: "unknown",
  canRequest: false,
  canOpenSettings: false,
  detail: null,
};
const previewNotify = () => Promise.resolve(PREVIEW_NOTIFY);
const SYNC_EVENT = "sync://state";

/** True in the UI-only browser preview, where the Rust engine runs behind an HTTP bridge. */
export const isPreview = typeof window !== "undefined" && !("__TAURI_INTERNALS__" in window);

/** The Tauri window this renderer runs in ("main" or "mini"). The browser preview picks one
 * with `?window=mini`. Read from Tauri's injected metadata, so it needs no command. */
export function windowLabel(): string {
  if (isPreview) return new URLSearchParams(window.location.search).get("window") ?? "main";
  const internals = (
    window as unknown as {
      __TAURI_INTERNALS__?: { metadata?: { currentWindow?: { label?: string } } };
    }
  ).__TAURI_INTERNALS__;
  return internals?.metadata?.currentWindow?.label ?? "main";
}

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
  startFocus: (taskId: string | null, category: string | null = null) =>
    call<Snapshot>("start_focus", { args: { taskId, category } }),
  linkSession: (sessionId: string, taskId: string | null) =>
    call<Snapshot>("link_session", { args: { sessionId, taskId } }),
  setSessionCategory: (sessionId: string, category: string) =>
    call<Snapshot>("set_session_category", { args: { sessionId, category } }),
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
  renameTask: (taskId: string, title: string) =>
    call<Snapshot>("task_rename", { args: { taskId, title } }),
  deleteTask: (taskId: string) => call<Snapshot>("task_delete", { args: { taskId } }),
  archiveTasks: (taskIds: string[]) => call<Snapshot>("tasks_archive", { args: { taskIds } }),
  restoreTasks: (taskIds: string[]) => call<Snapshot>("tasks_restore", { args: { taskIds } }),
  history: (day: string) => call<HistoryWeek>("history_query", { args: { day } }),
  logDrink: (drink: DrinkInput = {}) =>
    call<Snapshot>("water_log", { args: { kind: "drank", nudgeId: null, ...drink } }),
  removeDrink: (drinkId: string) => call<Snapshot>("water_remove", { args: { drinkId } }),
  restoreDrink: (drinkId: string) => call<Snapshot>("water_restore", { args: { drinkId } }),
  waterServings: (servings: Serving[], defaultId: string) =>
    call<Snapshot>("water_servings", { args: { servings, defaultId } }),
  waterTarget: (drinks: number | null, ml: number | null) =>
    call<Snapshot>("water_target", { args: { drinks, ml } }),
  waterHours: (from: number | null, to: number | null) =>
    call<Snapshot>("water_hours", { args: { from, to } }),
  undoDrink: (drinkId: string) => call<Snapshot>("water_undo", { args: { drinkId } }),
  setScenery: (scenery: Scenery) => call<Snapshot>("set_scenery", { args: { scenery } }),
  answerNudge: (nudgeId: string, kind: WaterKind) =>
    call<Snapshot>("water_log", { args: { kind, nudgeId } }),
  waterSettings: (settings: WaterSettings) => call<Snapshot>("water_settings", { args: settings }),
  requestQuit: () => call<void>("request_quit"),
  confirmQuit: () => call<void>("confirm_quit"),
  authState: () => call<AuthView>("auth_state"),
  authStart: (mode: AuthMode) => call<AuthView>("auth_start", { args: { mode } }),
  authCancel: () => call<AuthView>("auth_cancel"),
  authSignOut: (deleteData: boolean) => call<AuthView>("auth_sign_out", { args: { deleteData } }),
  calendarState: () => (isPreview ? previewCalendar() : call<CalendarView>("calendar_state")),
  calendarConnect: () => call<CalendarView>("calendar_connect"),
  calendarCancel: () => call<CalendarView>("calendar_cancel"),
  calendarDisconnect: () => call<CalendarView>("calendar_disconnect"),
  calendarRefresh: () => (isPreview ? previewCalendar() : call<CalendarView>("calendar_refresh")),
  syncState: () => call<SyncView>("sync_state"),
  syncNow: () => call<SyncView>("sync_now"),
  syncMergeLocal: (accept: boolean) => call<SyncView>("sync_merge_local", { args: { accept } }),
  exportData: (format: ExportFormat) => call<SavedExport>("export_data", { args: { format } }),
  accountDelete: (confirmedPending: number) =>
    call<AuthView>("account_delete", { args: { confirmedPending } }),
  previewAdvance: (ms: number) => call<Snapshot>("preview_advance", { ms }),
  miniOpen: () => call<void>("mini_open"),
  miniPrimary: (shown: MiniAction) => call<Snapshot>("mini_primary", { args: { shown } }),
  miniShowMain: () => call<void>("mini_show_main"),
  miniState: () => call<MiniView>("mini_state"),
  miniSetOnTop: (alwaysOnTop: boolean) =>
    call<MiniView>("mini_set_on_top", { args: { alwaysOnTop } }),
  notifyState: () => (isPreview ? previewNotify() : call<NotifyView>("notifications_state")),
  notifySet: (enabled: boolean) =>
    isPreview ? previewNotify() : call<NotifyView>("notifications_set", { args: { enabled } }),
  notifyRequest: () => (isPreview ? previewNotify() : call<NotifyView>("notifications_request")),
  notifyOpenSettings: () => call<void>("notifications_open_settings"),
  notifyTest: () => call<void>("notifications_test"),
};

/** Subscribes to Rust events; returns a cleanup that unlistens once the listener is ready.
 * Only the handlers given are listened for, so the mini window hears timer snapshots alone. */
export function subscribe(handlers: {
  onSnapshot?: (s: Snapshot) => void;
  onConfirmQuit?: () => void;
  onAuth?: (a: AuthView) => void;
  onSync?: (s: SyncView) => void;
}): () => void {
  const { onSnapshot, onConfirmQuit, onAuth, onSync } = handlers;
  if (isPreview) {
    if (!onSnapshot) return () => undefined;
    const id = window.setInterval(() => {
      api.getSnapshot().then(onSnapshot, () => undefined);
    }, 1000);
    return () => window.clearInterval(id);
  }
  let active = true;
  const pending = [
    onSnapshot && listen<Snapshot>(SNAPSHOT_EVENT, (e) => onSnapshot(e.payload)),
    onConfirmQuit && listen(CONFIRM_QUIT_EVENT, () => onConfirmQuit()),
    onAuth && listen<AuthView>(AUTH_EVENT, (e) => onAuth(e.payload)),
    onSync && listen<SyncView>(SYNC_EVENT, (e) => onSync(e.payload)),
  ].filter((p) => p !== undefined);
  return () => {
    if (!active) return;
    active = false;
    for (const p of pending) p.then((unlisten) => unlisten());
  };
}

/** Subscribes to Calendar view updates from Rust; returns a cleanup like \`subscribe\`. */
export function subscribeCalendar(onCalendar: (v: CalendarView) => void): () => void {
  if (isPreview) return () => undefined;
  let active = true;
  const pending = listen<CalendarView>(CALENDAR_EVENT, (e) => onCalendar(e.payload));
  return () => {
    if (!active) return;
    active = false;
    pending.then((unlisten) => unlisten());
  };
}
