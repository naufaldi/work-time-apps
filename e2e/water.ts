/**
 * Real-flow check for water logging, Undo, break and timed reminders (NAU-337), on the built
 * Tauri app (e2e-clock feature) through tauri-driver.
 * Usage: bun e2e/water.ts <app binary> <data dir> <screens dir> [before]
 * "before" drives the same pre-timed steps on the baseline binary (main c5a6d14) and skips
 * the new checks and after-only screens.
 */
import { mkdirSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { Subprocess } from "bun";
import type { Snapshot } from "../src/lib/types";
import * as wd from "./webdriver";

const [app, dataDir, screensDir, mode] = process.argv.slice(2);
if (!app || !dataDir || !screensDir)
  throw new Error("usage: water.ts <app> <data dir> <screens dir> [before]");
const before = mode === "before";
const phase = before ? "before" : "after";
rmSync(dataDir, { recursive: true, force: true });
mkdirSync(dataDir, { recursive: true });
mkdirSync(screensDir, { recursive: true });

const SEC = 1_000;
const MIN = 60_000;
const PORT = 4444;
let offsetMs = 0;
let driver: Subprocess | null = null;
let s = { id: "", base: "" } as wd.Session;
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
  for (let i = 0; i < 50; i++) {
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
  await wd.close(s);
  driver?.kill();
  await driver?.exited;
  driver = null;
  await sleep(500);
}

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

/** Screens shared with the before run carry the phase; after-only screens carry after. */
async function shot(name: string, shared = false) {
  if (before && !shared) return;
  await wd.execAsync(
    s,
    "const done = arguments[arguments.length - 1]; document.fonts.ready.then(() => done(true));",
  );
  await waitFor("fonts", () => wd.exec<boolean>(s, "return document.fonts.status === 'loaded'"));
  await sleep(700);
  const file = shared ? `${name}__window__${phase}.png` : `${name}__window__after.png`;
  writeFileSync(join(screensDir as string, file), await wd.screenshot(s));
}

const visible = (css: string) =>
  wd.exec<boolean>(
    s,
    "const el = document.querySelector(arguments[0]); return !!el && el.checkVisibility();",
    [css],
  );

async function clickElement(id: string) {
  const res = await fetch(`${s.base}/session/${s.id}/element/${id}/click`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: "{}",
  });
  if (!res.ok) throw new Error(`click failed: ${res.status}`);
}

// Water settings live in the Water tab (NAU-363); the header arrow opens it, Escape leaves it.
const PANEL = ".water-view:not([data-hidden])";

async function openWater() {
  await waitFor("water tab", async () => {
    if (!(await visible(PANEL))) await wd.click(s, ".water-open").catch(() => undefined);
    await sleep(300);
    return visible(PANEL);
  });
}

async function closePanel() {
  await waitFor("water tab closed", async () => {
    if (await visible(PANEL)) await wd.keys(s, wd.KEY.Escape);
    await sleep(300);
    return !(await visible(PANEL));
  });
}

async function chooseMode(label: string) {
  const ok = await wd.exec<boolean>(
    s,
    'const el = [...document.querySelectorAll(\'.water-view .modes [data-slot="segmented-control-item"], .water-view [data-slot="segmented-control-item"]\')].find((e) => e.textContent.startsWith(arguments[0])); if (!el) return false; el.click(); return true;',
    [label],
  );
  if (!ok) throw new Error(`no option ${label}`);
}

async function chooseOption(label: string, prefix: string) {
  await wd.click(s, `${PANEL} [aria-label="${label}"]`);
  const index = () =>
    wd.exec<number>(
      s,
      "return [...document.querySelectorAll('[data-slot=\"select-item\"]')].findIndex((e) => e.checkVisibility() && e.textContent.startsWith(arguments[0]));",
      [prefix],
    );
  await waitFor(`${label} list`, async () => (await index()) >= 0);
  const items = await wd.findAll(s, '[data-slot="select-item"]');
  const found = await index();
  if (found < 0) throw new Error(`no option ${prefix}`);
  await clickElement(items[found] as string);
}

