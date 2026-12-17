import { expect, test } from "bun:test";
import {
  clock,
  completionLine,
  dial,
  duration,
  effort,
  live,
  longDay,
  navClock,
  pastFocusReceipt,
  share,
  shiftDay,
  span,
  weekRange,
  weekStartOf,
} from "./format";
import type { Snapshot } from "./types";

test("a finished focus becomes a dated receipt on the next local day, not after 24 hours", () => {
  const finish = new Date(2026, 11, 31, 23, 59).getTime();
  expect(pastFocusReceipt(finish, finish + 59_000)).toBeNull();
  expect(pastFocusReceipt(finish, finish + 60_000)).toBe("Yesterday · 25 min finished at 23:59");
  expect(pastFocusReceipt(finish, new Date(2027, 0, 2).getTime())).toBe(
    "31 December 2026 · 25 min finished at 23:59",
  );
  expect(pastFocusReceipt(null, finish)).toBeNull();
});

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
});

const base: Snapshot = {
  profile: "local",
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
  categories: ["General"],
  sessionCategory: "General",
  today: { pomodoros: 0, focusMs: 0, partialMs: 0 },
  tasks: [],
  olderTaskIds: [],
  scenery: "hills",
  archived: [],
  water: {
    enabled: true,
    intervalMin: 60,
    target: null,
    drinksToday: 0,
    nudge: null,
    timedMin: null,
    nextReminderAt: null,
    lastDrinkId: null,
    mlToday: 0,
    unknownToday: 0,
    targetMl: null,
    hoursFrom: null,
    hoursTo: null,
    nextBreakAfter: null,
    servings: [],
    defaultServingId: "glass",
    drinks: [],
  },
};

test("the display is derived from the deadline, and a paused run holds still", () => {
  expect(live(base, 10 * MIN).remainingMs).toBe(15 * MIN);
  const paused = { ...base, paused: true, deadlineMs: null, remainingMs: 12 * MIN };
  expect(live(paused, 99 * MIN).remainingMs).toBe(12 * MIN);
  const over = { ...base, phase: "focusOver" as const, gapStartMs: 25 * MIN };
  expect(live(over, 31 * MIN)).toEqual({ remainingMs: 0, progress: 1 });
});

test("focus done stops the visible count at 25:00 and never ticks overtime", () => {
  const finishedAt = new Date(2026, 11, 14, 10, 42).getTime();
  const over = { ...base, phase: "focusOver" as const, gapStartMs: finishedAt };
  expect(dial(over, live(over, finishedAt))).toBe("25:00");
  expect(dial(over, live(over, finishedAt + 10 * MIN + 13_000))).toBe("25:00");
  expect(completionLine(over)).toBe("25 min complete · finished 10:42");
  expect(completionLine({ ...over, gapStartMs: null })).toBe("25 min complete");
  expect(navClock(over, live(over, finishedAt + 10 * MIN + 13_000))).toBe("25:00");
  const running = { ...base, deadlineMs: finishedAt + 15 * MIN };
  expect(navClock(running, live(running, finishedAt))).toBe("15:00");
  const onBreak = { ...base, phase: "break" as const, breakDeadlineMs: finishedAt + 5 * MIN };
  expect(navClock(onBreak, live(onBreak, finishedAt))).toBe("05:00");
  expect(navClock({ ...base, phase: "idle" as const }, live(base, finishedAt))).toBe("");
});

test("history durations read as US-119 writes them", () => {
  expect(duration(25 * MIN)).toBe("25min");
  expect(duration(0)).toBe("0min");
  expect(duration(30_000)).toBe("<1min");
  expect(duration(59_999)).toBe("<1min");
  expect(duration(65 * MIN)).toBe("1h 5min");
  expect(duration(120 * MIN)).toBe("2h");
});

test("an empty day shows no misleading ratio", () => {
  expect(share(25 * MIN, 25 * MIN)).toBe("100%");
  expect(share(0, 25 * MIN)).toBe("—");
  expect(share(0, 0)).toBe("—");
  expect(share(10 * MIN, 30 * MIN)).toBe("33%");
});

test("a session reads start → end in local time", () => {
  const start = new Date(2026, 11, 14, 13, 58).getTime();
  expect(span(start, start + 25 * MIN)).toBe("13:58 → 14:23");
});

test("weeks run Monday to Sunday, across months and years", () => {
  expect(weekStartOf("2026-12-14")).toBe("2026-12-14");
  expect(weekStartOf("2026-12-20")).toBe("2026-12-14");
  expect(weekStartOf("2027-01-01")).toBe("2026-12-28");
  expect(shiftDay("2026-12-28", 7)).toBe("2027-01-04");
  expect(weekRange("2026-12-14")).toBe("14–20 Dec 2026");
  expect(weekRange("2026-12-28")).toBe("28 Dec 2026 – 3 Jan 2027");
  expect(longDay("2026-12-14")).toBe("Monday, 14 December 2026");
});
