import type { Snapshot, TaskView } from "./types";

const MIN = 60_000;

/** Countdown text. Rounds up so 24:59.2 reads 25:00 and 0:00 shows only at the deadline. */
export function clock(ms: number): string {
  const s = Math.max(0, Math.ceil(ms / 1000));
  const m = Math.floor(s / 60);
  return `${String(m).padStart(2, "0")}:${String(s % 60).padStart(2, "0")}`;
}

/** Elapsed Outside-cycle time, "+m:ss". */
export function since(ms: number): string {
  const s = Math.max(0, Math.floor(ms / 1000));
  return `+${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`;
}

export function minutes(ms: number): string {
  const m = Math.floor(Math.max(0, ms) / MIN);
  if (m < 60) return `${m}m`;
  const h = Math.floor(m / 60);
  return m % 60 === 0 ? `${h}h` : `${h}h ${m % 60}m`;
}

export function hhmm(epochMs: number): string {
  const d = new Date(epochMs);
  return `${String(d.getHours()).padStart(2, "0")}:${String(d.getMinutes()).padStart(2, "0")}`;
}

/** D5: "took 2 Pomodoros · 58m (10m partial)". */
export function effort(t: Pick<TaskView, "pomodoros" | "focusMs" | "partialMs">): string {
  if (t.pomodoros === 0 && t.focusMs < MIN) return "not started";
  const p = `took ${t.pomodoros} ${t.pomodoros === 1 ? "Pomodoro" : "Pomodoros"}`;
  const partial = t.partialMs >= MIN ? ` (${minutes(t.partialMs)} partial)` : "";
  return `${p} · ${minutes(t.focusMs)}${partial}`;
}

/** Live view of a snapshot at `now` on the engine's clock. The renderer never advances the timer. */
export interface Live {
  remainingMs: number;
  sinceMs: number;
  progress: number;
}

const FOCUS_MS = 25 * MIN;
const BREAK_MS = 5 * MIN;

export function live(s: Snapshot, now: number): Live {
  switch (s.phase) {
    case "focus": {
      const remainingMs = s.paused
        ? (s.remainingMs ?? 0)
        : Math.max(0, (s.deadlineMs ?? now) - now);
      return { remainingMs, sinceMs: 0, progress: 1 - remainingMs / FOCUS_MS };
    }
    case "focusOver":
      return { remainingMs: 0, sinceMs: Math.max(0, now - (s.gapStartMs ?? now)), progress: 1 };
    case "break": {
      const remainingMs = Math.max(0, (s.breakDeadlineMs ?? now) - now);
      return { remainingMs, sinceMs: 0, progress: 1 - remainingMs / BREAK_MS };
    }
    case "gapPending":
      return {
        remainingMs: s.remainingMs ?? 0,
        sinceMs: 0,
        progress: 1 - (s.remainingMs ?? 0) / FOCUS_MS,
      };
    default:
      return { remainingMs: FOCUS_MS, sinceMs: 0, progress: 0 };
  }
}
