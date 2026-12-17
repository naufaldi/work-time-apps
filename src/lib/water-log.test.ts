import { describe, expect, test } from "bun:test";
import type { DrinkView } from "./types";
import { type LogRow, reconcileRows } from "./water-log";

const glass: DrinkView = { id: "d-glass", at: 3_000, ml: 250, name: "Glass" };
const tea: DrinkView = { id: "d-tea", at: 2_000, ml: 200, name: "Tea" };
const drink: DrinkView = { id: "d-drink", at: 1_000, ml: null, name: null };

const onScreen = (drinks: DrinkView[]) => reconcileRows([], drinks, false);
const view = (rows: LogRow[]) => rows.map((r) => `${r.drink.id}${r.gone ? ":leaving" : ""}`);

describe("Today log rows on removal and Undo", () => {
  test("a removed drink keeps its slot while it leaves, and the others stay put", () => {
    const rows = reconcileRows(onScreen([glass, tea, drink]), [glass, drink], true);
    expect(view(rows)).toEqual(["d-glass", "d-tea:leaving", "d-drink"]);
    expect(rows.some((r) => r.appear)).toBe(false);
  });

  test("Undo while it is still leaving brings the same row back in place, once", () => {
    const leaving = reconcileRows(onScreen([glass, tea, drink]), [glass, drink], true);
    const back = reconcileRows(leaving, [glass, { ...tea, id: "restored" }, drink], true);
    expect(view(back)).toEqual(["d-glass", "restored", "d-drink"]);
    expect(back[1].appear).toBe(false);
    expect(back[1].key).toBe(leaving[1].key);
  });

  test("Undo after the row has gone opens it again in its time slot", () => {
    const gone = reconcileRows(onScreen([glass, tea, drink]), [glass, drink], false);
    const back = reconcileRows(gone, [glass, tea, drink], true);
    expect(view(back)).toEqual(["d-glass", "d-tea", "d-drink"]);
    expect(back.map((r) => r.appear)).toEqual([false, true, false]);
  });

  test("removing the first and last quickly, then undoing the last, keeps every row in order", () => {
    const first = reconcileRows(onScreen([glass, tea, drink]), [tea, drink], true);
    const both = reconcileRows(first, [tea], true);
    expect(view(both)).toEqual(["d-glass:leaving", "d-tea", "d-drink:leaving"]);
    const undo = reconcileRows(both, [tea, drink], true);
    expect(view(undo)).toEqual(["d-glass:leaving", "d-tea", "d-drink"]);
  });

  test("removing every drink keeps each leaving row until its exit ends", () => {
    const rows = reconcileRows(onScreen([glass, tea]), [], true);
    expect(view(rows)).toEqual(["d-glass:leaving", "d-tea:leaving"]);
  });

  test("with reduced motion or the tab hidden, a removed drink leaves at once", () => {
    const rows = reconcileRows(onScreen([glass, tea, drink]), [glass, drink], false);
    expect(view(rows)).toEqual(["d-glass", "d-drink"]);
  });

  test("the list first shown opens nothing; a drink logged afterwards opens from closed", () => {
    expect(onScreen([glass, tea]).some((r) => r.appear)).toBe(false);
    const logged: DrinkView = { id: "d-new", at: 4_000, ml: 300, name: "Mug" };
    const rows = reconcileRows(onScreen([glass, tea]), [logged, glass, tea], true);
    expect(rows.map((r) => [r.drink.id, r.appear])).toEqual([
      ["d-new", true],
      ["d-glass", false],
      ["d-tea", false],
    ]);
  });
});
