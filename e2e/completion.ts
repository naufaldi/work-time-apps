/**
 * Real-flow check for static focus completion (NAU-339), on the built Tauri app (e2e-clock
 * feature) through tauri-driver.
 * Usage: bun e2e/completion.ts <app binary> <data dir> <screens dir> [before]
 * "before" drives the same pre-edit steps on the baseline binary (main c8f80bd) and captures the
 * shared before screens while the new checks fail.
 */
import { Database } from "bun:sqlite";
import { mkdirSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { Subprocess } from "bun";
import type { Snapshot } from "../src/lib/types";
import * as wd from "./webdriver";

const [app, dataDir, screensDir, mode] = process.argv.slice(2);
if (!app || !dataDir || !screensDir)
  throw new Error("usage: completion.ts <app binary> <data dir> <screens dir> [before]");
const before = mode === "before";
const phase = before ? "before" : "after";
rmSync(dataDir, { recursive: true, force: true });
mkdirSync(dataDir, { recursive: true });
mkdirSync(screensDir, { recursive: true });

const SEC = 1_000;
const MIN = 60_000;
const PORT = 4444;
const MINI_TITLE = "Work Time · mini";
let offsetMs = new Date().setHours(10, 0, 0, 0) - Date.now();
let driver: Subprocess | null = null;
let s = { id: "", base: "" } as wd.Session;
let mainHandle = "";
const results: { check: string; ok: boolean; detail?: string }[] = [];
const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));

