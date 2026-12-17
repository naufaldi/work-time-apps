import { useId } from "react";
import type { Scenery } from "../lib/types";

export interface Palette {
  top: string;
  bot: string;
  a: string;
  b: string;
}

export const SCENERY_NAMES: Record<Scenery, string> = {
  hills: "Hills",
  coast: "Coast",
  pines: "Pines",
};

export const SCENERIES = Object.keys(SCENERY_NAMES) as Scenery[];

const INK = "#1D1712";
const PAPER = "#FFF6E6";
const LAMP = "#FFE7A3";

/** A jagged row of pine tops: short near the middle, where the timer and buttons sit, and
 * taller toward both edges. Deterministic, so the row never reshuffles between renders. */
function pineRow(base: number, step: number, low: number, rise: number): string {
  const parts = [`M0 700 L0 ${base}`];
  for (let x = step / 2, i = 0; x < 1200 + step; x += step, i++) {
    const edge = Math.abs(x - 600) / 600;
    const h = low + rise * edge * edge + ((i * 37) % 11);
    parts.push(`L${x - step / 2} ${base} L${x} ${base - h}`);
  }
  parts.push(`L1200 ${base} L1200 700Z`);
  return parts.join(" ");
}

const PINES_BACK = pineRow(548, 30, 18, 70);
const PINES_MID = pineRow(604, 46, 26, 96);

function bigPine(x: number, base: number, h: number): string {
  const w = h * 0.46;
  const tier = (top: number, bottom: number, half: number) =>
    `M${x} ${top} L${x + half} ${bottom} L${x - half} ${bottom}Z`;
  return [
    tier(base - h, base - h * 0.52, w * 0.55),
    tier(base - h * 0.76, base - h * 0.24, w * 0.78),
    tier(base - h * 0.5, base, w),
  ].join(" ");
}

function Hills({ p }: { p: Palette }) {
  return (
    <>
      <path
        className="land"
        d="M0 520 C 180 440 360 470 520 520 S 860 600 1200 470 L1200 700 L0 700Z"
        fill={p.a}
        opacity=".55"
      />
      <path
        className="land"
        d="M0 590 C 220 520 420 560 640 600 S 980 640 1200 560 L1200 700 L0 700Z"
        fill={p.a}
      />
      <path
        className="land"
        d="M0 650 C 260 610 520 640 760 660 S 1060 670 1200 640 L1200 700 L0 700Z"
        fill={p.b}
      />
    </>
  );
}

function Coast({ p, sunX }: { p: Palette; sunX: number }) {
  return (
    <>
      <path
        className="land"
        d="M140 506 C 180 484 222 472 262 480 C 296 466 338 468 372 484 C 398 490 420 498 438 506 Z M688 506 C 704 494 728 490 748 497 C 756 500 762 503 768 506 Z"
        fill={p.a}
        opacity=".7"
      />
      <rect className="land" x="0" y="505" width="1200" height="195" fill={p.a} opacity=".55" />
      <path
        className="land"
        d="M920 474 L760 446 L760 502 Z"
        fill="#fff"
        opacity=".22"
        stroke="none"
      />
      <g className="glints" style={{ transform: `translateX(${sunX}px)` }}>
        <path
          d="M-46 516 H46 M-34 530 H34 M-24 545 H24 M-16 561 H16"
          stroke="#fff"
          strokeOpacity=".55"
          strokeWidth="4"
          strokeLinecap="round"
        />
      </g>
      <path
        d="M470 532 q 14 -7 28 0 M560 548 q 12 -6 24 0 M818 528 q 14 -7 28 0 M330 552 q 16 -7 32 0 M700 556 q 12 -6 24 0 M190 532 q 12 -6 24 0 M1010 552 q 14 -7 28 0"
        fill="none"
        stroke="#fff"
        strokeOpacity=".5"
        strokeWidth="3"
        strokeLinecap="round"
      />
      <path
        className="land"
        d="M0 586 C 120 576 240 594 360 584 S 600 574 720 584 S 960 596 1080 584 S 1200 580 1200 580 L1200 700 L0 700Z"
        fill={p.a}
      />
      <path
        d="M90 612 q 18 -8 36 0 M430 606 q 16 -7 32 0 M610 618 q 18 -8 36 0 M760 604 q 16 -7 32 0"
        fill="none"
        stroke="#fff"
        strokeOpacity=".4"
        strokeWidth="3"
        strokeLinecap="round"
      />
      <g className="boat">
        <path d="M620 572 V 522" stroke={INK} strokeWidth="3" strokeLinecap="round" />
        <path d="M624 524 L 624 566 L 654 566 Z" fill={PAPER} />
        <path d="M616 532 L 616 566 L 596 566 Z" fill={PAPER} opacity=".85" />
        <path className="land" d="M588 572 H 656 L 644 586 H 600 Z" fill={p.b} />
      </g>
      <path
        className="land"
        d="M790 700 L790 640 C 826 602 862 566 902 552 C 942 538 990 530 1040 532 C 1100 534 1160 550 1200 562 L1200 700Z"
        fill={p.b}
      />
      <g className="lighthouse">
        <path d="M904 548 L912 452 L936 452 L944 548 Z" fill={PAPER} />
        <path className="land" d="M907 516 L941 516 L943 532 L905 532 Z" fill={p.b} />
        <path className="land" d="M910 482 L938 482 L940 498 L909 498 Z" fill={p.b} />
        <rect x="910" y="434" width="28" height="18" rx="2" fill={LAMP} />
        <rect x="904" y="450" width="40" height="5" rx="2" fill={INK} />
        <path d="M904 434 L924 416 L944 434 Z" fill={INK} />
      </g>
      <path
        className="land"
        d="M0 648 C 150 634 300 644 430 664 C 490 674 528 690 546 700 L0 700Z"
        fill={p.b}
      />
    </>
  );
}

