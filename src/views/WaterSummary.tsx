import { type CSSProperties, useId, useLayoutEffect, useRef } from "react";
import type { WaterView } from "../lib/types";
import { formatMl, plural, waterProgress } from "../lib/water";
import {
  advance,
  levelsOf,
  type Motion,
  resting,
  retarget,
  type SummaryFrame,
  shown,
  still,
  summaryFrame,
  widestLine,
} from "../lib/water-motion";
import { ProgressBar } from "../ui";
import "./WaterSummary.css";

const W = 120;
const H = 240;
const GLASS = `M2 14 Q2 2 14 2 H${W - 14} Q${W - 2} 2 ${W - 2} 14 V${H - 22} Q${W - 2} ${H - 2} ${W - 22} ${H - 2} H22 Q2 ${H - 2} 2 ${H - 22} Z`;
const MAX_TILT = 5;

const y = (fraction: number) => H - fraction * H;

/** The liquid's outline: flat at rest, its surface leaning while the level moves. */
function liquidPath(top: number, tilt: number): string {
  const level = y(top);
  const a = Math.max(-MAX_TILT, Math.min(MAX_TILT, tilt));
  return `M0 ${H} V${level + a} C${W * 0.35} ${level + a * 0.4} ${W * 0.65} ${level - a * 0.4} ${W} ${level - a} V${H} Z`;
}

function unknownText(n: number): string {
  return n === 1
    ? "1 drink has no amount recorded, so it isn't in the total."
    : `${n} drinks have no amount recorded, so they aren't in the total.`;
}

function trueLine(w: WaterView): string {
  const progress = waterProgress(w);
  if (w.target !== null) return `${w.drinksToday} of ${plural(w.target, "drink")} · your target`;
  if (w.targetMl !== null && progress)
    return `${progress.pct}% of your ${formatMl(w.targetMl)} target · ${plural(w.drinksToday, "drink")}`;
  return `${plural(w.drinksToday, "drink")} today · no target`;
}

interface Props {
  water: WaterView;
  /** False while the tab is hidden: changes land at once instead of playing unseen. */
  animate: boolean;
}

/** Today's Water summary: the glass, the amount, the drink count and the target bar. One
 * motion drives all four, so a logged or undone drink rises or drains everywhere at once. */
