import { dayParts, localDay, minutes, shiftDay } from "./format";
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
    ? "Start fresh archives it. Its focus time stays in History, and you can restore it from Archive."
    : "Start fresh archives them. Their focus time stays in History, and you can restore them from Archive.";
}

/** Title length the way the engine counts it: Unicode characters, not UTF-16 units. */
export function titleLength(title: string): number {
  return [...title].length;
}

export interface ArchiveDay {
  day: string;
  label: string;
  tasks: TaskView[];
}

/** Archived to-dos grouped by the local day they were archived, newest day first, each day in
 * the order given. Labels read "Today", "Yesterday", then "Monday, 14 Dec" (year added when it
 * isn't this year). */
export function archiveGroups(archived: TaskView[], now: number): ArchiveDay[] {
  const today = localDay(now);
  const groups = new Map<string, TaskView[]>();
  for (const t of archived) {
    const day = localDay(t.archivedAt ?? now);
    const list = groups.get(day);
    if (list) list.push(t);
    else groups.set(day, [t]);
  }
  return [...groups.entries()]
    .sort(([a], [b]) => (a < b ? 1 : a > b ? -1 : 0))
    .map(([day, tasks]) => ({ day, label: archiveDayLabel(day, today), tasks }));
}

function archiveDayLabel(day: string, today: string): string {
  if (day === today) return "Today";
  if (day === shiftDay(today, -1)) return "Yesterday";
  const p = dayParts(day);
  const year = day.slice(0, 4) === today.slice(0, 4) ? "" : ` ${p.year}`;
  return `${p.weekday}, ${p.date} ${p.month.slice(0, 3)}${year}`;
}
