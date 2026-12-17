/**
 * Real-flow check: Scene's taped Today notebook (NAU-336). Drives the built Tauri app
 * (e2e-clock feature) through tauri-driver.
 * Usage: bun e2e/notebook.ts <app binary> <data dir> <screens dir>
 */
import { mkdirSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { Subprocess } from "bun";
import type { Snapshot } from "../src/lib/types";
import * as wd from "./webdriver";

const [app, dataDir, screensDir] = process.argv.slice(2);
if (!app || !dataDir || !screensDir)
  throw new Error("usage: notebook.ts <app binary> <data dir> <screens dir>");

const PORT = 4444;
const OPEN = [
  "Draft the Q1 handover notes",
  "Review PR #214 feedback",
  "Write the weekly update",
  "Clear the inbox to zero",
  "Plan next week’s sessions",
  "Sort the reading list",
];
const ADDED = "Outline tomorrow’s standup";

interface Rect {
  x: number;
  y: number;
  w: number;
  h: number;
  right: number;
  bottom: number;
}
interface Metrics {
  label: Rect | null;
  time: Rect | null;
  ssub: Rect | null;
  acts: Rect | null;
  pill: Rect | null;
  round: Rect | null;
  notebook: Rect | null;
  input: Rect | null;
  submit: Rect | null;
  headExpanded: string | null;
  headLabel: string | null;
  countText: string | null;
  rows: string[];
  emptyText: string | null;
  list: {
    clientHeight: number;
    scrollHeight: number;
    scrollTop: number;
    overflowY: string;
  } | null;
  inputValue: string | null;
  timeText: string | null;
  colonX: number;
  sunTransform: string | null;
  sceneVisible: boolean;
  todayVisible: boolean;
  windowScroll: number;
}

let driver: Subprocess | null = null;
let s = { id: "", base: "" } as wd.Session;
let offsetMs = 0;
const results: { check: string; ok: boolean; detail?: string }[] = [];
const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));

function check(name: string, ok: boolean, detail?: unknown) {
  results.push({
    check: name,
    ok,
    detail:
      detail === undefined
        ? undefined
        : typeof detail === "string"
          ? detail
          : JSON.stringify(detail),
  });
  console.log(
    `${ok ? "PASS" : "FAIL"} ${name}${detail === undefined ? "" : ` — ${typeof detail === "string" ? detail : JSON.stringify(detail)}`}`,
  );
}

async function launch() {
  driver = Bun.spawn(["tauri-driver", "--port", String(PORT)], {
    env: {
      ...process.env,
      WORK_TIME_DATA_DIR: dataDir as string,
      WORK_TIME_E2E_CLOCK_OFFSET_MS: String(offsetMs),
    },
    stdout: "ignore",
    stderr: "ignore",
  });
  for (let i = 0; i < 60; i++) {
    try {
      s = await wd.connect(`http://127.0.0.1:${PORT}`, app as string);
      break;
    } catch {
      await sleep(200);
    }
  }
  await waitFor("app rendered", async () => (await wd.findAll(s, ".sent")).length > 0);
}

async function kill() {
  await wd.close(s).catch(() => undefined);
  driver?.kill();
  await driver?.exited;
  driver = null;
  await sleep(500);
}

async function waitFor(what: string, fn: () => Promise<boolean>, timeout = 8000) {
  const end = Date.now() + timeout;
  while (Date.now() < end) {
    try {
      if (await fn()) return;
    } catch {}
    await sleep(100);
  }
  throw new Error(`timed out waiting for ${what}`);
}

const visible = (css: string) =>
  wd.exec<boolean>(
    s,
    "const el = document.querySelector(arguments[0]); return !!el && el.checkVisibility();",
    [css],
  );

const snap = () =>
  wd.execAsync<Snapshot>(
    s,
    "const done = arguments[arguments.length - 1]; window.__TAURI_INTERNALS__.invoke('get_snapshot').then(done, (e) => done({ error: e }));",
  );

