import { useEffect, useLayoutEffect, useRef, useState } from "react";
import type { DrinkView } from "../lib/types";
import { drinkLabel, drinkTime, formatMl } from "../lib/water";
import { type LogRow, reconcileRows } from "../lib/water-log";
import { CrossIcon } from "../ui";
import "./WaterLog.css";

const EXIT_MS = 300;
const REDUCED = "(prefers-reduced-motion: reduce)";

function useLogMotion(visible: boolean): boolean {
  const [keyboard, setKeyboard] = useState(false);
  const [reduced, setReduced] = useState(() => window.matchMedia(REDUCED).matches);
  useEffect(() => {
    if (!visible) return;
    const query = window.matchMedia(REDUCED);
    const change = () => setReduced(query.matches);
    const onKey = () => setKeyboard(true);
    const onPointer = () => setKeyboard(false);
    change();
    query.addEventListener("change", change);
    document.addEventListener("keydown", onKey, true);
    document.addEventListener("pointerdown", onPointer, true);
    return () => {
      query.removeEventListener("change", change);
      document.removeEventListener("keydown", onKey, true);
      document.removeEventListener("pointerdown", onPointer, true);
    };
  }, [visible]);
  return visible && !keyboard && !reduced;
}

function useOpening<T extends HTMLElement>(appear: boolean) {
  const ref = useRef<T>(null);
  const [ready, setReady] = useState(!appear);
  useLayoutEffect(() => {
    if (ready) return;
    ref.current?.getBoundingClientRect();
    setReady(true);
  }, [ready]);
  return { ref, ready };
}

interface RowProps {
  row: LogRow;
  open: boolean;
  last: boolean;
  onRemove: (id: string, button: HTMLButtonElement) => void;
}

function Row({ row, open, last, onRemove }: RowProps) {
  const { ref, ready } = useOpening<HTMLLIElement>(row.appear);
  const d = row.drink;
  const label = drinkLabel(d.name, d.ml);
  const shown = ready && open;
  return (
    <li
      ref={ref}
      className="drink-slot"
      data-state={shown ? "in" : "out"}
      data-last={last || undefined}
      aria-hidden={!open || undefined}
      inert={!open}
    >
      <div className="water-log-clip">
        <div className="water-log-line">
          <span className="t">{drinkTime(d.at)}</span>
          <span className="n" title={label}>
            {label}
          </span>
          <span className={d.ml === null ? "a none" : "a"}>
            {d.ml === null ? "No amount" : formatMl(d.ml)}
          </span>
          <button
            type="button"
            className="x"
            aria-label={`Remove ${label} at ${drinkTime(d.at)}`}
            onClick={(e) => onRemove(d.id, e.currentTarget)}
          >
            <CrossIcon />
          </button>
        </div>
      </div>
    </li>
  );
}

interface WaterLogProps {
  drinks: DrinkView[];
  usual: string;
  animate: boolean;
  remove: (id: string) => Promise<void>;
}

export function WaterLog({ drinks, usual, animate: visible, remove }: WaterLogProps) {
  const animate = useLogMotion(visible);
  const [rows, setRows] = useState(() => reconcileRows([], drinks, false));
  const [seen, setSeen] = useState(drinks);
  if (seen !== drinks) {
    setSeen(drinks);
    setRows(reconcileRows(rows, drinks, animate));
  }
  const heading = useRef<HTMLHeadingElement>(null);
  const list = useRef<HTMLUListElement>(null);

  const leaving = rows.filter((r) => r.gone).map((r) => r.drink.id);
  const goneKey = leaving.join(" ");
  useEffect(() => {
    if (!goneKey) return;
    const t = setTimeout(() => setRows((now) => now.filter((r) => !r.gone)), EXIT_MS);
    return () => clearTimeout(t);
  }, [goneKey]);
  useEffect(() => {
    if (!animate && goneKey) setRows((now) => now.filter((r) => !r.gone));
  }, [animate, goneKey]);

  const isEmpty = drinks.length === 0;
  const onRemove = (id: string, button: HTMLButtonElement) => {
    if (button.matches(":focus-visible")) {
      const buttons = [
        ...(list.current?.querySelectorAll<HTMLButtonElement>("li:not([inert]) button") ?? []),
      ];
      const at = buttons.indexOf(button);
      (buttons[at + 1] ?? buttons[at - 1] ?? heading.current)?.focus({ preventScroll: true });
    }
    void remove(id);
  };

  return (
    <div className="wcard water-log" data-instant={!animate || undefined}>
      <h2 ref={heading} tabIndex={-1}>
        Today
      </h2>
      {rows.length > 0 ? (
        <ul ref={list} className="water-drinks" aria-label="Drinks today">
          {rows.map((r) => (
            <Row
              key={r.key}
              row={r}
              open={!r.gone}
              last={r.drink.id === drinks.at(-1)?.id}
              onRemove={onRemove}
            />
          ))}
        </ul>
      ) : null}
      <div className="drink-slot" data-state={isEmpty ? "in" : "out"} inert={!isEmpty}>
        <div className="water-log-clip">
          <p className="water-empty">
            Nothing logged yet today. One click on the drop in the header logs your {usual}.
          </p>
        </div>
      </div>
    </div>
  );
}
