import { expect, test } from "bun:test";
import type { WaterView } from "./types";
import {
  INTERVAL_CHOICES,
  nextReminderLabel,
  TARGET_CHOICES,
  TIMED_CHOICES,
  waterChip,
  waterSummary,
} from "./water";

const view = (drinksToday: number, target: number | null): WaterView => ({
  enabled: true,
  intervalMin: 60,
  target,
  drinksToday,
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
});

test("with no target, only the drinks logged are shown", () => {
  expect(waterSummary(view(0, null))).toBe("No drinks logged today");
  expect(waterSummary(view(1, null))).toBe("1 drink today");
  expect(waterSummary(view(3, null))).toBe("3 drinks today");
  expect(waterChip(view(3, null))).toBe("3");
});

test("a personal target reads as the person's own, met or not, with no catch-up", () => {
  expect(waterSummary(view(2, 6))).toBe("2 of 6 · your target");
  expect(waterSummary(view(8, 6))).toBe("8 of 6 · your target");
  expect(waterChip(view(2, 6))).toBe("2/6");
  for (const s of [waterSummary(view(0, 6)), waterSummary(view(0, null))]) {
    expect(s).not.toMatch(/more|catch|behind|should|need|dehydrat|litre|liter|\bml\b/i);
  }
});

test("there is no default target among the choices", () => {
  expect(TARGET_CHOICES[0]).toEqual({ value: "none", label: "No target" });
});

test("break intervals stay 60/90/120 and timed reminders are optional 30/60/90", () => {
  expect(INTERVAL_CHOICES.map((c) => c.value)).toEqual(["60", "90", "120"]);
  expect(TIMED_CHOICES[0]).toEqual({ value: "none", label: "Off" });
  expect(TIMED_CHOICES.map((c) => c.value)).toEqual(["none", "30", "60", "90"]);
  expect(TIMED_CHOICES.map((c) => c.label)).toEqual([
    "Off",
    "Every 30 min",
    "Every 60 min",
    "Every 90 min",
  ]);
});

test("the next reminder reads in whole minutes and says when it is due", () => {
  const NOW = 1_800_000_000_000;
  const timed = (min: number | null, next: number | null): WaterView => ({
    ...view(0, null),
    timedMin: min,
    nextReminderAt: next,
  });
  expect(nextReminderLabel(timed(null, NOW + 60 * 60_000), NOW)).toBeNull();
  expect(nextReminderLabel(timed(30, null), NOW)).toBeNull();
  expect(nextReminderLabel(timed(30, NOW + 30 * 60_000), NOW)).toBe("Next reminder in 30 min");
  expect(nextReminderLabel(timed(30, NOW + 29 * 60_000 + 1_000), NOW)).toBe(
    "Next reminder in 30 min",
  );
  expect(nextReminderLabel(timed(30, NOW + 90_000), NOW)).toBe("Next reminder in 2 min");
  expect(nextReminderLabel(timed(30, NOW), NOW)).toBe("Next reminder due now");
  expect(nextReminderLabel(timed(30, NOW - 60_000), NOW)).toBe("Next reminder due now");
});