async function advance(ms: number) {
  offsetMs += ms;
  await wd.execAsync(
    s,
    "const done = arguments[arguments.length - 1]; window.__TAURI_INTERNALS__.invoke('e2e_advance_clock', { ms: arguments[0] }).then(done, (e) => done({ error: e }));",
    [ms],
  );
  await sleep(400);
}

async function shot(name: string) {
  await sleep(450);
  writeFileSync(join(screensDir as string, `${name}.png`), await wd.screenshot(s));
}

async function taskIdByTitle(title: string): Promise<string> {
  const t = (await snap()).tasks.find((x) => x.title === title);
  if (!t) throw new Error(`no task ${title}`);
  return t.id;
}

async function addToday(title: string) {
  await wd.type(s, ".qa input", title);
  await wd.click(s, ".qa .add");
  await waitFor(`task ${title}`, async () => (await snap()).tasks.some((t) => t.title === title));
}

const metrics = () =>
  wd.exec<Metrics>(
    s,
    `return (() => {
      const rect = (sel) => {
        const el = document.querySelector(sel);
        if (!el) return null;
        const b = el.getBoundingClientRect();
        return { x: b.x, y: b.y, w: b.width, h: b.height, right: b.right, bottom: b.bottom };
      };
      const head = document.querySelector(".scene-notebook-head");
      const list = document.querySelector(".scene-notebook-list");
      const sun = document.querySelector(".scene .sun");
      const nodes = document.createTreeWalker(document.querySelector(".scene .time"), NodeFilter.SHOW_TEXT);
      const colon = document.createRange();
      while (nodes.nextNode()) {
        const i = nodes.currentNode.data.indexOf(":");
        if (i < 0) continue;
        colon.setStart(nodes.currentNode, i);
        colon.setEnd(nodes.currentNode, i + 1);
        break;
      }
      return {
        label: rect(".scene .label"),
        time: rect(".scene .time"),
        ssub: rect(".scene .ssub"),
        acts: rect(".scene .acts"),
        pill: rect(".scene .pill"),
        round: rect(".scene .round"),
        notebook: rect(".scene-notebook"),
        input: rect(".scene-notebook .slip input"),
        submit: rect(".scene-notebook .slip button"),
        headExpanded: head ? head.getAttribute("aria-expanded") : null,
        headLabel: head ? head.getAttribute("aria-label") : null,
        countText: document.querySelector(".scene-notebook-count")?.textContent?.trim() ?? null,
        rows: [...document.querySelectorAll(".scene-notebook-row-title")].map((e) => e.textContent ?? ""),
        emptyText: document.querySelector(".scene-notebook-empty")?.textContent?.trim() ?? null,
        list: list
          ? {
              clientHeight: list.clientHeight,
              scrollHeight: list.scrollHeight,
              scrollTop: list.scrollTop,
              overflowY: getComputedStyle(list).overflowY,
            }
          : null,
        inputValue: document.querySelector(".scene-notebook .slip input")?.value ?? null,
        timeText: document.querySelector(".scene .time")?.textContent?.trim() ?? null,
        colonX: colon.getBoundingClientRect().x,
        sunTransform: sun ? getComputedStyle(sun).transform : null,
        sceneVisible: !!document.querySelector(".scene:not([data-hidden])"),
        todayVisible: !!document.querySelector(".today:not([data-hidden])"),
        windowScroll: window.scrollY,
      };
    })()`,
  );

const sceneSettled = () =>
  wd.exec<boolean>(
    s,
    `const el = document.querySelector(".scene");
     if (!el) return false;
     const cs = getComputedStyle(el);
     return cs.opacity === "1" && (cs.transform === "none" || cs.transform === "matrix(1, 0, 0, 1, 0, 0)");`,
  );

const panelExpanded = () =>
  wd.exec<boolean>(
    s,
    `const p = document.querySelector('[data-slot="collapsible-panel"]');
     const inner = p ? p.firstElementChild : null;
     if (!p || !inner) return false;
     const ph = p.getBoundingClientRect().height;
     return ph > 20 && ph >= inner.getBoundingClientRect().height - 1;`,
  );

