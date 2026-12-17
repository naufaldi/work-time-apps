/**
 * Real-flow check: start focus from Scene's Today notebook (NAU-354). Drives the built Tauri
 * app (e2e-clock feature) through tauri-driver.
 * Usage: bun e2e/scene-play.ts <app binary> <data dir> <screens dir> [--before]
 * --before reaches the same states through the start command, for baseline screens on a build
 * without notebook play buttons; its play checks are expected to fail there.
 */
import { mkdirSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { Subprocess } from "bun";
import type { Snapshot } from "../src/lib/types";
import * as wd from "./webdriver";

const [app, dataDir, screensDir, mode] = process.argv.slice(2);
if (!app || !dataDir || !screensDir)
  throw new Error("usage: scene-play.ts <app binary> <data dir> <screens dir> [--before]");
const BEFORE = mode === "--before";

const PORT = 4444;
const MIN = 60_000;
const SEC = 1000;
const TASKS = [
  "Draft the Q1 handover notes",
  "Review PR #214 feedback",
  "Write the weekly update",
  "Clear the inbox to zero",
  "Plan next week’s sessions",
];
const [A, B, C, D, E] = TASKS as [string, string, string, string, string];
const ADDED = "Outline tomorrow’s standup";

interface Notebook {
  rows: {
    title: string;
    active: boolean;
    meta: string | null;
    play: string | null;
    playDisabled: boolean | null;
    h: number;
  }[];
  list: { clientHeight: number; scrollHeight: number; scrollTop: number } | null;
  countText: string | null;
  focused: string;
  sceneVisible: boolean;
  todayVisible: boolean;
  windowScroll: number;
  labelText: string | null;
  chip: string | null;
}

let driver: Subprocess | null = null;
let s = { id: "", base: "" } as wd.Session;
const results: { check: string; ok: boolean; detail?: string }[] = [];
const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));

function check(name: string, ok: boolean, detail?: unknown) {
  const d =
    detail === undefined ? undefined : typeof detail === "string" ? detail : JSON.stringify(detail);
  results.push({ check: name, ok, detail: d });
  console.log(`${ok ? "PASS" : "FAIL"} ${name}${d === undefined ? "" : ` — ${d}`}`);
}

