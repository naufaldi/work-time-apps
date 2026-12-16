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

/** What Today shows: drinks logged, plus the person's own target only when they set one. */
export function waterSummary(w: WaterView): string {
  const n = w.drinksToday;
  const drinks = `${n} ${n === 1 ? "drink" : "drinks"}`;
  if (w.target === null) return n === 0 ? "No drinks logged today" : `${drinks} today`;
  return `${n} of ${w.target} · your target`;
}

/** Short count for the header chip. */
export function waterChip(w: WaterView): string {
  return w.target === null ? String(w.drinksToday) : `${w.drinksToday}/${w.target}`;
}

/** The next timed reminder, in whole minutes, or null while timed reminders are off. */
export function nextReminderLabel(w: WaterView, nowMs: number): string | null {
  if (w.timedMin === null || w.nextReminderAt === null) return null;
  const left = w.nextReminderAt - nowMs;
  if (left <= 0) return "Next reminder due now";
  return `Next reminder in ${Math.ceil(left / 60_000)} min`;
}
