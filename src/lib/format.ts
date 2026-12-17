import type { Snapshot, TaskView } from "./types";

const MIN = 60_000;

/** Countdown text. Rounds up so 24:59.2 reads 25:00 and 0:00 shows only at the deadline. */
export function clock(ms: number): string {
  const s = Math.max(0, Math.ceil(ms / 1000));
  const m = Math.floor(s / 60);
  return `${String(m).padStart(2, "0")}:${String(s % 60).padStart(2, "0")}`;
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

/** History durations, as US-119 writes them: "25min", "0min", "1h 5min". Time under a
 * minute reads "<1min", so a short stop never looks like nothing. */
export function duration(ms: number): string {
  if (ms > 0 && ms < MIN) return "<1min";
  const m = Math.floor(Math.max(0, ms) / MIN);
  if (m < 60) return `${m}min`;
  const h = Math.floor(m / 60);
  return m % 60 === 0 ? `${h}h` : `${h}h ${m % 60}min`;
}

/** Share of the day's time. Nothing to compare against reads "—", never NaN, ∞ or 100%. */
export function share(part: number, total: number): string {
  if (part <= 0 || total <= 0) return "—";
  return `${Math.round((part / total) * 100)}%`;
}

/** "13:58 → 14:23". */
export function span(startMs: number, endMs: number): string {
  return `${hhmm(startMs)} → ${hhmm(endMs)}`;
}

/** Local calendar day "YYYY-MM-DD" of an instant. */
export function localDay(epochMs: number): string {
  const d = new Date(epochMs);
  const p = (n: number) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())}`;
}

function civil(day: string): Date {
  const [y, m, d] = day.split("-").map(Number);
  return new Date(Date.UTC(y ?? 1970, (m ?? 1) - 1, d ?? 1));
}

/** Calendar arithmetic on "YYYY-MM-DD", free of time zones and DST. */
export function shiftDay(day: string, days: number): string {
  const d = civil(day);
  d.setUTCDate(d.getUTCDate() + days);
  return d.toISOString().slice(0, 10);
}

/** Monday of the Mon–Sun week holding `day`. */
export function weekStartOf(day: string): string {
  return shiftDay(day, -((civil(day).getUTCDay() + 6) % 7));
}

const WEEKDAYS = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
const MONTHS = [
  "January",
  "February",
  "March",
  "April",
  "May",
  "June",
  "July",
  "August",
  "September",
  "October",
  "November",
  "December",
];

export function dayParts(day: string): {
  weekday: string;
  short: string;
  date: number;
  month: string;
  year: number;
} {
  const d = civil(day);
  const weekday = WEEKDAYS[d.getUTCDay()] ?? "";
  return {
    weekday,
    short: weekday.slice(0, 3).toUpperCase(),
    date: d.getUTCDate(),
    month: MONTHS[d.getUTCMonth()] ?? "",
    year: d.getUTCFullYear(),
  };
}

/** "Monday, 14 December 2026". */
export function longDay(day: string): string {
  const p = dayParts(day);
  return `${p.weekday}, ${p.date} ${p.month} ${p.year}`;
}

/** "14–20 Dec 2026", or "28 Dec – 3 Jan 2027" across months. */
export function weekRange(weekStart: string): string {
  const a = dayParts(weekStart);
  const b = dayParts(shiftDay(weekStart, 6));
  const mon = (m: string) => m.slice(0, 3);
  if (a.month === b.month) return `${a.date}–${b.date} ${mon(b.month)} ${b.year}`;
  const left =
    a.year === b.year ? `${a.date} ${mon(a.month)}` : `${a.date} ${mon(a.month)} ${a.year}`;
  return `${left} – ${b.date} ${mon(b.month)} ${b.year}`;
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
  progress: number;
}

/** The static focus-done line: the credited 25 minutes and the actual finish time. Never counts
 * overtime. `gapStartMs` is the focus deadline, when the countdown reached 25:00. */
export function completionLine(s: Pick<Snapshot, "gapStartMs">): string {
  return s.gapStartMs === null
    ? "25 min complete"
    : `25 min complete · finished ${hhmm(s.gapStartMs)}`;
}

export function pastFocusReceipt(finish: number | null, now: number): string | null {
  if (finish === null) return null;
  const day = localDay(finish);
  const today = localDay(now);
  if (day >= today) return null;
  const p = dayParts(day);
  const date = day === shiftDay(today, -1) ? "Yesterday" : `${p.date} ${p.month} ${p.year}`;
  return `${date} · 25 min finished at ${hhmm(finish)}`;
}

/** The big clock on Scene and the mini window: time left, a stopped 25:00 once focus is done or
 * when nothing runs. */
export function dial(s: Snapshot, l: Live): string {
  if (s.phase === "focusOver" || s.phase === "idle" || s.phase === "breakOver") return "25:00";
  return clock(l.remainingMs);
}

/** The header clock next to Scene: the running countdown, a stopped 25:00 once focus is done,
 * or nothing when the header has no clock to show. */
export function navClock(s: Snapshot, l: Live): string {
  if (s.phase === "focus" || s.phase === "break") return clock(l.remainingMs);
  if (s.phase === "focusOver") return "25:00";
  return "";
}

const FOCUS_MS = 25 * MIN;
const BREAK_MS = 5 * MIN;

export function live(s: Snapshot, now: number): Live {
  switch (s.phase) {
    case "focus": {
      const remainingMs = s.paused
        ? (s.remainingMs ?? 0)
        : Math.max(0, (s.deadlineMs ?? now) - now);
      return { remainingMs, progress: 1 - remainingMs / FOCUS_MS };
    }
    case "focusOver":
      return { remainingMs: 0, progress: 1 };
    case "break": {
      const remainingMs = Math.max(0, (s.breakDeadlineMs ?? now) - now);
      return { remainingMs, progress: 1 - remainingMs / BREAK_MS };
    }
    case "gapPending":
      return {
        remainingMs: s.remainingMs ?? 0,
        progress: 1 - (s.remainingMs ?? 0) / FOCUS_MS,
      };
    default:
      return { remainingMs: FOCUS_MS, progress: 0 };
  }
}
