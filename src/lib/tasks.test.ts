import { describe, expect, test } from "bun:test";
import { inPlay, keptEffort, titleLength } from "./tasks";
import type { Snapshot } from "./types";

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

test("a title is measured in characters, like the engine", () => {
  expect(titleLength(`${"a".repeat(119)}🍅`)).toBe(120);
  expect(titleLength("Tulis laporan")).toBe(13);
});
