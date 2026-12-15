import { expect, test } from "bun:test";
import type { WaterView } from "./types";
import { TARGET_CHOICES, waterChip, waterSummary } from "./water";

const view = (drinksToday: number, target: number | null): WaterView => ({
  enabled: true,
  intervalMin: 60,
  target,
  drinksToday,
  nudge: null,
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
    expect(s).not.toMatch(/more|catch|behind|should|need|dehydrat|litre|liter|ml\b/i);
  }
});

test("there is no default target among the choices", () => {
  expect(TARGET_CHOICES[0]).toEqual({ value: "none", label: "No target" });
});
