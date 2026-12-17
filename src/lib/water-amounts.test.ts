import { expect, test } from "bun:test";
import type { WaterView } from "./types";
import {
  formatMl,
  nextReminderText,
  reminderMode,
  settingsForMode,
  waterChip,
  waterSummary,
} from "./water";

const base: WaterView = {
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
  servings: [{ id: "glass", name: "Glass", ml: 250 }],
  defaultServingId: "glass",
  drinks: [],
};

test("the amount leads and the drink count sits alongside it", () => {
  const w = { ...base, drinksToday: 3, mlToday: 850 };
  expect(waterSummary(w)).toBe("850 ml · 3 drinks today");
  expect(waterChip(w)).toBe("850 ml · 3");
  expect(formatMl(1250)).toBe("1.25 L");
});

test("drinks without a recorded amount still count but add no volume", () => {
  const onlyOld = { ...base, drinksToday: 2, mlToday: 0, unknownToday: 2 };
  expect(waterSummary(onlyOld)).toBe("2 drinks today");
  expect(waterChip(onlyOld)).toBe("2");
  const mixed = { ...base, drinksToday: 3, mlToday: 250, unknownToday: 2 };
  expect(waterSummary(mixed)).toBe("250 ml · 3 drinks today");
});

test("an amount target reads as the person's own, in litres on the chip", () => {
  const w = { ...base, drinksToday: 3, mlToday: 750, targetMl: 2000 };
  expect(waterSummary(w)).toBe("750 ml of 2 L · your target");
  expect(waterChip(w)).toBe("0.8/2 L");
});

test("Rhythm modes map to break and clock reminders, keeping the interval", () => {
  expect(reminderMode(base)).toBe("breaks");
  expect(reminderMode({ ...base, timedMin: 30 })).toBe("both");
  expect(reminderMode({ ...base, enabled: false, timedMin: 30 })).toBe("clock");
  expect(reminderMode({ ...base, enabled: false })).toBe("off");
  expect(settingsForMode({ ...base, intervalMin: 90 }, "clock")).toEqual({
    enabled: false,
    intervalMin: 90,
    target: null,
    timedMin: 60,
  });
  expect(settingsForMode({ ...base, timedMin: 30 }, "off")).toEqual({
    enabled: false,
    intervalMin: 60,
    target: null,
    timedMin: null,
  });
});

test("the next reminder names a clock time, a break, or that reminders are off", () => {
  const now = new Date(2026, 11, 14, 10, 0).getTime();
  const at = (h: number, m: number, day = 14) => new Date(2026, 11, day, h, m).getTime();
  expect(nextReminderText({ ...base, enabled: false }, now)).toBe("Reminders are off");
  expect(nextReminderText(base, now)).toBe("Next reminder at your next break");
  expect(nextReminderText({ ...base, nextBreakAfter: at(10, 45) }, now)).toBe(
    "Next reminder at the first break after 10:45",
  );
  expect(
    nextReminderText({ ...base, enabled: false, timedMin: 30, nextReminderAt: at(10, 30) }, now),
  ).toBe("Next reminder at 10:30");
  expect(
    nextReminderText({ ...base, enabled: false, timedMin: 30, nextReminderAt: at(9, 0, 15) }, now),
  ).toBe("Next reminder tomorrow at 09:00");
  expect(nextReminderText({ ...base, timedMin: 30, nextReminderAt: at(10, 30) }, now)).toBe(
    "Next reminder at 10:30, or at your next break",
  );
});
