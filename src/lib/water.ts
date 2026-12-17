import type { WaterView } from "./types";

export const INTERVAL_CHOICES = [
  { value: "60", label: "Every 60 min" },
  { value: "90", label: "Every 90 min" },
  { value: "120", label: "Every 2 hours" },
] as const;

export const TIMED_CHOICES = [
  { value: "none", label: "Off" },
  { value: "30", label: "Every 30 min" },
  { value: "60", label: "Every 60 min" },
  { value: "90", label: "Every 90 min" },
] as const;

export const TARGET_CHOICES = [
  { value: "none", label: "No target" },
  ...Array.from({ length: 12 }, (_, i) => ({
    value: String(i + 1),
    label: `${i + 1} ${i === 0 ? "drink" : "drinks"} a day`,
  })),
] as const;

export const plural = (n: number, word: string) => `${n} ${word}${n === 1 ? "" : "s"}`;

/** An amount in ml, or litres from 1000 ml up ("250 ml", "1.25 L"). */
export function formatMl(ml: number): string {
  if (ml >= 1000) return `${Math.round(ml / 10) / 100} L`;
  return `${Math.round(ml)} ml`;
}

/** What Today shows: the amount logged first, the drink count alongside, and the person's own
 * target only when they set one. Drinks without a recorded amount add nothing to the amount. */
export function waterSummary(w: WaterView): string {
  const n = w.drinksToday;
  const drinks = plural(n, "drink");
  if (w.target !== null) return `${n} of ${w.target} · your target`;
  if (w.targetMl !== null) return `${formatMl(w.mlToday)} of ${formatMl(w.targetMl)} · your target`;
  if (n === 0) return "No drinks logged today";
  return w.mlToday > 0 ? `${formatMl(w.mlToday)} · ${drinks} today` : `${drinks} today`;
}

/** Short reading for the header chip. */
export function waterChip(w: WaterView): string {
  if (w.target !== null) return `${w.drinksToday}/${w.target}`;
  if (w.targetMl !== null)
    return `${Math.round(w.mlToday / 100) / 10}/${Math.round(w.targetMl / 100) / 10} L`;
  if (w.mlToday > 0) return `${formatMl(w.mlToday)} · ${w.drinksToday}`;
  return String(w.drinksToday);
}

/** Progress toward the person's own target, capped at 100, or null with no target. */
export function waterProgress(w: WaterView): { have: number; goal: number; pct: number } | null {
  const goal = w.target ?? w.targetMl;
  if (goal === null) return null;
  const have = w.target !== null ? w.drinksToday : w.mlToday;
  return { have, goal, pct: Math.min(100, Math.round((have / goal) * 100)) };
}

export type ReminderMode = "breaks" | "clock" | "both" | "off";

export function reminderMode(w: WaterView): ReminderMode {
  if (w.enabled && w.timedMin !== null) return "both";
  if (w.enabled) return "breaks";
  if (w.timedMin !== null) return "clock";
  return "off";
}

/** The reminder settings a mode stands for; a clock reminder starts at 60 min if none was set. */
export function settingsForMode(w: WaterView, mode: ReminderMode) {
  const timed = w.timedMin ?? 60;
  return {
    enabled: mode === "breaks" || mode === "both",
    intervalMin: w.intervalMin,
    target: w.target,
    timedMin: mode === "clock" || mode === "both" ? timed : null,
  };
}

/** "HH:MM" for minutes after midnight, and back. */
export function minutesToClock(m: number): string {
  const h = Math.floor(m / 60) % 24;
  const mm = m % 60;
  return `${String(h).padStart(2, "0")}:${String(mm).padStart(2, "0")}`;
}

export function clockToMinutes(v: string): number | null {
  const m = /^(\d{1,2}):(\d{2})/.exec(v);
  if (!m) return null;
  const h = Number(m[1]);
  const mm = Number(m[2]);
  if (h > 23 || mm > 59) return null;
  return h * 60 + mm;
}

function clock(ms: number): string {
  const d = new Date(ms);
  return minutesToClock(d.getHours() * 60 + d.getMinutes());
}

/** The time of a drink, local "HH:MM". */
export const drinkTime = clock;

export function drinkLabel(name: string | null, ml: number | null): string {
  if (name) return name;
  return ml === null ? "Drink" : formatMl(ml);
}

/** When the next reminder comes, as Rhythm says it. */
export function nextReminderText(w: WaterView, nowMs: number): string {
  const mode = reminderMode(w);
  if (mode === "off") return "Reminders are off";
  const today = new Date(nowMs).toDateString();
  const when = (at: number) =>
    new Date(at).toDateString() === today ? `at ${clock(at)}` : `tomorrow at ${clock(at)}`;
  const brk = w.nextBreakAfter !== null && w.nextBreakAfter > nowMs ? w.nextBreakAfter : null;
  const atBreak =
    brk === null
      ? "at your next break"
      : `at the first break after ${when(brk).replace(/^at /, "")}`;
  if (mode === "breaks") return `Next reminder ${atBreak}`;
  const t = w.nextReminderAt;
  const timed = t === null ? "on the clock" : t <= nowMs ? "due now" : when(t);
  if (mode === "clock") return `Next reminder ${timed}`;
  return `Next reminder ${timed}, or ${atBreak}`;
}

/** The next timed reminder, in whole minutes, or null while timed reminders are off. */
export function nextReminderLabel(w: WaterView, nowMs: number): string | null {
  if (w.timedMin === null || w.nextReminderAt === null) return null;
  const left = w.nextReminderAt - nowMs;
  if (left <= 0) return "Next reminder due now";
  return `Next reminder in ${Math.ceil(left / 60_000)} min`;
}
