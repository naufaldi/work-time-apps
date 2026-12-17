import { expect, test } from "bun:test";
import {
  advance,
  type Levels,
  type Motion,
  resting,
  retarget,
  shown,
  still,
  summaryFrame,
  widestLine,
} from "./water-motion";

const FRAME = 16;
const drinksGoal = { target: 4, targetMl: null };

/** Plays frames until the summary rests, collecting what each one shows. */
function play(m: Motion, goal = drinksGoal, limitMs = 3000) {
  const frames = [];
  let at = 0;
  while (!resting(m) && at < limitMs) {
    m = advance(m, FRAME);
    at += FRAME;
    frames.push({ at, levels: shown(m), view: summaryFrame(shown(m), goal) });
  }
  return { m, frames, at };
}

const screenshotDay: Levels = { ml: 750, count: 4, unknown: 1, scale: 1500 };
const beforeLast: Levels = { ml: 500, count: 3, unknown: 1, scale: 1500 };

test("the screenshot's day reads 750 ml, 4 of 4 drinks, one without an amount, full bar", () => {
  const view = summaryFrame(screenshotDay, drinksGoal);
  expect(view.amount).toBe("750 ml");
  expect(view.line).toBe("4 of 4 drinks · your target");
  expect(view.bar).toBe(100);
  expect(view.unknownTop).toBeCloseTo(0.04);
  expect(view.liquidTop).toBeCloseTo(0.04 + 750 / 1500);
});

test("logging a 250 ml drink fills the glass gradually and lands on the true totals", () => {
  const start = retarget(still(beforeLast), screenshotDay);
  expect(summaryFrame(shown(start), drinksGoal).amount).toBe("500 ml");
  const { frames, at } = play(start);
  expect(at).toBeLessThan(900);
  expect(frames.length).toBeGreaterThan(15);
  const first = frames[0]?.view;
  expect(first?.amount).not.toBe("750 ml");
  const last = frames.at(-1)?.view;
  expect(last?.amount).toBe("750 ml");
  expect(last?.line).toBe("4 of 4 drinks · your target");
  expect(last?.bar).toBe(100);
  for (const f of frames) {
    expect(f.levels.ml).toBeGreaterThanOrEqual(500);
    expect(f.levels.ml).toBeLessThanOrEqual(750);
  }
});

test("glass, amount, drink count and bar move together at every frame", () => {
  const { frames } = play(retarget(still(beforeLast), screenshotDay));
  for (const { levels, view } of frames) {
    const amountDone = (Number.parseInt(view.amount, 10) - 500) / 250;
    const glassDone = (view.liquidTop - (0.04 + 500 / 1500)) / (250 / 1500);
    const barDone = ((view.bar ?? 0) - 75) / 25;
    expect(Math.abs(glassDone - barDone)).toBeLessThan(0.01);
    expect(Math.abs(amountDone - barDone)).toBeLessThan(0.01);
    expect(view.line).toBe(
      levels.count < 3.5 ? "3 of 4 drinks · your target" : "4 of 4 drinks · your target",
    );
  }
});

test("Undo drains back to the earlier totals", () => {
  const { frames } = play(retarget(still(screenshotDay), beforeLast));
  expect(frames.at(-1)?.view.amount).toBe("500 ml");
  expect(frames.at(-1)?.view.line).toBe("3 of 4 drinks · your target");
  expect(frames.at(-1)?.view.bar).toBe(75);
  for (let i = 1; i < frames.length; i++)
    expect(frames[i]?.levels.ml).toBeLessThanOrEqual(frames[i - 1]?.levels.ml ?? 0);
});

test("a drink with no amount adds to the count and the hatched band, never to the ml", () => {
  const unknownMore: Levels = { ml: 750, count: 5, unknown: 2, scale: 1500 };
  const { frames } = play(retarget(still(screenshotDay), unknownMore), {
    target: 6,
    targetMl: null,
  });
  for (const f of frames) expect(f.view.amount).toBe("750 ml");
  const last = frames.at(-1)?.view;
  expect(last?.line).toBe("5 of 6 drinks · your target");
  expect(last?.unknownTop).toBeCloseTo(0.08);
});

test("rapid logs and an Undo mid-rise never jump and end on the true totals", () => {
  const goal = { target: null, targetMl: 2000 };
  const levels = (ml: number, count: number): Levels => ({ ml, count, unknown: 0, scale: 2300 });
  let m = still(levels(0, 0));
  const seen: number[] = [0];
  const run = (ms: number) => {
    for (let t = 0; t < ms; t += FRAME) {
      m = advance(m, FRAME);
      seen.push(shown(m).ml);
    }
  };
  m = retarget(m, levels(250, 1));
  run(80);
  m = retarget(m, levels(500, 2));
  run(80);
  m = retarget(m, levels(750, 3));
  run(120);
  const peakBeforeUndo = shown(m).ml;
  m = retarget(m, levels(500, 2));
  seen.push(shown(m).ml);
  expect(shown(m).ml).toBe(peakBeforeUndo);
  run(1500);
  for (let i = 1; i < seen.length; i++)
    expect(Math.abs((seen[i] ?? 0) - (seen[i - 1] ?? 0))).toBeLessThan(80);
  expect(Math.max(...seen)).toBeLessThanOrEqual(750);
  const end = summaryFrame(shown(m), goal);
  expect(resting(m)).toBe(true);
  expect(end.amount).toBe("500 ml");
  expect(end.line).toBe("25% of your 2 L target · 2 drinks");
  expect(end.bar).toBe(25);
});

test("with reduced motion the new totals show on the first frame", () => {
  const m = retarget(still(beforeLast), screenshotDay, true);
  expect(resting(m)).toBe(true);
  expect(summaryFrame(shown(m), drinksGoal).amount).toBe("750 ml");
});

test("the count line keeps one reserved width while it counts, so it never rewraps", () => {
  const nineOfTen = widestLine(9, { target: 10, targetMl: null });
  expect(nineOfTen.length).toBeGreaterThanOrEqual("10 of 10 drinks · your target".length);
  const byAmount = widestLine(8, { target: null, targetMl: 2000 });
  expect(byAmount.length).toBeGreaterThanOrEqual("100% of your 2 L target · 10 drinks".length);
  const fourDrinkGoal = { target: 4, targetMl: null };
  expect(widestLine(9, fourDrinkGoal)).toBe(widestLine(10, fourDrinkGoal));
  expect(widestLine(1, fourDrinkGoal)).toBe(widestLine(42, fourDrinkGoal));
  const noTarget = widestLine(9, { target: null, targetMl: null });
  expect(noTarget.length).toBeGreaterThanOrEqual("10 drinks today · no target".length);
});