async function launch() {
  driver = Bun.spawn(["tauri-driver", "--port", String(PORT)], {
    env: {
      ...process.env,
      WORK_TIME_DATA_DIR: dataDir as string,
      WORK_TIME_E2E_CLOCK_OFFSET_MS: "0",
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

const invoke = <T>(cmd: string, args: Record<string, unknown> = {}) =>
  wd.execAsync<T>(
    s,
    "const done = arguments[arguments.length - 1]; window.__TAURI_INTERNALS__.invoke(arguments[0], arguments[1]).then(done, (e) => done({ error: e }));",
    [cmd, args],
  );
const snap = () => invoke<Snapshot>("get_snapshot");

async function advance(ms: number) {
  await invoke("e2e_advance_clock", { ms });
  await sleep(400);
}

async function shot(name: string) {
  await sleep(450);
  writeFileSync(join(screensDir as string, `${name}.png`), await wd.screenshot(s));
}

async function idOf(title: string): Promise<string> {
  const t = (await snap()).tasks.find((x) => x.title === title);
  if (!t) throw new Error(`no task ${title}`);
  return t.id;
}

const notebook = () =>
  wd.exec<Notebook>(
    s,
    `return (() => {
      const list = document.querySelector(".scene-notebook-list");
      const a = document.activeElement;
      return {
        rows: [...document.querySelectorAll(".scene-notebook-row")].map((r) => {
          const p = r.querySelector("button");
          return {
            title: r.querySelector(".scene-notebook-row-title")?.textContent ?? "",
            active: r.classList.contains("is-active"),
            meta: r.querySelector(".scene-notebook-row-meta")?.textContent ?? null,
            play: p ? p.getAttribute("aria-label") : null,
            playDisabled: p ? p.disabled : null,
            h: r.offsetHeight,
          };
        }),
        list: list ? { clientHeight: list.clientHeight, scrollHeight: list.scrollHeight, scrollTop: list.scrollTop } : null,
        countText: document.querySelector(".scene-notebook-count")?.textContent?.trim() ?? null,
        focused: a === document.body || !a ? "body" : (a.className || a.tagName) + "|" + (a.getAttribute("aria-label") ?? ""),
        sceneVisible: !!document.querySelector(".scene:not([data-hidden])"),
        todayVisible: !!document.querySelector(".today:not([data-hidden])"),
        windowScroll: window.scrollY,
        labelText: document.querySelector(".scene .label .t")?.textContent ?? null,
        chip: document.querySelector(".scene .cat-chip .chip-text")?.textContent ?? null,
      };
    })()`,
  );

const playSel = (title: string) =>
  `.scene-notebook-row button[aria-label="Start focus on ${title}"]`;

/** Presses a row's play with the mouse; --before starts the same to-do through the command. */
async function playByMouse(title: string) {
  if (BEFORE) {
    await invoke("start_focus", { args: { taskId: await idOf(title), category: null } });
  } else {
    await wd.click(s, playSel(title));
  }
  await sleep(500);
}

/** Focuses a row's play and presses a key on it; --before uses the command. */
async function playByKey(title: string, key: string) {
  if (BEFORE) {
    await invoke("start_focus", { args: { taskId: await idOf(title), category: null } });
  } else {
    await wd.exec(s, "document.querySelector(arguments[0]).focus();", [playSel(title)]);
    await sleep(150);
    await wd.keys(s, key);
  }
  await sleep(500);
}

async function pill() {
  await wd.click(s, ".scene .pill");
  await sleep(400);
}

try {
  rmSync(dataDir as string, { recursive: true, force: true });
  mkdirSync(dataDir as string, { recursive: true });
  mkdirSync(screensDir as string, { recursive: true });
  await launch();
  for (const title of TASKS) {
    await wd.type(s, ".qa input", title);
    await wd.click(s, ".qa .add");
    await waitFor(`task ${title}`, async () => (await snap()).tasks.some((t) => t.title === title));
  }
  await sleep(2600);
  await wd.click(s, '[data-slot="segmented-control-item"][data-name="scene"]');
  await waitFor("scene visible", () => visible(".scene:not([data-hidden])"));
  await wd.click(s, ".scene-notebook-head");
  await waitFor("notebook list", () => visible(".scene-notebook-list"));
  await sleep(400);

  // Idle: every open to-do has its own named, enabled play; rows and the list keep their size.
  const idle = await notebook();
  check(
    "idle: each open to-do has an enabled play named for it",
    idle.rows.length === 5 &&
      idle.rows.every((r) => r.play === `Start focus on ${r.title}` && r.playDisabled === false),
    idle.rows.map((r) => r.play),
  );
  check(
    "rows keep the 38px notebook row height and the list stays bounded and scrolls",
    idle.rows.every((r) => r.h === 38) &&
      !!idle.list &&
      idle.list.clientHeight >= 110 &&
      idle.list.clientHeight <= 116 &&
      idle.list.scrollHeight > idle.list.clientHeight,
    { heights: idle.rows.map((r) => r.h), list: idle.list },
  );
  await shot("01-idle-notebook-open");

  // Untitled focus: play on a to-do names the run and keeps its time.
  await pill();
  const u0 = await snap();
  await advance(2 * MIN);
  const u1 = await snap();
  await playByMouse(A);
  const u2 = await snap();
  const afterName = await notebook();
  check(
    "untitled focus: play names the run, same session and deadline, stays on Scene",
    u0.phase === "focus" &&
      u0.taskId === null &&
      u2.phase === "focus" &&
      u2.taskId === (await idOf(A)) &&
      u2.sessionId === u1.sessionId &&
      u2.deadlineMs === u1.deadlineMs &&
      afterName.sceneVisible &&
      !afterName.todayVisible &&
      afterName.labelText === A,
    {
      before: [u1.taskId, u1.sessionId, u1.deadlineMs],
      after: [u2.taskId, u2.sessionId, u2.deadlineMs],
      label: afterName.labelText,
    },
  );
  check(
    "the active row shows Focusing and has no play; the others keep theirs",
    afterName.rows.find((r) => r.title === A)?.active === true &&
      afterName.rows.find((r) => r.title === A)?.meta === "Focusing" &&
      afterName.rows.find((r) => r.title === A)?.play === null &&
      afterName.rows
        .filter((r) => r.title !== A)
        .every((r) => r.play !== null && r.playDisabled === false),
    afterName.rows.map((r) => `${r.title}:${r.active}:${r.meta}:${r.play}`),
  );

  // Running focus: play on another to-do moves the same run, no reset and no second session.
  await advance(3 * MIN);
  const r1 = await snap();
  await playByMouse(B);
  const r2 = await snap();
  check(
    "running focus: play on another to-do keeps the session, deadline and Pomodoro count",
    r2.phase === "focus" &&
      !r2.paused &&
      r2.taskId === (await idOf(B)) &&
      r2.sessionId === r1.sessionId &&
      r2.deadlineMs === r1.deadlineMs &&
      r2.today.pomodoros === r1.today.pomodoros,
    { session: [r1.sessionId, r2.sessionId], deadline: [r1.deadlineMs, r2.deadlineMs] },
  );
  await shot("02-running-switched");

  // Paused focus: play on another to-do keeps it paused with the same time left.
  await pill();
  await advance(2 * MIN);
  const p1 = await snap();
  await playByMouse(C);
  const p2 = await snap();
  const paused = await notebook();
  check(
    "paused focus: play keeps it paused, same session and time left",
    p1.paused &&
      p2.phase === "focus" &&
      p2.paused &&
      p2.taskId === (await idOf(C)) &&
      p2.sessionId === p1.sessionId &&
      p2.remainingMs === p1.remainingMs,
    { paused: [p1.paused, p2.paused], remaining: [p1.remainingMs, p2.remainingMs] },
  );
  check(
    "the paused active row says Paused",
    paused.rows.find((r) => r.title === C)?.meta === "Paused",
    paused.rows.find((r) => r.title === C)?.meta,
  );
  await shot("03-paused-switched");
  await pill();

  // Focus done -> selected to-do with the mouse: a new session on that to-do.
  await advance(25 * MIN + 3 * SEC);
  const d1 = await snap();
  const done = await notebook();
  check(
    "focus done: every open to-do offers an enabled play",
    d1.phase === "focusOver" && done.rows.every((r) => r.play !== null && r.playDisabled === false),
    { phase: d1.phase, plays: done.rows.map((r) => r.play) },
  );
  await shot("04-focus-done");
  await playByMouse(D);
  const d2 = await snap();
  check(
    "focus done + mouse play: one new session on the picked to-do, one Pomodoro credited",
    d2.phase === "focus" &&
      d2.taskId === (await idOf(D)) &&
      d2.sessionId !== null &&
      d2.sessionId !== d1.sessionId &&
      d2.today.pomodoros === 1 &&
      d2.sessionCategory === done.chip,
    {
      phase: d2.phase,
      task: d2.taskTitle,
      pomodoros: d2.today.pomodoros,
      category: [d2.sessionCategory, done.chip],
    },
  );

  // Focus done -> selected to-do with the keyboard (Enter), from a scrolled list.
  await advance(25 * MIN + 3 * SEC);
  const k1 = await snap();
  if (!BEFORE) await wd.exec(s, "document.querySelector(arguments[0]).focus();", [playSel(E)]);
  await sleep(200);
  const kb = await notebook();
  await playByKey(E, wd.KEY.Enter);
  const k2 = await snap();
  const ka = await notebook();
  check(
    "focus done + Enter on a play: one new session on that to-do",
    k1.phase === "focusOver" &&
      k2.phase === "focus" &&
      k2.taskId === (await idOf(E)) &&
      k2.sessionId !== k1.sessionId &&
      k2.today.pomodoros === 2,
    { phase: [k1.phase, k2.phase], task: k2.taskTitle, pomodoros: k2.today.pomodoros },
  );
  check(
    "keyboard start returns focus to the task list and keeps its scroll position",
    ka.focused.startsWith("scene-notebook-list") &&
      !!kb.list &&
      !!ka.list &&
      kb.list.scrollTop > 0 &&
      Math.abs(kb.list.scrollTop - ka.list.scrollTop) <= 1 &&
      ka.windowScroll === 0,
    { focused: ka.focused, scrollTop: [kb.list?.scrollTop, ka.list?.scrollTop] },
  );
  await shot("05-keyboard-started");

  // Space on a focused play starts that to-do; the Scene Space shortcut does not also pause.
  if (!BEFORE) {
    await wd.keys(s, wd.KEY.Tab);
    await sleep(150);
  }
  const tabbed = await notebook();
  const sp1 = await snap();
  const target = BEFORE ? A : (tabbed.focused.split("|")[1] ?? "").replace("Start focus on ", "");
  await playByKey(target, wd.KEY.Space);
  const sp2 = await snap();
  check(
    "Tab reaches a row play; Space on it moves the run without pausing or resetting",
    tabbed.focused.startsWith("play scene-notebook-play") &&
      sp2.taskId === (await idOf(target)) &&
      sp2.phase === "focus" &&
      !sp2.paused &&
      sp2.sessionId === sp1.sessionId &&
      sp2.deadlineMs === sp1.deadlineMs,
    { focused: tabbed.focused, paused: sp2.paused, session: sp1.sessionId === sp2.sessionId },
  );

  // Quick add keeps working next to the plays and never touches the run.
  const q1 = await snap();
  await wd.type(s, ".scene-notebook .slip input", ADDED);
  await wd.click(s, ".scene-notebook .slip button");
  await waitFor("task added", async () => (await snap()).tasks.some((t) => t.title === ADDED));
  await sleep(300);
  const q2 = await snap();
  const added = await notebook();
  check(
    "quick add adds a row with its own play and leaves the run alone",
    added.countText === "6 open" &&
      added.rows.find((r) => r.title === ADDED)?.play === `Start focus on ${ADDED}` &&
      q2.sessionId === q1.sessionId &&
      q2.deadlineMs === q1.deadlineMs &&
      q2.taskId === q1.taskId,
    { count: added.countText, play: added.rows.find((r) => r.title === ADDED)?.play },
  );

  // Break: plays are visible but disabled, like Today's, and pressing one changes nothing.
  await waitFor(
    "quick-add toast gone",
    async () => (await wd.text(s, ".toasts")).trim() === "",
    8000,
  );
  await advance(25 * MIN + 3 * SEC);
  await pill();
  await waitFor("break started", async () => (await snap()).phase === "break").catch(
    () => undefined,
  );
  const b1 = await snap();
  const brk = await notebook();
  check(
    "break: every play is disabled",
    b1.phase === "break" && brk.rows.every((r) => r.play !== null && r.playDisabled === true),
    { phase: b1.phase, disabled: brk.rows.map((r) => r.playDisabled) },
  );
  if (!BEFORE) await wd.exec(s, "document.querySelector(arguments[0]).click();", [playSel(A)]);
  await sleep(300);
  const b2 = await snap();
  check(
    "break: pressing a disabled play leaves the break running",
    b2.phase === "break" && b2.breakDeadlineMs === b1.breakDeadlineMs,
  );
  await shot("06-break-disabled");

  // Break over: a mouse play starts a new session on that to-do with the Scene's category.
  await advance(5 * MIN + SEC);
  const o1 = await snap();
  await playByMouse(B);
  const o2 = await snap();
  check(
    "break over + play: a new session on the picked to-do",
    o1.phase === "breakOver" &&
      o2.phase === "focus" &&
      o2.taskId === (await idOf(B)) &&
      o2.sessionId !== k2.sessionId &&
      o2.today.pomodoros === 3,
    { phase: [o1.phase, o2.phase], task: o2.taskTitle, pomodoros: o2.today.pomodoros },
  );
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