export function WaterSummary({ water: w, animate }: Props) {
  const ids = useId();
  const clip = `${ids}-glass`;
  const hatch = `${ids}-hatch`;
  const shine = `${ids}-shine`;
  const motion = useRef<Motion | null>(null);
  if (motion.current === null) motion.current = still(levelsOf(w));
  const root = useRef<HTMLDivElement>(null);
  const liquid = useRef<SVGPathElement>(null);
  const band = useRef<SVGRectElement>(null);
  const amount = useRef<HTMLDivElement>(null);
  const line = useRef<HTMLSpanElement>(null);
  const goal = { target: w.target, targetMl: w.targetMl };
  const goalRef = useRef(goal);
  goalRef.current = goal;
  /** The last count of drinks without an amount; its line keeps its space once it has shown. */
  const lastUnknown = useRef(0);
  if (w.unknownToday > 0) lastUnknown.current = w.unknownToday;

  const view = summaryFrame(shown(motion.current), goal);
  const { ml, count, unknown, scale } = levelsOf(w);

  useLayoutEffect(() => {
    const current = motion.current;
    if (!current) return;
    const reduced = window.matchMedia("(prefers-reduced-motion: reduce)").matches;
    motion.current = retarget(current, { ml, count, unknown, scale }, !animate || reduced);
    function draw(f: SummaryFrame, tilt: number) {
      liquid.current?.setAttribute("d", liquidPath(f.liquidTop, tilt));
      band.current?.setAttribute("y", String(y(f.unknownTop)));
      band.current?.setAttribute("height", String(f.unknownTop * H));
      root.current?.style.setProperty("--water-bar", String(f.bar ?? 0));
      if (f.targetLine !== null)
        root.current?.style.setProperty("--water-target-line", String(f.targetLine));
      const a = amount.current?.firstChild;
      if (a && a.nodeValue !== f.amount) a.nodeValue = f.amount;
      const l = line.current?.firstChild;
      if (l && l.nodeValue !== f.line) l.nodeValue = f.line;
    }
    const paint = (m: Motion) => {
      const f = summaryFrame(shown(m), goalRef.current);
      const span =
        summaryFrame(m.to, goalRef.current).liquidTop -
        summaryFrame(m.from, goalRef.current).liquidTop;
      draw(f, m.v * span * H * 0.025);
    };
    paint(motion.current);
    if (resting(motion.current)) return;
    let last = performance.now();
    let frame = requestAnimationFrame(function step(now) {
      const m = motion.current;
      if (!m) return;
      motion.current = advance(m, Math.min(64, now - last));
      last = now;
      paint(motion.current);
      if (!resting(motion.current)) frame = requestAnimationFrame(step);
    });
    return () => cancelAnimationFrame(frame);
  }, [ml, count, unknown, scale, animate]);

  const style = {
    "--water-bar": String(view.bar ?? 0),
    "--water-target-line": String(view.targetLine ?? 0),
  } as CSSProperties;

  return (
    <div ref={root} className="wcard water-hero water-summary" style={style}>
      <div
        className="water-glass"
        role="img"
        aria-label={`${plural(w.drinksToday, "drink")}, ${formatMl(w.mlToday)} logged`}
      >
        <svg viewBox={`0 0 ${W} ${H}`} preserveAspectRatio="none" aria-hidden="true">
          <defs>
            <clipPath id={clip}>
              <path d={GLASS} />
            </clipPath>
            <pattern
              id={hatch}
              width="8"
              height="8"
              patternUnits="userSpaceOnUse"
              patternTransform="rotate(45)"
            >
              <rect width="8" height="8" className="water-hatch-base" />
              <rect width="4" height="8" className="water-hatch" />
            </pattern>
            <linearGradient id={shine} x1="0" x2="1" y1="0" y2="0">
              <stop offset="0" className="water-shine-edge" />
              <stop offset="0.3" className="water-shine-fade" />
            </linearGradient>
          </defs>
          <g clipPath={`url(#${clip})`}>
            <rect width={W} height={H} className="water-glass-air" />
            <path ref={liquid} className="water-liquid" d={liquidPath(view.liquidTop, 0)} />
            <rect
              ref={band}
              x="0"
              y={y(view.unknownTop)}
              width={W}
              height={view.unknownTop * H}
              fill={`url(#${hatch})`}
            />
            <rect width={W} height={H} fill={`url(#${shine})`} />
          </g>
          <path d={GLASS} className="water-glass-rim" />
        </svg>
        {w.targetMl !== null ? (
          <span className="water-tline">
            <span>Your target</span>
          </span>
        ) : null}
        {w.drinksToday === 0 ? <span className="water-empty-tag">Empty</span> : null}
      </div>
      <div className="water-hero-text">
        <p className="eyebrow">Today</p>
        <p className="sr-only">
          {formatMl(w.mlToday)}, {trueLine(w)}
        </p>
        <div ref={amount} className="water-big" aria-hidden="true">
          {view.amount}
        </div>
        <p className="water-sub" aria-hidden="true">
          <span className="water-sub-ghost">{widestLine(w.drinksToday, goal)}</span>
          <span ref={line}>{view.line}</span>
        </p>
        {lastUnknown.current > 0 ? (
          <p className="water-unknown" data-shown={w.unknownToday > 0 || undefined}>
            <span className="water-unknown-ghost" aria-hidden="true">
              {unknownText(lastUnknown.current)}
            </span>
            <span className="water-unknown-text">
              {w.unknownToday > 0 ? unknownText(w.unknownToday) : ""}
            </span>
          </p>
        ) : null}
        {view.bar !== null ? (
          <ProgressBar label="Progress to your target" value={waterProgress(w)?.pct ?? 0} />
        ) : null}
      </div>
    </div>
  );
}
