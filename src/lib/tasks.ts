import { minutes } from "./format";
import type { Snapshot, TaskView } from "./types";

/** True when the to-do is the subject of the current focus or keep/discard question. */
export function inPlay(s: Snapshot, taskId: string): boolean {
  return (s.phase === "focus" || s.phase === "gapPending") && s.taskId === taskId;
}

/** What a delete keeps, in the words the confirmation uses (US-128). */
export function keptEffort(t: Pick<TaskView, "pomodoros" | "focusMs">): string {
  if (t.pomodoros === 0 && t.focusMs < 60_000) return "It has no recorded focus yet.";
  if (t.pomodoros === 0) return `Its ${minutes(t.focusMs)} of focus stays in History as untitled.`;
  const p = `${t.pomodoros} ${t.pomodoros === 1 ? "Pomodoro" : "Pomodoros"}`;
  return `Its ${p} and ${minutes(t.focusMs)} stay in History as untitled.`;
}

/** Title length the way the engine counts it: Unicode characters, not UTF-16 units. */
export function titleLength(title: string): number {
  return [...title].length;
}
