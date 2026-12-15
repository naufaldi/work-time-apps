/**
 * Real-flow check for water reminders and drink logging (NAU-29), on the built Tauri app
 * (e2e-clock feature) through tauri-driver.
 * Usage: bun e2e/water.ts <app binary> <data dir> <screens dir> [before]
 * "before" drives the same steps on a build without water and only takes the shared screens.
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

/** Screens shared with the before run carry the phase; water-only screens are after-only. */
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

const PANEL = '[data-slot="popover-content"].panel';

async function openWater() {
  await waitFor("water panel", async () => {
    if (!(await visible(PANEL))) await wd.click(s, ".water-trigger").catch(() => undefined);
    await sleep(300);
    return visible(PANEL);
  });
}

async function closePanel() {
  await waitFor("panel closed", async () => {
    if (await visible(PANEL)) await wd.keys(s, wd.KEY.Escape);
    await sleep(300);
    return !(await visible(PANEL));
  });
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
  }
  // Both runs log one drink from the panel mid-focus; the before run only skips the checks.
  await openWater();
  if (!before) {
    check(
      "with no target the panel shows only what was logged",
      (await wd.text(s, PANEL)).includes("No drinks logged today"),
    );
  }
  await wd.click(s, ".water-log");
  await waitFor("drink logged", async () => (await snap()).water.drinksToday === 1);
  if (!before) {
    await shot("water-panel-focus");
    st = await snap();
    check(
      "logging a drink mid-focus keeps the phase, task and deadline",
      st.phase === "focus" && st.taskId === task && st.deadlineMs === deadline && !st.paused,
      `${st.phase} ${st.deadlineMs} vs ${deadline}`,
    );
    check("a drink mid-focus opens no nudge", st.water.nudge === null);
  }
  await closePanel();
  if (!before) {
    const subAfter = await wd.text(s, ".sub");
    check(
      "Today's end time reads the same after logging",
      subAfter.split(" · ")[0] === subBefore.split(" · ")[0],
      `${subBefore.split(" · ")[0]} / ${subAfter.split(" · ")[0]}`,
    );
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
    check("one nudge appears at break start", st.water.nudge !== null);
    await shot("break-nudge-under-sheet");
  }
  await skipExtraSheet();
  if (!before) {
    await waitFor("nudge card", () => visible(".water-nudge"));
    await shot("break-nudge-today");
  }
  await wd.click(s, '[data-slot="segmented-control-item"][data-name="scene"]');
  await waitFor("scene", () => visible(".scene:not([data-hidden])"));
  await shot("scene-break", true);

  // Both runs take the same steps from here; the before run only skips the checks.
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
    await shot("scene-break-answered");
  }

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

    // Settings: turn reminders off and set a personal target; both persist.
    await openWater();
    await wd.click(s, `${PANEL} [data-slot="switch"]`);
    await waitFor("reminders off", async () => !(await snap()).water.enabled);
    await wd.click(s, `${PANEL} [aria-label="Your target"]`);
    const sixIndex = () =>
      wd.exec<number>(
        s,
        "return [...document.querySelectorAll('[data-slot=\"select-item\"]')].findIndex((e) => e.checkVisibility() && e.textContent.startsWith('6 drinks'))",
      );
    await waitFor("target list", async () => (await sixIndex()) >= 0);
    const items = await wd.findAll(s, '[data-slot="select-item"]');
    await clickElement(items[await sixIndex()] as string);
    await waitFor("target 6", async () => (await snap()).water.target === 6);
    await sleep(400);
    await shot("water-settings");
    check(
      "the panel shows the person's own target and caveats, no reference figure",
      await (async () => {
        const t = await wd.text(s, PANEL);
        return (
          t.includes("2 of 6 · your target") &&
          t.includes("clinician") &&
          !/\d\.\d ?L|litre|liter/i.test(t)
        );
      })(),
    );
    await closePanel();
    await kill();
    await launch();
    st = await snap();
    check(
      "settings and drinks survive a relaunch",
      !st.water.enabled && st.water.target === 6 && st.water.drinksToday === 2,
      JSON.stringify(st.water),
    );
    await shot("today-with-target");
  }
} catch (e) {
  check("flow completed", false, e instanceof Error ? e.message : e);
  try {
    await sleep(300);
    writeFileSync(join(screensDir, `zz-failure-${phase}.png`), await wd.screenshot(s));
  } catch {}
} finally {
  await kill().catch(() => undefined);
  writeFileSync(join(screensDir, `results-${phase}.json`), JSON.stringify(results, null, 2));
  const failed = results.filter((x) => !x.ok).length;
  console.log(`\n${results.length - failed}/${results.length} checks passed`);
  process.exit(failed === 0 ? 0 : 1);
}
