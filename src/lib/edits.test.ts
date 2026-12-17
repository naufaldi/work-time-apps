import { expect, test } from "bun:test";
import { categoryError, extraMinutesError, taskChoices, UNTITLED } from "./edits";
import type { TaskView } from "./types";

const todo = (id: string, title: string, doneAt: number | null = null): TaskView => ({
  id,
  title,
  estimate: null,
  doneAt,
  createdAt: 0,
  pomodoros: 0,
  focusMs: 0,
  partialMs: 0,
  archivedAt: null,
});

test("extra focus is whole minutes from 0 up to the gap", () => {
  expect(extraMinutesError("0", 7)).toBeNull();
  expect(extraMinutesError(" 7 ", 7)).toBeNull();
  expect(extraMinutesError("8", 7)).toBe("Up to 7 min, the time since focus ended.");
  expect(extraMinutesError("-1", 7)).toBe("Enter whole minutes, 0 or more.");
  expect(extraMinutesError("2.5", 7)).toBe("Enter whole minutes, 0 or more.");
  expect(extraMinutesError("", 7)).toBe("Enter whole minutes, 0 or more.");
  expect(extraMinutesError("abc", 7)).toBe("Enter whole minutes, 0 or more.");
  expect(extraMinutesError("1", 0)).toBe("Up to 0 min, the time since focus ended.");
});

test("a category is a short name without control characters", () => {
  expect(categoryError("Study")).toBeNull();
  expect(categoryError("  Deep work  ")).toBeNull();
  expect(categoryError("")).toBe("Give the category a name.");
  expect(categoryError("   ")).toBe("Give the category a name.");
  expect(categoryError("x".repeat(40))).toBeNull();
  expect(categoryError("x".repeat(41))).toBe("Keep the category under 40 characters.");
  expect(categoryError("two\nlines")).toBe(
    "A category can't contain line breaks or other control characters.",
  );
});

test("to-do choices offer untitled, the profile's to-dos, and the entry's own to-do", () => {
  const open = todo("t1", "Write spec");
  const done = todo("t2", "Fix login bug", 1_000);
  expect(taskChoices([open, done], { taskId: null, taskTitle: null })).toEqual([
    { value: UNTITLED, label: "Untitled" },
    { value: "t1", label: "Write spec" },
    { value: "t2", label: "Fix login bug (done)" },
  ]);
  expect(taskChoices([open], { taskId: "t1", taskTitle: "Write spec" })).toHaveLength(2);
  expect(taskChoices([open], { taskId: "t9", taskTitle: "Removed to-do" })).toEqual([
    { value: UNTITLED, label: "Untitled" },
    { value: "t1", label: "Write spec" },
    { value: "t9", label: "Removed to-do" },
  ]);
  expect(taskChoices([], { taskId: null, taskTitle: null })).toEqual([
    { value: UNTITLED, label: "Untitled" },
  ]);
});
