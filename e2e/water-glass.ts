/**
 * Real-flow check for the Water tab (NAU-363): Glass amounts, servings, corrections, targets and
 * Rhythm reminders, on the built Tauri app (e2e-clock feature) through tauri-driver.
 * Usage: bun e2e/water-glass.ts <app binary> <data dir> <screens dir> <baseline app binary>
 * The baseline binary (main before amounts) first writes a count-only profile: two drinks with
 * no amount, break reminders off, 90 min and a 6-drink target. The app under test then opens
 * that same profile, so the upgrade is the real migration, not a fixture. With "before" as a
 * fifth argument, only the baseline screens are taken.
 */
import { mkdirSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { Subprocess } from "bun";
import type { HistoryWeek, Snapshot } from "../src/lib/types";
import * as wd from "./webdriver";

const [app, dataDir, screensDir, baseline, mode] = process.argv.slice(2);
if (!app || !dataDir || !screensDir || !baseline)
  throw new Error("usage: water-glass.ts <app> <data dir> <screens dir> <baseline app> [before]");
const BEFORE_ONLY = mode === "before";
rmSync(dataDir, { recursive: true, force: true });
mkdirSync(dataDir, { recursive: true });
mkdirSync(screensDir, { recursive: true });

const PORT = 4444;
const MIN = 60_000;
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

/** Local wall time today at h:m (TZ from the environment). */
function localAt(h: number, m: number): number {
  const d = new Date();
  d.setHours(h, m, 0, 0);
  return d.getTime();
}
const localDay = (ms: number) => {
  const d = new Date(ms);
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
};

// Start at 08:20 local today, before the work hours the flow sets.
let offsetMs = localAt(8, 20) - Date.now();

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

async function launch(binary: string, width = 1120, height = 760) {
  driver = Bun.spawn(["tauri-driver", "--port", String(PORT)], {
    env: {
      ...process.env,
      WORK_TIME_DATA_DIR: dataDir,
      WORK_TIME_E2E_CLOCK_OFFSET_MS: String(Math.round(offsetMs)),
    },
    stdout: "ignore",
    stderr: "ignore",
  });
  for (let i = 0; i < 50; i++) {
    try {
      s = await wd.connect(`http://127.0.0.1:${PORT}`, binary);
      break;
    } catch {
      await sleep(200);
    }
  }
  await wd.setWindowSize(s, width, height).catch(() => undefined);
  await waitFor("app rendered", async () => (await wd.findAll(s, ".sent")).length > 0, 15000);
}

async function kill() {
  await wd.close(s);
  driver?.kill();
  await driver?.exited;
  driver = null;
  await sleep(600);
}

const invoke = <T>(cmd: string, args?: unknown) =>
  wd.execAsync<T>(
    s,
    "const done = arguments[arguments.length - 1]; window.__TAURI_INTERNALS__.invoke(arguments[0], arguments[1]).then(done, (e) => done({ error: e }));",
    [cmd, args ?? {}],
  );
const snap = () => invoke<Snapshot>("get_snapshot");

async function advance(ms: number) {
  offsetMs += ms;
  await invoke("e2e_advance_clock", { ms });
  await sleep(400);
}

async function shot(name: string, phase: "before" | "after") {
  // Transient toasts would cover the controls in a still; they are checked by the flow itself.
  await wd.exec(s, "document.querySelector('.toasts')?.style.setProperty('visibility', 'hidden')");
  await wd.execAsync(
    s,
    "const done = arguments[arguments.length - 1]; document.fonts.ready.then(() => done(true));",
  );
  await waitFor("fonts", () => wd.exec<boolean>(s, "return document.fonts.status === 'loaded'"));
  await sleep(1500);
  writeFileSync(
    join(screensDir as string, `${name}__window__${phase}.png`),
    await wd.screenshot(s),
  );
  await wd.exec(s, "document.querySelector('.toasts')?.style.removeProperty('visibility')");
}

const visible = (css: string) =>
  wd.exec<boolean>(
    s,
    "const el = document.querySelector(arguments[0]); return !!el && el.checkVisibility();",
    [css],
  );
const textOf = (css: string) =>
  wd.exec<string>(s, "return document.querySelector(arguments[0])?.textContent ?? ''", [css]);
const focusedIs = (css: string) =>
  wd.exec<boolean>(s, "return document.activeElement === document.querySelector(arguments[0])", [
    css,
  ]);
async function clickText(css: string, text: string) {
  const ok = await wd.exec<boolean>(
    s,
    "const el = [...document.querySelectorAll(arguments[0])].find((e) => e.checkVisibility() && e.textContent.includes(arguments[1])); if (!el) return false; el.scrollIntoView({block: 'center'}); el.click(); return true;",
    [css, text],
  );
  if (!ok) throw new Error(`nothing to click: ${css} "${text}"`);
}
/** Presses Undo on the toast that says `text`, never on an older one still leaving. */
async function toastAction(text = "") {
  await waitFor("toast action", async () => {
    return wd.exec<boolean>(
      s,
      "return [...document.querySelectorAll('.toasts li[data-slot=\"toast\"]')].some((t) => !t.hasAttribute('data-ending-style') && t.textContent.includes(arguments[0]) && t.querySelector('.toast-action'));",
      [text],
    );
  });
  await wd.exec(
    s,
    "[...document.querySelectorAll('.toasts li[data-slot=\"toast\"]')].find((t) => !t.hasAttribute('data-ending-style') && t.textContent.includes(arguments[0]))?.querySelector('.toast-action')?.click()",
    [text],
  );
}

/** Header and window overlaps: no two header controls intersect and nothing scrolls sideways. */
const layoutProblems = () =>
  wd.exec<string[]>(
    s,
    `const out = [];
     const kids = [...document.querySelector('.bar').children].filter((e) => e.checkVisibility() && !e.classList.contains('sp'));
     const r = kids.map((e) => [e.className || e.tagName, e.getBoundingClientRect()]);
     for (let i = 0; i < r.length; i++) for (let j = i + 1; j < r.length; j++) {
       const [a, ra] = r[i], [b, rb] = r[j];
       if (ra.width && rb.width && ra.left < rb.right - 0.5 && rb.left < ra.right - 0.5 && ra.top < rb.bottom && rb.top < ra.bottom) out.push('overlap ' + a + ' / ' + b);
     }
     const bar = document.querySelector('.bar').getBoundingClientRect();
     for (const [n, x] of r) if (x.right > bar.right + 0.5 || x.left < bar.left - 0.5) out.push('outside header ' + n);
     const chip = document.querySelector('.water-log-one');
     if (chip && chip.scrollWidth > chip.clientWidth + 1) out.push('water chip clipped');
     for (const el of document.querySelectorAll('.bar .seg [data-slot="segmented-control-item"], .bar .daycount')) {
       if (el.checkVisibility() && el.getBoundingClientRect().height > 40) out.push('wraps: ' + el.textContent.trim());
     }
     const page = document.querySelector('.water-view');
     if (page && page.checkVisibility() && page.scrollWidth > page.clientWidth + 1) out.push('water tab scrolls sideways');
     for (const el of document.querySelectorAll('.water-view .wcard')) {
       if (el.checkVisibility() && el.scrollWidth > el.clientWidth + 1) out.push('card overflows: ' + (el.querySelector('h2')?.textContent ?? el.className));
     }
     return out;`,
  );

try {
  // 1. The baseline app writes a count-only profile and shows its header and dropdown.
  await launch(baseline);
  await invoke("water_settings", {
    args: { enabled: false, intervalMin: 90, target: 6, timedMin: null },
  });
  await invoke("water_log", { args: { kind: "drank", nudgeId: null } });
  await advance(5 * MIN);
  await invoke("water_log", { args: { kind: "drank", nudgeId: null } });
  let st = await snap();
  check(
    "baseline profile: 2 count-only drinks, opt-out and target",
    st.water.drinksToday === 2 && !st.water.enabled && st.water.target === 6,
    st.water,
  );
  await shot("today", "before");
  await wd.click(s, ".water-trigger");
  await waitFor("dropdown", () => visible('[data-slot="popover-content"].panel'));
  await shot("water-settings", "before");
  await wd.keys(s, wd.KEY.Escape);
  await wd.setWindowSize(s, 760, 760);
  await sleep(500);
  await shot("today-narrow", "before");
  await kill();
  if (BEFORE_ONLY) throw new Error("before-only run finished");

  // 2. The app under test opens the same profile: the real upgrade.
  await launch(app);
  st = await snap();
  const w0 = st.water;
  check(
    "upgrade keeps both older drinks, their unknown amounts, the opt-out, 90 min and the 6-drink target",
    w0.drinksToday === 2 &&
      w0.unknownToday === 2 &&
      w0.mlToday === 0 &&
      w0.drinks.every((d) => d.ml === null) &&
      !w0.enabled &&
      w0.intervalMin === 90 &&
      w0.target === 6 &&
      w0.timedMin === null,
    w0,
  );
  check("header chip still reads 2/6", (await textOf(".water-count")).trim() === "2/6");
  await shot("today", "after");

  // 3. One click on the header drop logs the usual serving; Undo takes it back.
  await wd.click(s, ".water-log-one");
  await waitFor("header drink", async () => (await snap()).water.drinksToday === 3);
  st = await snap();
  check(
    "one click logs Glass 250 ml",
    st.water.mlToday === 250 && st.water.drinks[0]?.name === "Glass",
    st.water.drinks[0],
  );
  check("logging never touches the timer", st.phase === "idle");
  await toastAction();
  await waitFor("undone", async () => (await snap()).water.drinksToday === 2);
  check("Undo removes just that drink", (await snap()).water.unknownToday === 2);

  // 4. The arrow opens the Water tab; Escape goes back to Today.
  await wd.exec(s, "document.querySelector('.water-open').focus()");
  await wd.keys(s, wd.KEY.Enter);
  await waitFor("water tab", () => visible(".water-view:not([data-hidden])"));
  check(
    "the header arrow opens the Water tab from the keyboard without logging",
    (await snap()).water.drinksToday === 2,
  );
  check(
    "the tab leads with ml and says the older drinks have no amount",
    (await textOf(".water-big")).trim() === "0 ml" &&
      (await textOf(".water-unknown")).includes("2 drinks have no amount recorded"),
    await textOf(".water-hero"),
  );
  await shot("water-tab-upgraded", "after");
  await wd.keys(s, wd.KEY.Escape);
  await waitFor("today", () => visible(".today:not([data-hidden])"));
  check("Escape returns to Today", true);
  await wd.click(s, '[data-slot="segmented-control-item"][data-name="water"]');
  await waitFor("water tab", () => visible(".water-view:not([data-hidden])"));
  check("the Water segment opens the tab too", true);

  // 5. Amounts: arrow keys on the slider, a preset, then Log.
  await wd.exec(s, "document.querySelector('.amount-thumb input').focus()");
  await wd.keys(s, "\uE014", "\uE014", "\uE014");
  await waitFor(
    "slider moved",
    async () => (await textOf(".water-amount-val")).trim() === "280 ml",
  );
  check("ArrowRight on the slider steps 10 ml", true);
  await clickText(".btn.preset", "Mug");
  await waitFor("preset", async () => (await textOf(".water-amount-val")).trim() === "350 ml");
  await clickText(".water-pill", "Log 350 ml");
  await waitFor("mug", async () => (await snap()).water.drinksToday === 3);
  st = await snap();
  check(
    "Log logs the Mug serving at 350 ml",
    st.water.drinks[0]?.ml === 350 && st.water.drinks[0]?.name === "Mug",
    st.water.drinks[0],
  );
  await advance(2 * MIN);

  // 6. A custom amount becomes the header's serving.
  for (let i = 0; i < 5; i++) await wd.click(s, '.water-amount .water-step[aria-label="More"]');
  await waitFor("400", async () => (await textOf(".water-amount-val")).trim() === "400 ml");
  await clickText(".water-view .link", "Use this amount instead");
  await waitFor("default 400", async () => {
    const w = (await snap()).water;
    return w.servings.find((x) => x.id === w.defaultServingId)?.ml === 400;
  });
  await wd.click(s, ".water-log-one");
  await waitFor("header 400", async () => (await snap()).water.drinksToday === 4);
  st = await snap();
  check(
    "the header now logs 400 ml",
    st.water.drinks[0]?.ml === 400 && st.water.mlToday === 750,
    st.water,
  );
  await advance(2 * MIN);

  // 6b. Two servings with the same amount: the picked one is what logs (Tea, not Glass).
  st = await snap();
  await invoke("water_servings", {
    args: {
      servings: [...st.water.servings, { id: "tea", name: "Tea", ml: 250 }],
      defaultId: st.water.defaultServingId,
    },
  });
  await waitFor("tea preset", async () => (await wd.findAll(s, ".btn.preset")).length === 5);
  await clickText(".btn.preset", "Tea");
  await waitFor("tea picked", async () => (await textOf(".water-amount-val")).trim() === "250 ml");
  const current = await wd.exec<string[]>(
    s,
    "return [...document.querySelectorAll('.btn.preset[data-current]')].map((e) => e.textContent.trim())",
  );
  check(
    "only the picked Tea preset shows as selected",
    current.length === 1 && current[0]?.startsWith("Tea") === true,
    current,
  );
  await clickText(".water-pill", "Log 250 ml");
  await waitFor("tea logged", async () => (await snap()).water.drinksToday === 5);
  check(
    "Log records Tea, not Glass",
    (await snap()).water.drinks[0]?.name === "Tea",
    (await snap()).water.drinks[0],
  );
  await wd.click(s, ".water-log-one");
  await waitFor("tea in toast", async () => (await textOf(".toasts")).includes("400 ml serving"));
  // Undo the header drink and the Tea so the later counts stay as before.
  await toastAction("400 ml serving");
  await waitFor("header undone", async () => (await snap()).water.drinksToday === 5);
  const tea = (await snap()).water.drinks.find((d) => d.name === "Tea");
  await wd.exec(s, "document.querySelector(arguments[0]).click()", [
    `.water-drinks button[aria-label^="Remove Tea"]`,
  ]);
  await waitFor("tea removed", async () => (await snap()).water.drinksToday === 4);
  check(
    "the Tea row removes by its own id",
    !(await snap()).water.drinks.some((d) => d.id === tea?.id),
  );
  await advance(MIN);

  // 7. Remove an older drink (the Mug), then Undo.
  const mug = st.water.drinks.find((d) => d.ml === 350);
  await wd.exec(s, "document.querySelector(arguments[0]).click()", [
    `.water-drinks button[aria-label^="Remove Mug"]`,
  ]);
  await waitFor("removed", async () => (await snap()).water.drinksToday === 3);
  check("removing the Mug corrects the total", (await snap()).water.mlToday === 400);
  await toastAction("Mug at");
  await waitFor("restored", async () => (await snap()).water.drinksToday === 4);
  st = await snap();
  const back = st.water.drinks.find((d) => d.ml === 350);
  check(
    "Undo brings the Mug back at its time",
    back?.at === mug?.at && st.water.mlToday === 750,
    back,
  );

  // 8. An amount target.
  await clickText('[data-slot="segmented-control-item"]', "Amount");
  await waitFor("ml target", async () => (await snap()).water.targetMl === 2000);
  check("Amount target 2000 ml replaces the drinks target", (await snap()).water.target === null);
  check(
    "the header shows progress in litres",
    (await textOf(".water-count")).trim() === "0.8/2 L",
    await textOf(".water-count"),
  );
  check("progress shows on the tab", await visible(".water-view .bar-progress"));

  // 9. Rhythm: On the clock every 60 min, only 09:00–18:00.
  await clickText('.modes [data-slot="segmented-control-item"]', "On the clock");
  await waitFor("clock mode", async () => {
    const w = (await snap()).water;
    return !w.enabled && w.timedMin === 60;
  });
  await wd.exec(s, "document.querySelector('.water-view [data-slot=\"switch\"]').click()");
  await waitFor("hours", async () => (await snap()).water.hoursFrom === 540);
  st = await snap();
  check("work hours start as 09:00–18:00", st.water.hoursTo === 1080, st.water);
  // Type 10 into the From hour with the keyboard: work starts at 10:00.
  await wd.exec(
    s,
    "document.querySelector('.water-hours .time-field [data-slot=\"time-input-segment\"]').focus()",
  );
  await wd.keys(s, "1", "0");
  await waitFor("hours 10:00", async () => (await snap()).water.hoursFrom === 600);
  st = await snap();
  const due = st.water.nextReminderAt ?? 0;
  const nextText = await textOf(".water-view .water-next");
  check(
    "the next clock reminder moves to 10:00, when work hours begin",
    due === localAt(10, 0) && nextText.includes("Next reminder at 10:00"),
    { nextText, due: new Date(due).toString() },
  );
  await shot("water-tab", "after");
  await wd.exec(s, "document.querySelector('.water-view').scrollTo(0, 99999)");
  await sleep(300);
  await shot("water-tab-settings", "after");
  await wd.exec(s, "document.querySelector('.water-view').scrollTo(0, 0)");

  // 10. Reminder timing with the test clock: the 60 min passes before work, but nothing fires
  // until 10:00, then exactly one card.
  await advance(localAt(9, 45) - (Date.now() + offsetMs));
  check(
    "no reminder outside work hours even though 60 min passed",
    (await snap()).water.nudge === null,
  );
  await advance(localAt(10, 1) - (Date.now() + offsetMs));
  st = await snap();
  check(
    "the clock reminder fires once work hours start",
    st.water.nudge?.timed === true,
    st.water.nudge,
  );
  check("the timer stays idle", st.phase === "idle");
  await waitFor("card", () => visible(".water-nudge"));
  await wd.click(s, ".water-nudge .btn.solid");
  await waitFor("drank", async () => (await snap()).water.nudge === null);
  st = await snap();
  check(
    "Drank logs the header serving (400 ml)",
    st.water.drinks[0]?.ml === 400 && st.water.drinksToday === 5,
    st.water.drinks[0],
  );
  const t = st.water.nextReminderAt ?? 0;
  check(
    "the next reminder restarts 60 min after the drink",
    Math.abs(t - (st.water.drinks[0]?.at ?? 0) - 60 * MIN) < 1000,
    { t, at: st.water.drinks[0]?.at },
  );

  // 11. Restart: everything reads back from disk.
  const beforeRestart = (await snap()).water;
  await kill();
  await launch(app);
  const w1 = (await snap()).water;
  check(
    "after restart: drinks, amounts, servings, header serving, target, mode and hours are kept",
    w1.drinksToday === beforeRestart.drinksToday &&
      w1.mlToday === beforeRestart.mlToday &&
      w1.unknownToday === 2 &&
      w1.defaultServingId === beforeRestart.defaultServingId &&
      w1.servings.length === beforeRestart.servings.length &&
      w1.targetMl === 2000 &&
      !w1.enabled &&
      w1.timedMin === 60 &&
      w1.hoursFrom === 600,
    { w1, beforeRestart },
  );

  // 12. History counts the day's drinks, older ones included.
  const h = await invoke<HistoryWeek>("history_query", {
    args: { day: localDay(Date.now() + offsetMs) },
  });
  check("History counts today's 5 drinks", h.selected.drinksLogged === 5, h.selected.drinksLogged);

  // 12b. History open on today follows a drink logged from the header.
  await wd.click(s, '[data-slot="segmented-control-item"][data-name="history"]');
  await waitFor("history", () => visible(".history:not([data-hidden])"));
  const histWater = () => textOf('.hist-summary [data-metric="water"] dd');
  await waitFor("history water 5", async () => (await histWater()).trim() === "5");
  await wd.click(s, ".water-log-one");
  await waitFor(
    "history follows the header drink",
    async () => (await histWater()).trim() === "6",
  ).then(
    () => check("History on today updates after a header drink", true),
    async () => check("History on today updates after a header drink", false, await histWater()),
  );

  // 13. Narrow desktop: no overlaps in the header or the tab.
  await wd.click(s, '[data-slot="segmented-control-item"][data-name="water"]');
  await waitFor("water tab", () => visible(".water-view:not([data-hidden])"));
  check(
    "no layout problems at 1120",
    (await layoutProblems()).length === 0,
    await layoutProblems(),
  );
  await wd.setWindowSize(s, 760, 760);
  await sleep(600);
  const narrow = await layoutProblems();
  check("no overlap or sideways scroll at 760", narrow.length === 0, narrow);
  await shot("water-tab-narrow", "after");
  await wd.click(s, '[data-slot="segmented-control-item"][data-name="today"]');
  await waitFor("today", () => visible(".today:not([data-hidden])"));
  await sleep(300);
  check(
    "Today header has no overlap at 760",
    (await layoutProblems()).length === 0,
    await layoutProblems(),
  );
  await shot("today-narrow", "after");
  check("focus is on a real element after switching", !(await focusedIs("body")));
  // A busy day: eight Pomodoros and a running focus still leave Sign in on screen at 760.
  for (let i = 0; i < 8; i++) {
    await invoke("start_focus", { args: { taskId: null, category: null } });
    await advance(25 * MIN + 2000);
    await invoke("start_break");
    await advance(5 * MIN + 2000);
  }
  await invoke("start_focus", { args: { taskId: null, category: null } });
  await advance(MIN);
  st = await snap();
  check(
    "eight Pomodoros today and a focus running",
    st.today.pomodoros === 8 && st.phase === "focus",
    st.today,
  );
  const busy = await layoutProblems();
  check("busy day: no header overlap at 760", busy.length === 0, busy);
  await shot("today-busy-narrow", "after");
} catch (e) {
  if (!(BEFORE_ONLY && String(e).includes("before-only")))
    check("flow ran to the end", false, String(e));
} finally {
  await kill().catch(() => undefined);
  writeFileSync(join(screensDir as string, "results.json"), JSON.stringify(results, null, 2));
  const failed = results.filter((x) => !x.ok).length;
  console.log(`\n${results.length - failed}/${results.length} checks passed`);
  process.exit(failed ? 1 : 0);
}