function check(name: string, ok: boolean, detail?: unknown) {
  results.push({ check: name, ok, detail: detail === undefined ? undefined : String(detail) });
  console.log(`${ok ? "PASS" : "FAIL"} ${name}${detail === undefined ? "" : ` — ${detail}`}`);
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

function x(cmd: string[]): string {
  const r = Bun.spawnSync(cmd, { stdout: "pipe", stderr: "pipe" });
  return r.stdout.toString().trim();
}

const mappedMinis = () =>
  x(["wmctrl", "-l"])
    .split("\n")
    .filter((l) => l.endsWith(MINI_TITLE)).length;

async function launch() {
  driver = Bun.spawn(["tauri-driver", "--port", String(PORT)], {
    env: {
      ...process.env,
      WORK_TIME_DATA_DIR: dataDir,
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
  mainHandle = await wd.currentWindow(s);
}

async function kill() {
  await wd.close(s).catch(() => undefined);
  driver?.kill();
  await driver?.exited;
  driver = null;
  x(["pkill", "-f", `^${app}( |$)`]);
  await sleep(400);
}

const invoke = <T>(cmd: string, args?: unknown) =>
  wd.execAsync<T>(
    s,
    "const done = arguments[arguments.length - 1]; window.__TAURI_INTERNALS__.invoke(arguments[0], arguments[1]).then((v) => done(v === null || v === undefined ? {} : v), (e) => done({ error: e }));",
    [cmd, args ?? {}],
  );

const snap = () => invoke<Snapshot>("get_snapshot");
const js = <T>(script: string, args: unknown[] = []) => wd.exec<T>(s, script, args);
const textOf = (css: string) =>
  js<string>(
    "const el = document.querySelector(arguments[0]); return el ? (el.textContent || '').trim() : '';",
    [css],
  );
const visible = (css: string) =>
  js<boolean>(
    "const el = document.querySelector(arguments[0]); return !!el && el.checkVisibility();",
    [css],
  );
const sceneClock = () =>
  js<string>(
    `const el = document.querySelector(".scene:not([data-hidden]) .time");
     if (!el) return "";
     const copy = el.cloneNode(true);
     copy.querySelector(".badge")?.remove();
     return (copy.textContent || "").trim();`,
  );
const rectOf = (css: string) =>
  js<{
    x: number;
    y: number;
    w: number;
    h: number;
    right: number;
    bottom: number;
    scrollWidth: number;
    clientWidth: number;
  } | null>(
    `const el = document.querySelector(arguments[0]);
     if (!el) return null;
     const b = el.getBoundingClientRect();
     return { x: b.x, y: b.y, w: b.width, h: b.height, right: b.right, bottom: b.bottom, scrollWidth: el.scrollWidth, clientWidth: el.clientWidth };`,
    [css],
  );

async function advance(ms: number) {
  offsetMs += ms;
  await invoke("e2e_advance_clock", { ms });
  await sleep(400);
}

const finishTime = (ms: number) => {
  const d = new Date(ms);
  return `${String(d.getHours()).padStart(2, "0")}:${String(d.getMinutes()).padStart(2, "0")}`;
};

/** True when text holds a ticking +overtime count like "+10:13". */
const hasOvertime = (text: string) => /\+\d+:\d{2}/.test(text);

async function inMain() {
  await wd.switchTo(s, mainHandle);
}

async function inMini(handle: string) {
  await wd.switchTo(s, handle);
  await waitFor("mini rendered", async () => (await textOf(".mini-time")) !== "");
}

async function settleScene() {
  await waitFor("scene visible", () => visible(".scene:not([data-hidden])"));
  await waitFor("scene settled", () =>
    js<boolean>(
      "const el = document.querySelector('.scene:not([data-hidden])'); if (!el) return false; const cs = getComputedStyle(el); return cs.opacity === '1' && (cs.transform === 'none' || cs.transform === 'matrix(1, 0, 0, 1, 0, 0)');",
    ),
  );
}

async function settleToday() {
  await wd.click(s, '[data-slot="segmented-control-item"][data-name="today"]').catch(async () => {
    await js(
      'document.querySelector(\'[data-slot="segmented-control-item"][data-name="today"]\')?.click()',
    );
  });
  await waitFor("today visible", () => visible(".today:not([data-hidden])"));
  await waitFor("today settled", () =>
    js<boolean>(
      "const el = document.querySelector('.today:not([data-hidden])'); if (!el) return false; const cs = getComputedStyle(el); return cs.opacity === '1' && (cs.transform === 'none' || cs.transform === 'matrix(1, 0, 0, 1, 0, 0)');",
    ),
  );
}

async function shot(name: string) {
  await wd.execAsync(
    s,
    "const done = arguments[arguments.length - 1]; document.fonts.ready.then(() => done(true));",
  );
  await waitFor("fonts", () => js<boolean>("return document.fonts.status === 'loaded'"));
  await sleep(700);
  const file = `${name}__window__${phase}.png`;
  writeFileSync(join(screensDir as string, file), await wd.screenshot(s));
}

const dbPath = () => join(dataDir as string, "profiles", "local", "work-time.db");
function rows<T = Record<string, unknown>>(
  sql: string,
  ...params: (string | number | null)[]
): T[] {
  const db = new Database(dbPath());
  try {
    return db.query(sql).all(...params) as T[];
  } finally {
    db.close();
  }
}
function one<T = Record<string, unknown>>(
  sql: string,
  ...params: (string | number | null)[]
): T | undefined {
  return rows<T>(sql, ...params)[0];
}
function scalar(sql: string, ...params: (string | number | null)[]): number {
  const r = one<Record<string, number>>(sql, ...params);
  const v = r ? Object.values(r)[0] : 0;
  return Number(v ?? 0);
}

async function dismissSheet() {
  if (!(await visible('[data-slot="dialog-content"]'))) return;
  await js("document.querySelector('[data-slot=\"dialog-content\"] .btn.quiet').click()");
  await waitFor("sheet closed", async () => !(await visible('[data-slot="dialog-content"]')));
}

async function openMini(): Promise<string> {
  await invoke("mini_open");
  await waitFor("mini window", async () => (await wd.windowHandles(s)).length >= 2);
  await sleep(600);
  const handle = (await wd.windowHandles(s)).find((h) => h !== mainHandle) ?? "";
  if (!handle) throw new Error("mini handle missing");
  return handle;
}

/** Checks shared by every focus-done state after 10+ minutes. */
async function checkSceneStatic(label: string, deadline: number) {
  const finish = finishTime(deadline);
  const time = await sceneClock();
  const ssub = await textOf(".scene:not([data-hidden]) .ssub");
  const nav = await textOf(".seg .mini");
  check(`${label}: Scene clock stops at 25:00`, time === "25:00", time);
  check(
    `${label}: Scene names 25 min complete and finish time`,
    ssub === `25 min complete · finished ${finish}`,
    ssub,
  );
  check(`${label}: header nav clock is static 25:00`, nav === "25:00", nav);
  check(
    `${label}: no ticking overtime in Scene or nav`,
    !hasOvertime(await textOf(".scene:not([data-hidden])")) && !hasOvertime(nav),
  );
}

async function checkTodayStatic(label: string, deadline: number, subject: string) {
  const finish = finishTime(deadline);
  const summary = await textOf(".today:not([data-hidden]) .done-summary");
  const card = await textOf('.today:not([data-hidden]) .cycle-card[data-name="outside-cycle"]');
  const ghost = await textOf(
    '.today:not([data-hidden]) .cycle-card[data-name="outside-cycle"] .ghost-btn',
  );
  const go = await textOf('.today:not([data-hidden]) .cycle-card[data-name="outside-cycle"] .go');
  const sent = await textOf(".today:not([data-hidden]) .sent");
  check(
    `${label}: Today shows 25 min complete and finish time`,
    summary === `25 min complete · finished ${finish}` &&
      sent === summary &&
      (subject === "untitled focus"
        ? !card.toLowerCase().includes(subject)
        : card.includes(subject)),
    `${sent} | ${summary}`,
  );
  check(
    `${label}: Today offers Start next focus and Start 5-minute break`,
    ghost === "Start next focus" && go.includes("Start 5-minute break"),
    `ghost=${ghost} go=${go}`,
  );
  check(
    `${label}: extra time stays uncounted and the reminder follows the engine`,
    card.includes("Extra time isn’t counted") &&
      card.includes("Break waiting") === (await snap()).badge,
    card,
  );
  check(
    `${label}: no ticking overtime in Today`,
    !hasOvertime(await textOf(".today:not([data-hidden])")),
  );
}

try {
  await launch();
  await wd.type(s, ".qa input", "Write spec");
  await wd.click(s, ".qa .add");
  await waitFor("task", async () => (await snap()).tasks.some((t) => t.title === "Write spec"));
  await sleep(500);
  await waitFor(
    "toast gone",
    async () => (await wd.findAll(s, ".toasts [data-slot='toast']")).length === 0,
    8000,
  ).catch(() => undefined);
  const taskId = (await snap()).tasks.find((t) => t.title === "Write spec")?.id ?? "";

  // Scenario 1 — linked focus, missed break past 10 minutes, then Start next focus.
  await wd.click(s, `li.row[data-task-id="${taskId}"] .play`);
  await waitFor("linked focus", async () => (await snap()).phase === "focus");
  await settleScene();
  const linked = await snap();
  const deadline1 = linked.deadlineMs ?? 0;
  const session1 = linked.sessionId ?? "";
  await advance(25 * MIN + 3 * SEC);
  await waitFor("linked focus over", async () => (await snap()).phase === "focusOver");
  let st = await snap();
  check(
    "linked focus credits 25 minutes once at the deadline",
    st.today.pomodoros === 1 && st.today.focusMs === 25 * MIN && st.gapStartMs === deadline1,
    `pom=${st.today.pomodoros} focus=${st.today.focusMs} gap=${st.gapStartMs} deadline=${deadline1}`,
  );
  check(
    "Scene offers Start 5-minute break and Start next focus",
    (await textOf(".scene:not([data-hidden]) .pill")).includes("Start 5-minute break") &&
      (await textOf(".scene:not([data-hidden]) .next-focus")) === "Start next focus",
    `${await textOf(".scene:not([data-hidden]) .pill")} | ${await textOf(".scene:not([data-hidden]) .next-focus")}`,
  );
  await checkSceneStatic("at 25:00", deadline1);
  check("no badge before +5", !(await visible(".scene:not([data-hidden]) .badge")));
  await shot("scene-focus-done-linked");

  // Just before +5: still no badge, same static text.
  await advance(4 * MIN + 40 * SEC);
  st = await snap();
  check("badge still hidden before +5", !st.badge, `badge=${st.badge}`);
  await advance(30 * SEC);
  await waitFor("badge", async () => (await snap()).badge);
  await waitFor("badge drawn", () => visible(".scene:not([data-hidden]) .badge"));
  check(
    "at +5 the badge reads break waiting and the count stays static",
    (await textOf(".scene:not([data-hidden]) .badge")) === "break waiting",
    await textOf(".scene:not([data-hidden]) .badge"),
  );
  await checkSceneStatic("at +5", deadline1);
  await shot("scene-focus-done-badge");

  // 12+ minutes missed: static everywhere, one reminder row, no duplicate records.
  await advance(7 * MIN + 10 * SEC);
  await waitFor(
    "missed 12 minutes",
    async () => ((await snap()).nowMs ?? 0) >= deadline1 + 12 * MIN,
  );
  await settleScene();
  await checkSceneStatic("at +12:15", deadline1);
  st = await snap();
  check(
    "missed 12 minutes adds no credit and keeps one open gap",
    st.today.pomodoros === 1 &&
      st.today.focusMs === 25 * MIN &&
      scalar("SELECT COUNT(*) FROM gaps WHERE session_id = ? AND end IS NULL", session1) === 1,
  );
  check(
    "one focus-start, one focus-done and one reminder row for the session",
    scalar(
      "SELECT COUNT(*) FROM notifications WHERE key IN (?, ?, ?)",
      `focus-start:${session1}`,
      `focus-done:${session1}`,
      `remind:${session1}`,
    ) === 3 && scalar("SELECT COUNT(*) FROM notifications") === 3,
    `notifications=${scalar("SELECT COUNT(*) FROM notifications")}`,
  );
  check("no break started by itself", scalar("SELECT COUNT(*) FROM breaks") === 0);

  await settleToday();
  await shot("today-focus-done-linked");
  await checkTodayStatic("linked", deadline1, "Write spec");
  check(
    "Today card shows break waiting after +5",
    (await textOf('.today:not([data-hidden]) .cycle-card[data-name="outside-cycle"]')).includes(
      "Break waiting",
    ),
  );

  // Compact minimum window (760x560): both surfaces keep every control inside the window.
  const resize = async (w: number, h: number) => {
    await wd.setWindowSize(s, w, h);
    await sleep(800);
  };
  await resize(760, 560);
  const compactToday = {
    ghost: await rectOf(".today:not([data-hidden]) .cycle-card .ghost-btn"),
    go: await rectOf(".today:not([data-hidden]) .cycle-card .go"),
    card: await rectOf(".today:not([data-hidden]) .cycle-card"),
    scrollW: await js<number>("return document.documentElement.scrollWidth"),
    innerW: await js<number>("return window.innerWidth"),
  };
  await shot("today-focus-done-compact");
  check(
    "compact 760 px Today keeps both actions inside the card",
    !!compactToday.ghost &&
      !!compactToday.go &&
      !!compactToday.card &&
      compactToday.go.right <= compactToday.ghost.x + 0.5 &&
      compactToday.ghost.right <= compactToday.card.right &&
      compactToday.go.x >= compactToday.card.x &&
      compactToday.card.w <= compactToday.innerW &&
      compactToday.scrollW <= compactToday.innerW,
    JSON.stringify(compactToday),
  );
  await resize(1120, 760);
  await wd.click(s, '[data-slot="segmented-control-item"][data-name="scene"]');
  await settleScene();
  await resize(760, 560);
  const compactScene = {
    pill: await rectOf(".scene:not([data-hidden]) .pill"),
    next: await rectOf(".scene:not([data-hidden]) .next-focus"),
    today: await rectOf(".scene:not([data-hidden]) .acts .round:not(.next-focus)"),
    acts: await rectOf(".scene:not([data-hidden]) .acts"),
    notebook: await rectOf(".scene-notebook"),
    scrollW: await js<number>("return document.documentElement.scrollWidth"),
    innerW: await js<number>("return window.innerWidth"),
  };
  await shot("scene-focus-done-compact");
  check(
    "compact 760 px Scene fits Start 5-minute break, Start next focus and Today above the notebook",
    !!compactScene.pill &&
      !!compactScene.today &&
      !!compactScene.acts &&
      !!compactScene.notebook &&
      (!compactScene.next ||
        (compactScene.pill.right <= compactScene.next.x + 0.5 &&
          compactScene.next.right <= compactScene.today.x + 0.5)) &&
      compactScene.pill.right <= compactScene.today.x + 0.5 &&
      compactScene.today.right <= compactScene.acts.right &&
      compactScene.acts.right <= compactScene.innerW &&
      compactScene.acts.bottom <= compactScene.notebook.y &&
      compactScene.scrollW <= compactScene.innerW,
    JSON.stringify(compactScene),
  );
  await resize(1120, 760);

  // Mini window: static clock, completion line and Start 5-minute break fitting 320 px.
  const miniHandle = await openMini();
  await inMini(miniHandle);
  await waitFor("mini focus done", async () => (await textOf(".mini-kind")).includes("Focus done"));
  await shot("mini-focus-done");
  const miniTime = await textOf(".mini-time");
  const miniDone = await textOf(".mini-done");
  const miniPill = await textOf(".mini-pill");
  const miniBadge = await textOf(".mini-badge");
  check("mini clock stops at 25:00", miniTime === "25:00", miniTime);
  check(
    "mini names 25 min complete and finish time",
    miniDone === `25 min complete · finished ${finishTime(deadline1)}`,
    miniDone,
  );
  check(
    "mini offers Start 5-minute break and shows the badge",
    miniPill.includes("Start 5-minute break") && miniBadge.includes("break waiting"),
    `${miniPill} | ${miniBadge}`,
  );
  check("mini has no ticking overtime", !hasOvertime(await textOf(".mini-win")));
  const miniPillRect = await rectOf(".mini-pill");
  const miniShowRect = await rectOf(".mini-show");
  const miniDoneRect = await rectOf(".mini-done");
  const windowWidth = await js<number>("return window.innerWidth");
  check(
    "mini focus-done controls fit without overlapping at 320 px",
    !!miniPillRect &&
      !!miniShowRect &&
      miniPillRect.right <= miniShowRect.x + 0.5 &&
      miniShowRect.right <= windowWidth + 0.5 &&
      (!miniDoneRect || miniDoneRect.scrollWidth <= miniDoneRect.clientWidth + 1),
    `pill right=${miniPillRect?.right} show x=${miniShowRect?.x} show right=${miniShowRect?.right} width=${windowWidth}`,
  );
  await inMain();
  x(["wmctrl", "-c", MINI_TITLE]);
  await waitFor("mini hidden", async () => mappedMinis() === 0);
  await settleToday();

  // Start next focus from Today: closes the gap at the click and starts one untitled run.
  await wd.click(s, '.today:not([data-hidden]) .cycle-card[data-name="outside-cycle"] .ghost-btn');
  await waitFor("next focus", async () => (await snap()).phase === "focus");
  const next = await snap();
  check(
    "Start next focus opens a fresh untitled focus and keeps one credit",
    next.sessionId !== session1 &&
      next.taskId === null &&
      next.taskTitle === null &&
      next.today.pomodoros === 1 &&
      next.today.focusMs === 25 * MIN,
    `${next.sessionId} task=${next.taskId} pom=${next.today.pomodoros}`,
  );
  check(
    "Start next focus closes the gap once and starts no break",
    scalar('SELECT COUNT(*) FROM gaps WHERE session_id = ? AND "end" IS NOT NULL', session1) ===
      1 &&
      scalar("SELECT COUNT(*) FROM sessions") === 2 &&
      scalar("SELECT COUNT(*) FROM breaks") === 0,
    `gaps=${scalar('SELECT COUNT(*) FROM gaps WHERE session_id = ? AND "end" IS NOT NULL', session1)} sessions=${scalar("SELECT COUNT(*) FROM sessions")}`,
  );
  await advance(2 * SEC);
  await wd.click(s, '.today:not([data-hidden]) .row.is-active .ib[aria-label^="Finish now"]');
  await waitFor("idle", async () => (await snap()).phase === "idle");

  // Scenario 2 — untitled focus, missed break 11:30, Start 5-minute break.
  await wd.click(s, ".today:not([data-hidden]) .just button");
  await waitFor("untitled focus", async () => (await snap()).phase === "focus");
  await settleScene();
  const untitled = await snap();
  const deadline2 = untitled.deadlineMs ?? 0;
  const session3 = untitled.sessionId ?? "";
  check("untitled focus has no task", untitled.taskId === null && untitled.taskTitle === null);
  await advance(25 * MIN + 3 * SEC);
  await waitFor("untitled focus over", async () => (await snap()).phase === "focusOver");
  await advance(11 * MIN + 27 * SEC);
  await waitFor(
    "missed 11:30",
    async () => ((await snap()).nowMs ?? 0) >= deadline2 + 11 * MIN + 30 * SEC,
  );
  await settleScene();
  check(
    "untitled focus done names Untitled and stays static",
    (await textOf(".scene:not([data-hidden]) .label .t")).includes("Untitled focus") &&
      (await sceneClock()) === "25:00" &&
      (await visible(".scene:not([data-hidden]) .badge")),
    await textOf(".scene:not([data-hidden]) .label .t"),
  );
  await checkSceneStatic("untitled", deadline2);
  await shot("scene-focus-done-untitled");
  await settleToday();
  await shot("today-focus-done-untitled");
  await checkTodayStatic("untitled", deadline2, "untitled focus");
  check(
    "untitled focus done keeps one credit and one reminder",
    (await snap()).today.pomodoros === 2 &&
      scalar(
        "SELECT COUNT(*) FROM notifications WHERE key IN (?, ?)",
        `focus-done:${session3}`,
        `remind:${session3}`,
      ) === 2,
  );

  await wd.click(s, '.today:not([data-hidden]) .cycle-card[data-name="outside-cycle"] .go');
  await waitFor("break", async () => (await snap()).phase === "break");
  const brk = await snap();
  const breakRow = one<{ started_at: number; deadline: number; after_session_id: string }>(
    "SELECT started_at, deadline, after_session_id FROM breaks ORDER BY started_at DESC LIMIT 1",
  );
  const gap2 = one<{ start: number; end: number | null; extra_min: number }>(
    'SELECT start, "end", extra_min FROM gaps WHERE session_id = ?',
    session3,
  );
  check(
    "Start 5-minute break runs the full 5 minutes from the click",
    brk.breakDeadlineMs !== null &&
      !!breakRow &&
      breakRow.deadline - breakRow.started_at === 5 * MIN &&
      breakRow.deadline === brk.breakDeadlineMs &&
      breakRow.started_at >= deadline2 + 11 * MIN,
    `deadline-started=${(breakRow?.deadline ?? 0) - (breakRow?.started_at ?? 0)} missed=${(breakRow?.started_at ?? 0) - deadline2}`,
  );
  check(
    "break action closes the gap once at the click and credits no overtime",
    !!gap2 &&
      gap2.start === deadline2 &&
      gap2.end === breakRow?.started_at &&
      gap2.extra_min === 0 &&
      brk.today.focusMs - brk.today.partialMs === 50 * MIN &&
      brk.today.pomodoros === 2 &&
      !brk.badge,
    `gap end=${gap2?.end} started=${breakRow?.started_at} focus=${brk.today.focusMs} partial=${brk.today.partialMs}`,
  );
  await waitFor("extra sheet", () => visible('[data-slot="dialog-content"]'));
  await dismissSheet();
  check(
    "break keeps its click deadline when the extra sheet is dismissed",
    (await snap()).breakDeadlineMs === brk.breakDeadlineMs,
  );
  await advance(5 * MIN + SEC);
  await waitFor("break over", async () => (await snap()).phase === "breakOver");
  check("break end still works as before", (await snap()).phase === "breakOver");

  // Scenario 3 — linked focus, missed break, Start 5-minute break from the Scene pill.
  await settleToday();
  await wd.click(s, `li.row[data-task-id="${taskId}"] .play`);
  await waitFor("linked focus 2", async () => (await snap()).phase === "focus");
  await settleScene();
  const linked2 = await snap();
  const deadline3 = linked2.deadlineMs ?? 0;
  const session4 = linked2.sessionId ?? "";
  await advance(25 * MIN + 3 * SEC);
  await waitFor("linked focus over 2", async () => (await snap()).phase === "focusOver");
  await advance(10 * MIN + 10 * SEC);
  await waitFor(
    "missed 10:10",
    async () => ((await snap()).nowMs ?? 0) >= deadline3 + 10 * MIN + 10 * SEC,
  );
  await shot("scene-focus-done-linked-10m");
  await checkSceneStatic("linked 10m", deadline3);

  // Merged notebook and water controls stay live without disturbing the completion state.
  const beforeNotebook = await snap();
  await wd.type(s, ".scene:not([data-hidden]) .scene-notebook .slip input", "Follow up note");
  await wd.click(s, ".scene:not([data-hidden]) .scene-notebook .slip button");
  await waitFor("notebook added", async () =>
    (await snap()).tasks.some((t) => t.title === "Follow up note"),
  );
  const afterNotebook = await snap();
  check(
    "adding a to-do from the Scene notebook keeps focus done and the finish time",
    afterNotebook.phase === "focusOver" &&
      afterNotebook.gapStartMs === beforeNotebook.gapStartMs &&
      afterNotebook.sessionId === beforeNotebook.sessionId &&
      afterNotebook.today.pomodoros === beforeNotebook.today.pomodoros &&
      (await sceneClock()) === "25:00" &&
      (await textOf(".scene:not([data-hidden]) .ssub")) ===
        `25 min complete · finished ${finishTime(deadline3)}`,
  );
  await waitFor(
    "toast gone",
    async () => (await wd.findAll(s, ".toasts [data-slot='toast']")).length === 0,
    8000,
  ).catch(() => undefined);
  const beforeWater = await snap();
  await wd.click(s, ".water-log-one");
  await waitFor(
    "drink logged",
    async () => (await snap()).water.drinksToday === beforeWater.water.drinksToday + 1,
  );
  const afterWater = await snap();
  check(
    "logging a drink from the merged water control keeps focus done and the finish time",
    afterWater.phase === "focusOver" &&
      afterWater.gapStartMs === beforeWater.gapStartMs &&
      afterWater.sessionId === beforeWater.sessionId &&
      afterWater.today.pomodoros === beforeWater.today.pomodoros &&
      (await sceneClock()) === "25:00" &&
      (await textOf(".scene:not([data-hidden]) .ssub")) ===
        `25 min complete · finished ${finishTime(deadline3)}`,
  );
  await waitFor(
    "toast gone",
    async () => (await wd.findAll(s, ".toasts [data-slot='toast']")).length === 0,
    8000,
  ).catch(() => undefined);
  await wd.click(s, ".scene:not([data-hidden]) .pill");
  await waitFor("break 2", async () => (await snap()).phase === "break");
  const break2 = one<{ started_at: number; deadline: number }>(
    "SELECT started_at, deadline FROM breaks ORDER BY started_at DESC LIMIT 1",
  );
  check(
    "Scene pill starts one full 5-minute break and closes the gap once",
    scalar("SELECT COUNT(*) FROM breaks") === 2 &&
      !!break2 &&
      break2.deadline - break2.started_at === 5 * MIN &&
      scalar(
        'SELECT COUNT(*) FROM gaps WHERE session_id = ? AND "end" = ?',
        session4,
        break2.started_at,
      ) === 1 &&
      scalar("SELECT COUNT(*) FROM gaps WHERE session_id = ? AND extra_min = 0", session4) === 1,
    `breaks=${scalar("SELECT COUNT(*) FROM breaks")}`,
  );
  await waitFor("extra sheet", () => visible('[data-slot="dialog-content"]'));
  await dismissSheet();
  await advance(5 * MIN + SEC);
  await waitFor("break over 2", async () => (await snap()).phase === "breakOver");

  // Scenario 4 — untitled focus, missed break, Start next focus from Today.
  await settleToday();
  await wd.click(s, ".today:not([data-hidden]) .just button");
  await waitFor("untitled focus 2", async () => (await snap()).phase === "focus");
  const untitled2 = await snap();
  const deadline4 = untitled2.deadlineMs ?? 0;
  const session5 = untitled2.sessionId ?? "";
  await advance(25 * MIN + 3 * SEC);
  await waitFor("untitled focus over 2", async () => (await snap()).phase === "focusOver");
  await advance(10 * MIN + 5 * SEC);
  await waitFor(
    "missed 10:05",
    async () => ((await snap()).nowMs ?? 0) >= deadline4 + 10 * MIN + 5 * SEC,
  );
  await settleToday();
  await checkTodayStatic("untitled 10m", deadline4, "untitled focus");
  await wd.click(s, '.today:not([data-hidden]) .cycle-card[data-name="outside-cycle"] .ghost-btn');
  await waitFor("next focus 2", async () => (await snap()).phase === "focus");
  check(
    "untitled Start next focus closes its gap once and keeps the earlier credit",
    scalar('SELECT COUNT(*) FROM gaps WHERE session_id = ? AND "end" IS NOT NULL', session5) ===
      1 &&
      scalar(
        "SELECT COUNT(*) FROM sessions WHERE id = ? AND outcome = 'completed' AND credited_at = ?",
        session5,
        deadline4,
      ) === 1 &&
      scalar("SELECT COUNT(*) FROM breaks") === 2,
    `sessions=${scalar("SELECT COUNT(*) FROM sessions")} breaks=${scalar("SELECT COUNT(*) FROM breaks")}`,
  );
  await wd.click(s, '.today:not([data-hidden]) .row.is-active .ib[aria-label^="Finish now"]');
  await waitFor("idle 2", async () => (await snap()).phase === "idle");

  // Scenario 5 — linked focus, missed break, Start next focus from the Scene button.
  await wd.click(s, `li.row[data-task-id="${taskId}"] .play`);
  await waitFor("linked focus 3", async () => (await snap()).phase === "focus");
  await settleScene();
  const linked3 = await snap();
  const deadline5 = linked3.deadlineMs ?? 0;
  const session6 = linked3.sessionId ?? "";
  await advance(25 * MIN + 3 * SEC);
  await waitFor("linked focus over 3", async () => (await snap()).phase === "focusOver");
  await advance(10 * MIN + 2 * SEC);
  await waitFor(
    "missed 10:02",
    async () => ((await snap()).nowMs ?? 0) >= deadline5 + 10 * MIN + 2 * SEC,
  );
  check(
    "Scene offers Start next focus at 10+ minutes",
    (await textOf(".scene:not([data-hidden]) .next-focus")) === "Start next focus",
    before ? "baseline has no Scene Start next focus" : undefined,
  );
  if (before) {
    await settleToday();
    await wd.click(
      s,
      '.today:not([data-hidden]) .cycle-card[data-name="outside-cycle"] .ghost-btn',
    );
  } else {
    await wd.click(s, ".scene:not([data-hidden]) .next-focus");
  }
  await waitFor("next focus 3", async () => (await snap()).phase === "focus");
  check(
    "Scene Start next focus begins a fresh untitled run and closes the gap once",
    (await snap()).sessionId !== session6 &&
      scalar('SELECT COUNT(*) FROM gaps WHERE session_id = ? AND "end" IS NOT NULL', session6) ===
        1 &&
      scalar(
        "SELECT COUNT(*) FROM sessions WHERE id = ? AND outcome = 'completed' AND credited_at = ?",
        session6,
        deadline5,
      ) === 1,
  );

  // Session totals: every completed focus has one credit, one gap and at most two alert keys.
  const final = await snap();
  const completed = scalar("SELECT COUNT(*) FROM sessions WHERE outcome = 'completed'");
  const focusAlerts = scalar(
    "SELECT COUNT(*) FROM notifications WHERE key LIKE 'focus-done:%' OR key LIKE 'remind:%'",
  );
  const breakOvers = scalar("SELECT COUNT(*) FROM notifications WHERE key LIKE 'break-over:%'");
  check(
    "no duplicate records across five missed-break actions",
    completed === 5 &&
      scalar("SELECT COUNT(*) FROM gaps") === 5 &&
      scalar("SELECT COUNT(*) FROM breaks") === 2 &&
      focusAlerts === completed * 2 &&
      breakOvers === 2 &&
      scalar(
        "SELECT COUNT(*) FROM sessions WHERE outcome = 'completed' AND credited_at IS NULL",
      ) === 0 &&
      scalar("SELECT COUNT(*) FROM gaps WHERE extra_min != 0") === 0 &&
      final.today.focusMs - final.today.partialMs === 125 * MIN &&
      final.today.pomodoros === 5,
    `completed=${completed} gaps=${scalar("SELECT COUNT(*) FROM gaps")} breaks=${scalar("SELECT COUNT(*) FROM breaks")} focusAlerts=${focusAlerts} breakOvers=${breakOvers} credited=${final.today.focusMs - final.today.partialMs}`,
  );
  await invoke("finish");
  await kill();
  offsetMs = new Date(final.nowMs).setHours(23, 50, 0, 0) - Date.now();
  await launch();
  await invoke("start_focus", { args: { taskId: null } });
  const night = await snap();
  await wd.type(s, ".qa input", "Morning notes");
  await advance(11 * MIN);
  check(
    "midnight keeps the active focus and quick-add draft",
    night.phase === "focus" &&
      (await snap()).deadlineMs === night.deadlineMs &&
      (await visible('.today [aria-label="Pause focus"]')) &&
      (await js<boolean>(
        "return document.activeElement === document.querySelector('.qa input') && document.activeElement.value === 'Morning notes'",
      )),
  );
  await advance(15 * MIN);
  await waitFor("night focus complete", async () => (await snap()).phase === "focusOver");
  check(
    "the finish day, not the start day, decides the prompt",
    (await textOf(".today .sent")).startsWith("25 min complete") &&
      (await js<boolean>("return document.activeElement === document.querySelector('.qa input')")),
  );
  await kill();
  offsetMs += 24 * 60 * MIN;
  await launch();
  await wd.click(s, ".fresh-card button");
  await waitFor("archived", async () => (await snap()).tasks.length === 0);
  await waitFor("Undo expired", async () => !(await visible(".toast-action")));
  await shot("today-morning");
  const morning = await snap();
  check(
    "a fresh list leads with quick add, one taskless start and yesterday’s receipt",
    (await textOf(".today .sent")) === "What’s first today?" &&
      (await textOf(".today")).includes(
        `Yesterday · 25 min finished at ${finishTime(night.deadlineMs ?? 0)}`,
      ) &&
      (await textOf(".today .just button")) === "Start focus without a task" &&
      !(await textOf(".today")).includes("Start next focus") &&
      !(await visible(".archive-row")) &&
      morning.phase === "focusOver" &&
      morning.today.pomodoros === 0,
  );
  await wd.click(s, ".today [data-name='outside-cycle'] [data-phase-target]");
  await waitFor("manual morning break", async () => (await snap()).phase === "break");
  const started = await snap();
  check(
    "a late break still starts at five minutes with no automatic credit",
    Math.abs((started.breakDeadlineMs ?? 0) - started.nowMs - 5 * MIN) < 3000 &&
      started.today.focusMs === 0 &&
      started.gapEdit !== null,
  );
  await wd.click(s, ".row-acts .btn.quiet");
  await advance(5 * MIN + SEC);
  check(
    "Skip keeps the ledger clear and break end offers one start",
    (await snap()).today.focusMs === 0 &&
      (await textOf(".today")).includes("Break ended") &&
      (await textOf(".today .just button")) === "Start focus without a task",
  );
} catch (e) {
  if (!before) {
    check("flow completed without error", false, String(e));
    await shot("zz-failure").catch(() => undefined);
  }
  console.log(`FLOW-ERROR ${String(e)}`);
} finally {
  writeFileSync(
    join(screensDir as string, `results-${phase}.json`),
    JSON.stringify(results, null, 2),
  );
  const failed = results.filter((r) => !r.ok).length;
  console.log(`\n${results.length - failed}/${results.length} checks passed`);
  await kill();
  if (!before && failed > 0) process.exit(1);
}
