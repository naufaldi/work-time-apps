import type { Choice } from "../ui/ChoiceSelect";
import type { TaskView } from "./types";

/** The picker's value for "no to-do"; a real to-do id never starts with this. */
export const UNTITLED = "__untitled";

/** The category a focus starts with when none was chosen (P15). */
export const DEFAULT_CATEGORY = "General";

/** To-do choices for one History entry (US-120): untitled first, then the profile's to-dos.
 * A to-do the ledger no longer lists stays visible as the current value, so the picker never
 * shows an empty selection for a session that still points at it. */
export function taskChoices(
  tasks: readonly TaskView[],
  current: { taskId: string | null; taskTitle: string | null },
): Choice[] {
  const choices: Choice[] = [{ value: UNTITLED, label: "Untitled" }];
  for (const t of tasks) {
    choices.push({ value: t.id, label: t.doneAt === null ? t.title : `${t.title} (done)` });
  }
  if (
    current.taskId !== null &&
    current.taskTitle !== null &&
    !choices.some((c) => c.value === current.taskId)
  ) {
    choices.push({ value: current.taskId, label: current.taskTitle });
  }
  return choices;
}

/** Why the engine would refuse an extra-focus value (US-110), or null when it is fine. */
export function extraMinutesError(value: string, maxMinutes: number): string | null {
  const raw = value.trim();
  const n = Number(raw);
  if (raw === "" || !Number.isInteger(n) || n < 0) return "Enter whole minutes, 0 or more.";
  if (n > maxMinutes) return `Up to ${maxMinutes} min, the time since focus ended.`;
  return null;
}

/** Why the engine would refuse a category (P15), or null when it is fine. */
export function categoryError(value: string): string | null {
  const c = value.trim();
  if (c === "") return "Give the category a name.";
  if ([...c].length > 40) return "Keep the category under 40 characters.";
  if (/\p{Cc}/u.test(c)) return "A category can't contain line breaks or other control characters.";
  return null;
}