async function startBreakFromToday() {
  await wd.click(s, '[data-slot="segmented-control-item"][data-name="today"]');
  await waitFor("today", () => visible(".today:not([data-hidden])"));
  await wd.click(s, '.cycle-card[data-name="outside-cycle"] .go');
  await waitFor("break", async () => (await snap()).phase === "break");
}

async function skipExtraSheet() {
  await waitFor("sheet", () => visible('[data-slot="dialog-content"]'));
  await wd.click(s, '[data-slot="dialog-content"] .btn.quiet');
  await waitFor("sheet closed", async () => !(await visible('[data-slot="dialog-content"]')));
}

try {
  await launch();
  await wd.type(s, ".qa input", "Write the onboarding spec");
  await wd.click(s, ".qa .add");
  await waitFor("task", async () => (await snap()).tasks.length === 1);
  await shot("today-idle", true);

  if (!before) {
    await wd.exec(s, "document.querySelector('.water-open').focus()");
    await wd.keys(s, wd.KEY.Enter);
    await waitFor("settings via keyboard", () => visible(PANEL));
    check(
      "the header arrow opens the Water tab from the keyboard without logging",
      (await snap()).water.drinksToday === 0,
    );
    await wd.keys(s, wd.KEY.Escape);
    await waitFor("settings closed", async () => !(await visible(PANEL)));
    const focusBack = await wd.exec<boolean>(
      s,
      "return document.activeElement === document.querySelector('.water-open')",
    );
    check("Escape returns to Today with focus still on the header arrow", focusBack);
  }

  const task = (await snap()).tasks[0]?.id as string;
  await wd.click(s, `li.row[data-task-id="${task}"] .play`);
  await waitFor("scene", () => visible(".scene:not([data-hidden])"));
  await wd.keys(s, "t");
  await waitFor("today", () => visible(".today:not([data-hidden])"));
  await advance(10 * MIN);
  let st = await snap();
  const deadline = st.deadlineMs;
  const subBefore = await wd.text(s, ".sub");

  if (!before) {
    check(
      "no drinks and no target to start with",
      st.water.drinksToday === 0 && st.water.target === null,
    );
    check(
      "timed reminders are off by default",
      st.water.timedMin === null && st.water.nextReminderAt === null,
    );
  }
  // Both runs open Water mid-focus; after adds the split chevron and timed controls.
  await openWater();
  if (!before) {
    check("opening Water settings does not log a drink", (await snap()).water.drinksToday === 0);
    const idlePanel = await wd.text(s, PANEL);
    check(
      "the Water tab offers reminders at breaks only by default",
      idlePanel.includes("At breaks, no more than every") &&
        !idlePanel.includes("On the clock, every"),
      idlePanel,
    );
  }
  await shot("water-panel-idle", true);
  const headerLeft = () =>
    wd.exec<number>(
      s,
      "return document.querySelector('.water-log-one').getBoundingClientRect().left",
    );
  const emptyLeft = before ? 0 : await headerLeft();
  await wd.click(s, ".water-pill");
  await waitFor("drink logged", async () => (await snap()).water.drinksToday === 1);
  st = await snap();
  if (!before) {
    await waitFor("first drink Undo", () => visible(".toast-action"));
    check(
      "first drink keeps the header target still",
      Math.abs((await headerLeft()) - emptyLeft) <= 1,
    );
    check(
      "Log remains tappable and Undo fits a single touch target",
      await wd.exec<boolean>(
        s,
        `const log = document.querySelector('.water-pill');
         const box = log.getBoundingClientRect();
         const undo = document.querySelector('.toast-action');
         const range = document.createRange();
         range.selectNodeContents(undo);
         return log.contains(document.elementFromPoint(box.left + box.width / 2, box.bottom - 8))
           && undo.getBoundingClientRect().height >= 44 && range.getClientRects().length === 1;`,
      ),
    );
    check(
      "logging a drink mid-focus keeps the phase, task and deadline",
      st.phase === "focus" && st.taskId === task && st.deadlineMs === deadline && !st.paused,
      `${st.phase} ${st.deadlineMs} vs ${deadline}`,
    );
    check("a drink mid-focus opens no nudge", st.water.nudge === null);
  }
  await shot("water-panel-focus", true);
  await closePanel();
  if (!before) {
    const subAfter = await wd.text(s, ".sub");
    check(
      "Today's end time reads the same after logging",
      subAfter.split(" · ")[0] === subBefore.split(" · ")[0],
      `${subBefore.split(" · ")[0]} / ${subAfter.split(" · ")[0]}`,
    );

    // Split header: one click logs a drink, count feedback and Undo; settings stay closed.
    await wd.click(s, ".water-log-one");
    await waitFor("one-click drink", async () => (await snap()).water.drinksToday === 2);
    await waitFor("undo toast", () => visible(".toast-action"));
    st = await snap();
    check(
      "one click logs a drink from the header without opening settings",
      st.water.drinksToday === 2 &&
        (await wd.text(s, ".water-count")).trim() === "500 ml · 2" &&
        !(await visible(PANEL)),
    );
    check(
      "one-click logging leaves the focus and deadline alone",
      st.phase === "focus" && st.taskId === task && st.deadlineMs === deadline && !st.paused,
    );
    // The tab's own drink toast can still be leaving; wait for the header drink's toast.
    await waitFor("header toast", async () =>
      (await wd.text(s, ".toasts")).includes("2 drinks today"),
    ).catch(() => undefined);
    const loggedToast = await wd.text(s, ".toasts");
    check(
      "the toast gives count feedback and Undo",
      loggedToast.includes("Glass · 250 ml logged") &&
        loggedToast.includes("2 drinks today") &&
        loggedToast.includes("Undo"),
      loggedToast,
    );
    await shot("one-click-logged");
    await wd.click(s, ".toast-action");
    await waitFor("drink undone", async () => (await snap()).water.drinksToday === 1);
    await waitFor("undone toast", async () =>
      (await wd.text(s, ".toasts")).includes("Drink undone"),
    );
    st = await snap();
    const undoneCount = (await wd.text(s, ".water-count")).trim();
    check(
      "Undo returns the count and leaves the focus alone",
      undoneCount === "250 ml · 1" &&
        st.phase === "focus" &&
        st.taskId === task &&
        st.deadlineMs === deadline,
      `count=${undoneCount}`,
    );
    await shot("one-click-undone");
  }
  await shot("today-focus", true);

  // 0:00, then Start break at about 26 min: the drink 16 min ago means no nudge yet.
  await advance(16 * MIN);
  await waitFor("focus over", async () => (await snap()).phase === "focusOver");
  await startBreakFromToday();
  await skipExtraSheet();
  if (!before) {
    st = await snap();
    check("a drink within the interval means no nudge at this break", st.water.nudge === null);
    check("no water card on screen", !(await visible(".water-nudge")));
  }
  await advance(5 * MIN + 1000);
  await waitFor("break over", async () => (await snap()).phase === "breakOver");

  // Next focus, then a late Start break more than 60 min after the drink: one nudge.
  await wd.click(s, ".just button");
  await waitFor("focus", async () => (await snap()).phase === "focus");
  await advance(25 * MIN + 1000);
  await waitFor("focus over", async () => (await snap()).phase === "focusOver");
  await advance(15 * MIN);
  await startBreakFromToday();
  st = await snap();
  const breakEnd = st.breakDeadlineMs;
  if (!before) {
    check(
      "one nudge appears at break start",
      st.water.nudge !== null && st.water.nudge.timed === false,
    );
  }
  await shot("break-nudge-under-sheet", true);
  await skipExtraSheet();
  if (!before) {
    await waitFor("nudge card", () => visible(".water-nudge"));
  }
  await shot("break-nudge-today", true);
  await wd.click(s, '[data-slot="segmented-control-item"][data-name="scene"]');
  await waitFor("scene", () => visible(".scene:not([data-hidden])"));
  await shot("scene-break", true);

  // Both runs take the same steps from here; the before run skips checks.
  const nudgeId = (await snap()).water.nudge?.id as string;
  await wd.click(s, ".water-nudge .btn.solid");
  await waitFor("answered", async () => (await snap()).water.nudge === null);
  // Replay the same card answer over IPC, as a double click or a stale event would.
  await wd.execAsync(
    s,
    "const done = arguments[arguments.length - 1]; window.__TAURI_INTERNALS__.invoke('water_log', { args: { kind: 'drank', nudgeId: arguments[0] } }).then(done, (e) => done({ error: e }));",
    [nudgeId],
  );
  if (!before) {
    st = await snap();
    check(
      "Drank logs one drink and closes the card",
      st.water.drinksToday === 2,
      st.water.drinksToday,
    );
    check(
      "answering keeps the break running to the same end",
      st.phase === "break" && st.breakDeadlineMs === breakEnd,
    );
    await waitFor("card gone", async () => !(await visible(".water-nudge")));
  }
  await shot("scene-break-answered", true);

  // A card left unanswered goes when its break ends: on Today and on Scene.
  await advance(5 * MIN + 1000);
  await waitFor("break over", async () => (await snap()).phase === "breakOver");
  await wd.click(s, '[data-slot="segmented-control-item"][data-name="today"]');
  await waitFor("today", () => visible(".today:not([data-hidden])"));
  await wd.click(s, ".just button");
  await waitFor("focus", async () => (await snap()).phase === "focus");
  await advance(25 * MIN + 1000);
  await waitFor("focus over", async () => (await snap()).phase === "focusOver");
  // More than 60 minutes after the last drink, so this break raises its own card.
  await advance(35 * MIN);
  await startBreakFromToday();
  await skipExtraSheet();
  if (!before) {
    check("a later break raises a new card on Today", await visible(".water-nudge"));
  }
  await shot("break-nudge-unanswered-today", true);
  await wd.click(s, '[data-slot="segmented-control-item"][data-name="scene"]');
  await waitFor("scene", () => visible(".scene:not([data-hidden])"));
  if (!before) {
    check("the unanswered card shows on Scene during the break", await visible(".water-nudge"));
  }
  await advance(5 * MIN + 1000);
  await waitFor("break over", async () => (await snap()).phase === "breakOver");
  if (!before) {
    check(
      "no card on Scene once that break is over",
      !(await visible(".water-nudge")) && (await snap()).water.nudge === null,
    );
  }
  await shot("scene-break-over-no-card", true);
  await wd.click(s, '[data-slot="segmented-control-item"][data-name="today"]');
  await waitFor("today", () => visible(".today:not([data-hidden])"));
  if (!before) {
    check("no card on Today once that break is over", !(await visible(".water-nudge")));
  }

  if (!before) {
    // Missed nudges never come back: more breaks inside the interval stay quiet.
    await advance(5 * MIN + 1000);
    await wd.click(s, '[data-slot="segmented-control-item"][data-name="today"]');
    await wd.click(s, ".just button");
    await advance(25 * MIN + 1000);
    await waitFor("focus over", async () => (await snap()).phase === "focusOver");
    await startBreakFromToday();
    check(
      "the next break within the interval brings no nudge",
      (await snap()).water.nudge === null,
    );
    await skipExtraSheet().catch(() => undefined);
  }

  // Settings: turn break reminders off and set a personal target; the panel is compared
  // before/after here, while persistence and timed reminders run after only.
  await openWater();
  if (!before) {
    check(
      "opening Water settings from the chevron does not log",
      (await snap()).water.drinksToday === 2,
    );
  }
  await chooseMode("Off");
  await waitFor("reminders off", async () => !(await snap()).water.enabled);
  await chooseMode("Drinks");
  await waitFor("target 6", async () => (await snap()).water.target === 6);
  await sleep(400);
  await shot("water-settings", true);
  const settingsText = await wd.text(s, PANEL);
  check(
    "the panel shows the person's own target and caveats, no reference figure",
    settingsText.includes("2 of 6 drinks · your target") &&
      settingsText.includes("clinician") &&
      !/\d\.\d ?L|litre|liter/i.test(settingsText),
  );
  if (!before) {
    await closePanel();
    await kill();
    await launch();
    st = await snap();
    check(
      "settings and drinks survive a relaunch",
      !st.water.enabled &&
        st.water.target === 6 &&
        st.water.drinksToday === 2 &&
        st.water.timedMin === null,
      JSON.stringify(st.water),
    );
    await shot("today-with-target");

    // Timed reminders: optional, independent of the Pomodoro and of break reminders.
    await advance(5 * MIN + 1000);
    await waitFor("break over", async () => (await snap()).phase === "breakOver");
    await openWater();
    await chooseMode("On the clock");
    await waitFor("clock on", async () => (await snap()).water.timedMin === 60);
    await chooseOption("On the clock, every", "Every 30 min");
    await waitFor("timed on", async () => (await snap()).water.timedMin === 30);
    await sleep(300);
    st = await snap();
    const timedNext = st.water.nextReminderAt;
    check(
      "timed reminders turn on while break reminders stay off",
      st.water.timedMin === 30 &&
        !st.water.enabled &&
        timedNext !== null &&
        timedNext > st.nowMs + 29 * MIN &&
        timedNext <= st.nowMs + 30 * MIN,
      JSON.stringify({ water: st.water, nowMs: st.nowMs }),
    );
    const timedText = await wd.text(s, PANEL);
    check(
      "the Water tab shows the next reminder",
      timedText.includes("Every 30 min") && timedText.includes("in 30 min"),
      timedText,
    );
    await shot("water-timed-settings");
    await closePanel();
    await advance(10 * MIN);
    check("no timed reminder before its interval", (await snap()).water.nudge === null);

    await wd.click(s, ".just button");
    await waitFor("focus for timed reminder", async () => (await snap()).phase === "focus");
    const timedDeadline = (await snap()).deadlineMs;
    await advance(20 * MIN + 5 * SEC);
    st = await snap();
    check(
      "the timed reminder fires mid-focus while break reminders are off",
      st.phase === "focus" &&
        st.deadlineMs === timedDeadline &&
        st.water.enabled === false &&
        st.water.nudge !== null &&
        st.water.nudge.timed === true,
      JSON.stringify({ phase: st.phase, nudge: st.water.nudge, enabled: st.water.enabled }),
    );
    await waitFor("timed card", () => visible(".water-nudge"));
    check(
      "the timed card says it is for now",
      (await wd.text(s, ".water-nudge")).includes("A drink now, if you feel like it."),
    );
    await shot("timed-nudge-focus");
    await wd.click(s, ".water-nudge .btn.solid");
    await waitFor("timed card answered", async () => (await snap()).water.nudge === null);
    st = await snap();
    const afterTimedNext = st.water.nextReminderAt;
    check(
      "Drank on the timed card logs one drink and keeps the focus running",
      st.phase === "focus" &&
        st.deadlineMs === timedDeadline &&
        st.water.drinksToday === 3 &&
        afterTimedNext !== null &&
        afterTimedNext > st.nowMs + 29 * MIN &&
        afterTimedNext <= st.nowMs + 30 * MIN,
      JSON.stringify({
        drinks: st.water.drinksToday,
        next: afterTimedNext,
        now: st.nowMs,
      }),
    );
  }
} catch (e) {
  let detail = "";
  try {
    const st = await snap();
    detail = JSON.stringify({
      phase: st.phase,
      now: st.nowMs,
      deadline: st.deadlineMs,
      remaining: st.remainingMs,
      gapStart: st.gapStartMs,
      away: st.awayMs,
      water: st.water,
    });
  } catch {}
  check("flow completed", false, `${e instanceof Error ? e.message : e} ${detail}`);
  try {
    await sleep(300);
    writeFileSync(join(screensDir as string, `zz-failure-${phase}.png`), await wd.screenshot(s));
  } catch {}
} finally {
  await kill().catch(() => undefined);
  writeFileSync(
    join(screensDir as string, `results-${phase}.json`),
    JSON.stringify(results, null, 2),
  );
  const failed = results.filter((x) => !x.ok).length;
  console.log(`\n${results.length - failed}/${results.length} checks passed`);
  process.exit(failed === 0 ? 0 : 1);
}
