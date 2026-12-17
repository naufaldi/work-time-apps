import type { DrinkView } from "./types";

export interface LogRow {
  key: string;
  drink: DrinkView;
  gone: boolean;
  appear: boolean;
}

export function reconcileRows(
  prev: readonly LogRow[],
  drinks: readonly DrinkView[],
  animate: boolean,
): LogRow[] {
  const before = new Map(prev.map((r) => [r.drink.id, r]));
  const leaving = prev.filter((r) => r.gone);
  const rows: LogRow[] = drinks.map((drink) => {
    const old =
      before.get(drink.id) ??
      leaving.find(
        ({ drink: d }) =>
          before.has(d.id) && d.at === drink.at && d.ml === drink.ml && d.name === drink.name,
      );
    if (old) before.delete(old.drink.id);
    return { key: old?.key ?? drink.id, drink, gone: false, appear: animate && !old };
  });
  if (!animate) return rows;
  for (const [index, row] of prev.entries()) {
    if (before.has(row.drink.id)) rows.splice(index, 0, { ...row, gone: true, appear: false });
  }
  return rows;
}