function overlap(a: Rect | null, b: Rect | null): number {
  if (!a || !b) return 0;
  const w = Math.min(a.right, b.right) - Math.max(a.x, b.x);
  const h = Math.min(a.bottom, b.bottom) - Math.max(a.y, b.y);
  return w > 0 && h > 0 ? +(w * h).toFixed(1) : 0;
}

function controlsBelow(m: Metrics) {
  return {
    label: overlap(m.notebook, m.label),
    time: overlap(m.notebook, m.time),
    ssub: overlap(m.notebook, m.ssub),
    acts: overlap(m.notebook, m.acts),
    pill: overlap(m.notebook, m.pill),
    round: overlap(m.notebook, m.round),
  };
}

function controlDiff(a: Metrics, b: Metrics) {
  const diffs: Record<string, number> = {};
  let max = 0;
  for (const k of ["label", "ssub", "acts", "pill", "round"] as const) {
    const ra = a[k];
    const rb = b[k];
    if (!ra || !rb) return { max: Number.POSITIVE_INFINITY, diffs };
    const d = Math.max(
      Math.abs(ra.x - rb.x),
      Math.abs(ra.y - rb.y),
      Math.abs(ra.w - rb.w),
      Math.abs(ra.h - rb.h),
    );
    diffs[k] = +d.toFixed(2);
    max = Math.max(max, d);
  }
  if (!a.time || !b.time) return { max: Number.POSITIVE_INFINITY, diffs };
  const td = Math.max(
    Math.abs(a.time.x + a.time.w / 2 - (b.time.x + b.time.w / 2)),
    Math.abs(a.time.y - b.time.y),
    Math.abs(a.time.h - b.time.h),
  );
  diffs.time = +td.toFixed(2);
  max = Math.max(max, td);
  return { max: +max.toFixed(2), diffs };
}

