import { describe, expect, test } from "bun:test";
import { dial, live } from "./format";
import { miniPrimary, miniTask } from "./mini";
import type { Snapshot } from "./types";

const NOW = 1_797_238_800_000;

function snap(over: Partial<Snapshot>): Snapshot {
  return {
    profile: "local",
    phase: "idle",
    nowMs: NOW,
    sessionId: null,
    taskId: null,
    taskTitle: null,
    paused: false,
    deadlineMs: null,
    remainingMs: null,
    gapStartMs: null,
    badge: false,
    breakDeadlineMs: null,
    awayMs: null,
    gapEdit: null,
    today: { pomodoros: 0, focusMs: 0, partialMs: 0 },
    tasks: [],
    categories: [],
    sessionCategory: null,
    water: {
      enabled: false,
      intervalMin: 60,
      target: null,
      drinksToday: 0,
      nudge: null,
      timedMin: null,
      nextReminderAt: null,
      lastDrinkId: null,
    },
    ...over,
  };
}

describe("mini window", () => {
  test("offers the one action a person expects in each phase", () => {
    expect(miniPrimary(snap({ phase: "idle" }))).toEqual({
      text: "Start focus",
      action: "startFocus",
    });
    expect(miniPrimary(snap({ phase: "focus" })).action).toBe("pause");
    expect(miniPrimary(snap({ phase: "focus", paused: true })).action).toBe("resume");
    expect(miniPrimary(snap({ phase: "focusOver" })).action).toBe("startBreak");
    expect(miniPrimary(snap({ phase: "break" })).action).toBeNull();
    expect(miniPrimary(snap({ phase: "breakOver" })).action).toBe("startFocus");
    expect(miniPrimary(snap({ phase: "gapPending" }))).toEqual({
      text: "Answer in app",
      action: "showMain",
    });
  });

  test("labels an untitled run Untitled and a linked run by its to-do", () => {
    expect(miniTask(snap({ phase: "focus" }))).toBe("Untitled");
    expect(miniTask(snap({ phase: "focus", taskTitle: "Write spec" }))).toBe("Write spec");
    expect(miniTask(snap({ phase: "idle" }))).toBe("No focus running");
  });

  test("shows the same clock as Scene from the same deadline", () => {
    const s = snap({ phase: "focus", deadlineMs: NOW + 25 * 60_000 - 1_200 });
    expect(dial(s, live(s, NOW))).toBe("24:59");
    const over = snap({ phase: "focusOver", gapStartMs: NOW - 65_000 });
    expect(dial(over, live(over, NOW))).toBe("+1:05");
    expect(dial(snap({ phase: "idle" }), live(snap({ phase: "idle" }), NOW))).toBe("25:00");
  });
});
