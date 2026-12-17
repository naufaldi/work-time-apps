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

/** Start fresh's offer (NAU-353): how many to-dos from before today it would archive, split
 * into open and done, or null when nothing older is listed. */
export function freshOffer(
  s: Pick<Snapshot, "tasks" | "olderTaskIds">,
): { ids: string[]; open: number; done: number } | null {
  const older = new Set(s.olderTaskIds);
  const listed = s.tasks.filter((t) => older.has(t.id));
  if (listed.length === 0) return null;
  const done = listed.filter((t) => t.doneAt !== null).length;
  return { ids: listed.map((t) => t.id), open: listed.length - done, done };
}

/** "1 to-do", "3 to-dos". */
export function todoCount(n: number): string {
  return `${n} ${n === 1 ? "to-do" : "to-dos"}`;
}

/** What Start fresh does, in words that match the count. */
export function freshNote(n: number): string {
  return n === 1
    ? "Start fresh archives it. Its focus time stays in History, and you can restore it below."
    : "Start fresh archives them. Their focus time stays in History, and you can restore them below.";
}

/** Title length the way the engine counts it: Unicode characters, not UTF-16 units. */
export function titleLength(title: string): number {
  return [...title].length;
}
