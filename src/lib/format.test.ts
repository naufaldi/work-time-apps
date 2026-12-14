import { expect, test } from "bun:test";
import { clock, effort, live, since } from "./format";
import type { Snapshot } from "./types";

const MIN = 60_000;

test("a task shows its Pomodoros, total minutes and partial minutes", () => {
  expect(effort({ pomodoros: 2, focusMs: 60 * MIN, partialMs: 10 * MIN })).toBe(
    "took 2 Pomodoros · 1h (10m partial)",
  );
  expect(effort({ pomodoros: 0, focusMs: 18 * MIN, partialMs: 18 * MIN })).toBe(
    "took 0 Pomodoros · 18m (18m partial)",
  );
  expect(effort({ pomodoros: 1, focusMs: 32 * MIN, partialMs: 0 })).toBe("took 1 Pomodoro · 32m");
  expect(effort({ pomodoros: 0, focusMs: 0, partialMs: 0 })).toBe("not started");
});

test("the countdown reads 25:00 at the start and 00:00 only at the deadline", () => {
  expect(clock(25 * MIN)).toBe("25:00");
  expect(clock(25 * MIN - 200)).toBe("25:00");
  expect(clock(1)).toBe("00:01");
  expect(clock(0)).toBe("00:00");
  expect(since(6 * MIN + 10_000)).toBe("+6:10");
});

const base: Snapshot = {
  phase: "focus",
  nowMs: 0,
  sessionId: "s",
  taskId: null,
  taskTitle: null,
  paused: false,
  deadlineMs: 25 * MIN,
  remainingMs: 25 * MIN,
  gapStartMs: null,
  badge: false,
  breakDeadlineMs: null,
  awayMs: null,
  gapEdit: null,
  today: { pomodoros: 0, focusMs: 0, partialMs: 0 },
  tasks: [],
};

test("the display is derived from the deadline, and a paused run holds still", () => {
  expect(live(base, 10 * MIN).remainingMs).toBe(15 * MIN);
  const paused = { ...base, paused: true, deadlineMs: null, remainingMs: 12 * MIN };
  expect(live(paused, 99 * MIN).remainingMs).toBe(12 * MIN);
  const over = { ...base, phase: "focusOver" as const, gapStartMs: 25 * MIN };
  expect(live(over, 31 * MIN).sinceMs).toBe(6 * MIN);
});