function Pines({ p }: { p: Palette }) {
  return (
    <>
      <path
        className="land"
        d="M300 560 L470 486 L540 506 L620 455 L700 500 L760 480 L900 560 Z"
        fill={p.a}
        opacity=".35"
      />
      <path d="M603 466 L620 455 L638 467 L629 471 L620 465 L611 472 Z" fill="#fff" opacity=".75" />
      <path className="land" d={PINES_BACK} fill={p.a} opacity=".55" />
      <path
        d="M0 572 C 200 556 400 582 600 568 S 1000 556 1200 572 L1200 592 C 1000 580 800 602 600 590 S 200 584 0 598Z"
        fill="#fff"
        opacity=".3"
      />
      <path className="land" d={PINES_MID} fill={p.a} />
      <g className="cabin">
        <rect className="land" x="676" y="584" width="44" height="26" fill={p.b} />
        <path d="M668 586 L698 562 L728 586 Z" fill={INK} />
        <rect x="708" y="562" width="7" height="14" fill={INK} />
        <rect x="690" y="592" width="12" height="10" rx="1.5" fill={LAMP} />
      </g>
      <path
        className="land"
        d="M0 650 C 260 634 520 660 780 652 S 1100 638 1200 646 L1200 700 L0 700Z"
        fill={p.b}
      />
      <path
        className="land"
        d={`${bigPine(110, 664, 270)} ${bigPine(212, 668, 170)} ${bigPine(1080, 662, 290)} ${bigPine(978, 666, 180)}`}
        fill={p.b}
      />
    </>
  );
}

/** Every landscape stacked in the Scene sky; only the chosen one shows, so switching is a
 * crossfade that can reverse halfway without a jump. */
export function Landscapes({
  shown,
  palette,
  sunX,
}: {
  shown: Scenery;
  palette: Palette;
  sunX: number;
}) {
  return (
    <>
      <g className="landscape" data-scenery="hills" data-on={shown === "hills" || undefined}>
        <Hills p={palette} />
      </g>
      <g className="landscape" data-scenery="coast" data-on={shown === "coast" || undefined}>
        <Coast p={palette} sunX={sunX} />
      </g>
      <g className="landscape" data-scenery="pines" data-on={shown === "pines" || undefined}>
        <Pines p={palette} />
      </g>
    </>
  );
}

/** A small picture of one landscape under the current phase's sky, for the picker. */
export function SceneryThumb({ scenery, palette }: { scenery: Scenery; palette: Palette }) {
  const id = `thumb-${useId().replace(/:/g, "")}`;
  return (
    <svg viewBox="240 400 720 300" preserveAspectRatio="xMidYMax slice" aria-hidden="true">
      <defs>
        <linearGradient id={id} x1="0" y1="0" x2="0" y2="1">
          <stop offset="0" stopColor={palette.top} />
          <stop offset="1" stopColor={palette.bot} />
        </linearGradient>
      </defs>
      <rect x="0" y="0" width="1200" height="700" fill={`url(#${id})`} />
      <circle cx="420" cy="452" r="34" fill={PAPER} />
      {scenery === "hills" ? <Hills p={palette} /> : null}
      {scenery === "coast" ? <Coast p={palette} sunX={420} /> : null}
      {scenery === "pines" ? <Pines p={palette} /> : null}
    </svg>
  );
}

export function SceneryIcon() {
  return (
    <svg width="20" height="20" viewBox="0 0 20 20" aria-hidden="true">
      <circle cx="14" cy="6" r="2.4" fill="currentColor" />
      <path
        d="M1.5 16.5 L7 8.5 L10.4 13.4 L12.6 10.6 L18.5 16.5 Z"
        fill="none"
        stroke="currentColor"
        strokeWidth="1.8"
        strokeLinejoin="round"
      />
    </svg>
  );
}
