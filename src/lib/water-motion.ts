import type { WaterView } from "./types";
import { formatMl, plural } from "./water";

/** The quantities the Today summary shows. Counts stay counts: a drink with no recorded amount
 * adds to `count` and `unknown`, never to `ml`. */
export interface Levels {
  ml: number;
  count: number;
  unknown: number;
  /** Millilitres a full glass stands for. */
  scale: number;
}

/** One motion carries every level from `from` to `to` along a single progress `p`, so the
 * glass, the amount, the drink count and the bar always sit at the same point of a change. */
export interface Motion {
  from: Levels;
  to: Levels;
  p: number;
  /** Progress per second. */
  v: number;
}

/** Spring stiffness: a critically damped spring at this rate settles in about half a second. */
const OMEGA = 11;
const UNKNOWN_STEP = 0.04;
const UNKNOWN_MAX = 0.3;

export function glassScale(w: Pick<WaterView, "mlToday" | "targetMl">): number {
  return Math.max(w.targetMl !== null ? w.targetMl * 1.15 : 0, w.mlToday * 1.1, 1500);
}

export function levelsOf(w: WaterView): Levels {
  return { ml: w.mlToday, count: w.drinksToday, unknown: w.unknownToday, scale: glassScale(w) };
}

export function still(levels: Levels): Motion {
  return { from: levels, to: levels, p: 1, v: 0 };
}

const lerp = (a: number, b: number, p: number) => a + (b - a) * p;

export function shown(m: Motion): Levels {
  return {
    ml: lerp(m.from.ml, m.to.ml, m.p),
    count: lerp(m.from.count, m.to.count, m.p),
    unknown: lerp(m.from.unknown, m.to.unknown, m.p),
    scale: lerp(m.from.scale, m.to.scale, m.p),
  };
}

const same = (a: Levels, b: Levels) =>
  a.ml === b.ml && a.count === b.count && a.unknown === b.unknown && a.scale === b.scale;

/** The span a change covers, in the unit the eye follows: millilitres, else drinks. */
const span = (from: Levels, to: Levels) =>
  to.ml !== from.ml ? to.ml - from.ml : to.count - from.count + (to.unknown - from.unknown);

/** Heads for new levels from wherever the summary is now. With `instant` (reduced motion, a
 * hidden tab, the first paint) it lands there at once. A change in the same direction keeps its
 * speed; a reversal starts from rest, so a count never shows a value that wasn't logged. */
export function retarget(m: Motion, to: Levels, instant = false): Motion {
  if (instant) return still(to);
  if (same(to, m.to)) return m;
  const from = shown(m);
  if (same(from, to)) return still(to);
  const before = span(m.from, m.to) * m.v;
  const after = span(from, to);
  const v = after === 0 ? 0 : Math.min(OMEGA, Math.max(0, before / after));
  return { from, to, p: 0, v };
}

/** Advances a critically damped spring on the progress; it never overshoots. */
export function advance(m: Motion, dtMs: number): Motion {
  if (m.p === 1 && m.v === 0) return m;
  const t = Math.max(0, dtMs) / 1000;
  const x0 = m.p - 1;
  const c2 = m.v + OMEGA * x0;
  const decay = Math.exp(-OMEGA * t);
  const x = (x0 + c2 * t) * decay;
  const v = (m.v - OMEGA * c2 * t) * decay;
  if (Math.abs(x) < 2e-3 && Math.abs(v) < 2e-2) return still(m.to);
  return { ...m, p: Math.min(1, 1 + x), v };
}

export const resting = (m: Motion) => m.p === 1 && m.v === 0;

export type Goal = Pick<WaterView, "target" | "targetMl">;

/** What one frame of the summary shows. Glass heights are fractions of the glass, bottom up. */
export interface SummaryFrame {
  amount: string;
  line: string;
  /** Bar fill in percent, or null with no target. */
  bar: number | null;
  /** Height of the hatched band for drinks with no recorded amount. */
  unknownTop: number;
  /** Top of the liquid: the hatched band plus the known amount. */
  liquidTop: number;
  /** The amount target's line, or null without one. */
  targetLine: number | null;
}

export function summaryFrame(levels: Levels, goal: Goal): SummaryFrame {
  const ml = Math.max(0, levels.ml);
  const count = Math.max(0, Math.round(levels.count));
  const unknownTop = Math.min(UNKNOWN_MAX, Math.max(0, levels.unknown) * UNKNOWN_STEP);
  const liquidTop = Math.min(1, unknownTop + ml / levels.scale);
  const have = goal.target !== null ? Math.max(0, levels.count) : ml;
  const want = goal.target ?? goal.targetMl;
  const bar = want === null ? null : Math.min(100, (have / want) * 100);
  return {
    amount: formatMl(ml),
    line: summaryLine(count, bar, goal),
    bar,
    unknownTop,
    liquidTop,
    targetLine: goal.targetMl !== null ? Math.min(1, goal.targetMl / levels.scale) : null,
  };
}

function summaryLine(count: number, bar: number | null, goal: Goal): string {
  if (goal.target !== null) return `${count} of ${plural(goal.target, "drink")} · your target`;
  if (goal.targetMl !== null && bar !== null)
    return `${Math.round(bar)}% of your ${formatMl(goal.targetMl)} target · ${plural(count, "drink")}`;
  return `${plural(count, "drink")} today · no target`;
}

/** The summary line at its widest for today's counts: every count digit a 9 with one digit to
 * spare, and a full percentage. Reserving its space keeps the line from rewrapping as it counts. */
export function widestLine(count: number, goal: Goal): string {
  const digits = Math.max(2, String(Math.max(count, goal.target ?? 0)).length + 1);
  return summaryLine(10 ** digits - 1, 100, goal);
}
