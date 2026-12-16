import { expect, test } from "bun:test";
import { shownWeek } from "./history";
import type { HistoryWeek } from "./types";

const week = (profile: string): HistoryWeek => ({
  profile,
  weekStart: "2026-12-14",
  today: "2026-12-16",
  days: [],
  selected: {
    day: "2026-12-14",
    focusMs: 25 * 60_000,
    breakMs: 0,
    partialMs: 0,
    pomodoros: 1,
    tasksCompleted: 0,
    drinksLogged: 0,
    categories: [],
    entries: [],
  },
});

test("history read from another profile is never shown", () => {
  expect(shownWeek(week("local"), "local")?.selected.focusMs).toBe(25 * 60_000);
  expect(shownWeek(week("local"), "acct-ana-x1")).toBeNull();
  expect(shownWeek(week("acct-ana-x1"), "local")).toBeNull();
  expect(shownWeek(null, "local")).toBeNull();
});
