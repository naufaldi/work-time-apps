import { describe, expect, test } from "bun:test";
import {
  archiveGroups,
  freshNote,
  freshOffer,
  inPlay,
  keptEffort,
  titleLength,
  todoCount,
} from "./tasks";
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
      "Start fresh archives it. Its focus time stays in History, and you can restore it from Archive.",
    );
    expect(freshNote(4)).toBe(
      "Start fresh archives them. Their focus time stays in History, and you can restore them from Archive.",
    );
  });
});

test("a title is measured in characters, like the engine", () => {
  expect(titleLength(`${"a".repeat(119)}🍅`)).toBe(120);
  expect(titleLength("Tulis laporan")).toBe(13);
});

describe("Archive panel", () => {
  const local = (d: number, h: number, m = 0) => new Date(2026, 11, d, h, m).getTime();
  const archivedTask = (id: string, archivedAt: number) => ({ id, archivedAt }) as TaskView;
  const view = (now: number, tasks: TaskView[]) =>
    archiveGroups(tasks, now).map((g) => [g.label, g.tasks.map((t) => t.id)]);

  test("groups archived to-dos by the local day they were archived, newest day first", () => {
    const now = local(17, 9, 30);
    expect(
      view(now, [
        archivedTask("this-morning", local(17, 8, 15)),
        archivedTask("just-after-midnight", local(17, 0, 5)),
        archivedTask("late-last-night", local(16, 23, 55)),
        archivedTask("monday-a", local(14, 9, 0)),
        archivedTask("monday-b", local(14, 9, 0)),
      ]),
    ).toEqual([
      ["Today", ["this-morning", "just-after-midnight"]],
      ["Yesterday", ["late-last-night"]],
      ["Monday, 14 Dec", ["monday-a", "monday-b"]],
    ]);
  });

  test("names a day from another year with its year", () => {
    const now = new Date(2027, 0, 4, 9).getTime();
    expect(view(now, [archivedTask("old", local(28, 18))])).toEqual([
      ["Monday, 28 Dec 2026", ["old"]],
    ]);
  });

  test("an empty archive has no groups", () => {
    expect(archiveGroups([], local(17, 9))).toEqual([]);
  });
});
