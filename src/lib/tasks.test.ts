import { describe, expect, test } from "bun:test";
import { freshNote, freshOffer, inPlay, keptEffort, titleLength, todoCount } from "./tasks";
import type { Snapshot, TaskView } from "./types";

const snap = (phase: Snapshot["phase"], taskId: string | null) =>
  ({ phase, taskId }) as unknown as Snapshot;

describe("deleting a to-do", () => {
  test("is blocked only for the to-do in the current focus or away question", () => {
    expect(inPlay(snap("focus", "a"), "a")).toBe(true);
    expect(inPlay(snap("gapPending", "a"), "a")).toBe(true);
    expect(inPlay(snap("focus", "a"), "b")).toBe(false);
    expect(inPlay(snap("focusOver", "a"), "a")).toBe(false);
    expect(inPlay(snap("break", null), "a")).toBe(false);
    expect(inPlay(snap("idle", null), "a")).toBe(false);
  });

  test("tells the person their recorded time stays", () => {
    expect(keptEffort({ pomodoros: 2, focusMs: 50 * 60_000 })).toBe(
      "Its 2 Pomodoros and 50m stay in History as untitled.",
    );
    expect(keptEffort({ pomodoros: 0, focusMs: 10 * 60_000 })).toBe(
      "Its 10m of focus stays in History as untitled.",
    );
    expect(keptEffort({ pomodoros: 0, focusMs: 0 })).toBe("It has no recorded focus yet.");
  });
});

describe("Start fresh offer", () => {
  const task = (id: string, doneAt: number | null) => ({ id, doneAt }) as TaskView;

  test("counts only listed to-dos from before today, open and done apart", () => {
    const tasks = [task("old", null), task("oldDone", 5), task("today", null)];
    expect(freshOffer({ tasks, olderTaskIds: ["old", "oldDone"] })).toEqual({
      ids: ["old", "oldDone"],
      open: 1,
      done: 1,
    });
  });

  test("is not offered when nothing listed is older", () => {
    expect(freshOffer({ tasks: [task("today", null)], olderTaskIds: [] })).toBeNull();
    expect(freshOffer({ tasks: [], olderTaskIds: ["gone"] })).toBeNull();
  });

  test("names the count in words", () => {
    expect(todoCount(1)).toBe("1 to-do");
    expect(todoCount(4)).toBe("4 to-dos");
    expect(freshNote(1)).toBe(
      "Start fresh archives it. Its focus time stays in History, and you can restore it below.",
    );
    expect(freshNote(4)).toBe(
      "Start fresh archives them. Their focus time stays in History, and you can restore them below.",
    );
  });
});

test("a title is measured in characters, like the engine", () => {
  expect(titleLength(`${"a".repeat(119)}🍅`)).toBe(120);
  expect(titleLength("Tulis laporan")).toBe(13);
});