try {
  rmSync(dataDir as string, { recursive: true, force: true });
  mkdirSync(dataDir as string, { recursive: true });
  mkdirSync(screensDir as string, { recursive: true });
  await launch();

  for (const title of OPEN) await addToday(title);
  // Let the Today quick-add toast clear so Scene screenshots show the notebook alone.
  await sleep(2600);
  const first = await taskIdByTitle(OPEN[0] as string);
  await wd.click(s, `.row[data-task-id="${first}"] .play`);
  await waitFor("scene visible", () => visible(".scene:not([data-hidden])"));
  await waitFor("scene settled", sceneSettled);
  await waitFor("notebook head", () => visible(".scene-notebook-head"));

  const snapA = await snap();
  const collapsed = await metrics();
  check(
    "collapsed notebook shows Today, 6 open and a closed disclosure",
    collapsed.countText === "6 open" &&
      collapsed.headExpanded === "false" &&
      collapsed.headLabel === "Today, 6 open — show list",
    { count: collapsed.countText, expanded: collapsed.headExpanded, label: collapsed.headLabel },
  );
  check(
    "quick add stays visible when collapsed",
    (await visible(".scene-notebook .slip input")) &&
      (await visible(".scene-notebook .slip button")),
  );
  await shot("01-scene-notebook-collapsed");

  await wd.click(s, ".scene-notebook-head");
  await waitFor("notebook list", () => visible(".scene-notebook-list"));
  await waitFor("notebook panel expanded", panelExpanded, 5000);
  await sleep(120);
  const open = await metrics();
  check(
    "expanding reveals all six open tasks in order",
    open.headExpanded === "true" &&
      open.headLabel === "Today, 6 open — hide list" &&
      JSON.stringify(open.rows) === JSON.stringify(OPEN),
    { expanded: open.headExpanded, rows: open.rows.join(" | ") },
  );
  check(
    "list is bounded and scrolls internally",
    !!open.list &&
      open.list.overflowY === "auto" &&
      open.list.scrollHeight > open.list.clientHeight &&
      open.list.clientHeight >= 110 &&
      open.list.clientHeight <= 116,
    open.list,
  );
  const openDiff = controlDiff(collapsed, open);
  check(
    "timer, label, subtitle and controls stay put when expanded",
    openDiff.max <= 1,
    openDiff.diffs,
  );
  check(
    "expanded notebook never covers the timer or controls",
    Object.values(controlsBelow(open)).every((v) => v === 0),
    {
      overlaps: controlsBelow(open),
      gapBelowActs:
        open.notebook && open.acts ? +(open.notebook.y - open.acts.bottom).toFixed(1) : null,
    },
  );
  await shot("02-scene-notebook-open");

  await wd.exec(
    s,
    "const l = document.querySelector('.scene-notebook-list'); l.scrollTop = l.scrollHeight;",
  );
  await sleep(200);
  const scrolled = await metrics();
  check(
    "scrolling moves only the internal list",
    !!scrolled.list &&
      scrolled.list.scrollTop > 0 &&
      scrolled.windowScroll === 0 &&
      controlDiff(collapsed, scrolled).max <= 1 &&
      Math.abs((scrolled.notebook?.y ?? 0) - (open.notebook?.y ?? 0)) <= 0.5,
    { scrollTop: scrolled.list?.scrollTop, notebookY: [open.notebook?.y, scrolled.notebook?.y] },
  );
  await shot("03-scene-notebook-scrolled");

  const beforeTick = await metrics();
  await advance(60_000);
  const afterTick = await metrics();
  check(
    "timer keeps counting and the sun keeps moving while open",
    beforeTick.timeText !== afterTick.timeText &&
      beforeTick.sunTransform !== afterTick.sunTransform &&
      (await snap()).deadlineMs === snapA.deadlineMs,
    {
      time: [beforeTick.timeText, afterTick.timeText],
      sunChanged: beforeTick.sunTransform !== afterTick.sunTransform,
    },
  );

  await wd.type(s, ".scene-notebook .slip input", ADDED);
  await wd.click(s, ".scene-notebook .slip button");
  await waitFor("toast", async () =>
    (await wd.text(s, ".toasts")).includes("Added to Today · timer untouched"),
  );
  await waitFor("task persisted", async () => (await snap()).tasks.some((t) => t.title === ADDED));
  await waitFor("count 7 open", async () => (await metrics()).countText === "7 open");
  const added = await metrics();
  const snapB = await snap();
  check(
    "adding from the notebook persists the task and updates count/list",
    added.countText === "7 open" &&
      added.rows.length === 7 &&
      added.rows.includes(ADDED) &&
      added.inputValue === "",
    { count: added.countText, rows: added.rows.length, input: added.inputValue },
  );
  check(
    "adding never pauses, resets or reassigns focus and stays on Scene",
    snapB.phase === snapA.phase &&
      snapB.paused === snapA.paused &&
      snapB.deadlineMs === snapA.deadlineMs &&
      snapB.taskId === snapA.taskId &&
      snapB.sessionId === snapA.sessionId &&
      added.sceneVisible &&
      !added.todayVisible &&
      added.headExpanded === "true",
    {
      phase: [snapA.phase, snapB.phase],
      deadlineEqual: snapA.deadlineMs === snapB.deadlineMs,
      taskSame: snapA.taskId === snapB.taskId,
    },
  );
  check(
    "adding leaves timer and controls in place",
    controlDiff(collapsed, added).max <= 1 &&
      Object.values(controlsBelow(added)).every((v) => v === 0),
    controlDiff(collapsed, added).diffs,
  );
  await wd.exec(
    s,
    "const l = document.querySelector('.scene-notebook-list'); l.scrollTop = l.scrollHeight;",
  );
  await sleep(200);
  const addedScrolled = await metrics();
  check(
    "the new task is visible at the end of the scrolled list",
    addedScrolled.rows.length === 7 && addedScrolled.rows[6] === ADDED,
    addedScrolled.rows.join(" | "),
  );
  await shot("04-scene-notebook-added");

  const running = await metrics();
  await wd.click(s, ".scene .pill");
  await waitFor("Resume", async () => (await wd.text(s, ".scene .pill")).includes("Resume"));
  await sleep(200);
  const paused = await metrics();
  check(
    "Pause and Resume keep both action targets in place above the open notebook",
    !!running.pill &&
      !!paused.pill &&
      !!running.round &&
      !!paused.round &&
      Math.abs(running.pill.x - paused.pill.x) < 1 &&
      Math.abs(running.pill.w - paused.pill.w) < 1 &&
      Math.abs(running.round.x - paused.round.x) < 1 &&
      Math.abs(running.round.y - paused.round.y) < 1,
  );
  await wd.click(s, ".scene .pill");
  await waitFor("Pause", async () => (await wd.text(s, ".scene .pill")).includes("Pause"));
  const resumed = await snap();
  if (resumed.deadlineMs === null) throw new Error("Expected a running focus");
  await advance(resumed.deadlineMs - resumed.nowMs - 194_000);
  const positions: number[] = [];
  for (const time of ["03:12", "03:11", "03:10"]) {
    await waitFor(time, async () => {
      const dial = await metrics();
      if (dial.timeText !== time) return false;
      positions.push(dial.colonX);
      return true;
    });
  }
  check(
    "the colon stays still as the last digit changes",
    Math.min(...positions) > 0 && Math.max(...positions) - Math.min(...positions) < 1,
    positions,
  );

  await wd.click(s, ".scene-notebook-head");
  await waitFor("list collapsed", async () => !(await visible(".scene-notebook-list")));
  await sleep(300);
  const recollapsed = await metrics();
  check(
    "collapsing hides the list and keeps controls and quick add stable",
    recollapsed.headExpanded === "false" &&
      recollapsed.list === null &&
      controlDiff(collapsed, recollapsed).max <= 1 &&
      (await visible(".scene-notebook .slip input")) &&
      (await visible(".scene-notebook .slip button")),
    controlDiff(collapsed, recollapsed).diffs,
  );

  // Fresh profile: 0 open, then one added from the empty notebook.
  await kill();
  rmSync(dataDir as string, { recursive: true, force: true });
  mkdirSync(dataDir as string, { recursive: true });
  await launch();
  await wd.click(s, '[data-slot="segmented-control-item"][data-name="scene"]');
  await waitFor("scene visible", () => visible(".scene:not([data-hidden])"));
  await waitFor("scene settled", sceneSettled);
  await wd.click(s, ".scene-notebook-head");
  await waitFor("empty notebook", () => visible(".scene-notebook-empty"));
  await waitFor("empty panel expanded", panelExpanded, 5000);
  await sleep(120);
  const empty = await metrics();
  check(
    "zero open shows 0 open and the empty notebook message with quick add",
    empty.countText === "0 open" &&
      (empty.emptyText ?? "").includes("Nothing open in Today") &&
      empty.rows.length === 0 &&
      (await visible(".scene-notebook .slip input")) &&
      (await visible(".scene-notebook .slip button")),
    { count: empty.countText, empty: empty.emptyText },
  );
  await shot("05-scene-notebook-empty");
  await wd.type(s, ".scene-notebook .slip input", "Start something small");
  await wd.click(s, ".scene-notebook .slip button");
  await waitFor("one open", async () => (await metrics()).countText === "1 open");
  await sleep(300);
  const one = await metrics();
  check(
    "adding from the empty notebook shows the new row and keeps Scene",
    one.countText === "1 open" &&
      JSON.stringify(one.rows) === JSON.stringify(["Start something small"]) &&
      one.sceneVisible &&
      !one.todayVisible,
    { count: one.countText, rows: one.rows.join(" | ") },
  );
  await shot("06-scene-notebook-one-open");
} catch (e) {
  check("flow completed", false, e instanceof Error ? e.message : e);
  try {
    await shot("zz-failure");
  } catch {}
} finally {
  await kill().catch(() => undefined);
  writeFileSync(join(screensDir as string, "results.json"), JSON.stringify(results, null, 2));
  const failed = results.filter((x) => !x.ok).length;
  console.log(`\n${results.length - failed}/${results.length} checks passed`);
  process.exit(failed === 0 ? 0 : 1);
}
