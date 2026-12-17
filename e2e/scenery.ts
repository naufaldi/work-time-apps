/**
 * Real-flow check: switch Scene's scenery mid-session (NAU-386). Drives the built Tauri app
 * (e2e-clock feature) through tauri-driver.
 * Usage: bun e2e/scenery.ts <app binary> <data dir> <screens dir>
 * On a build without the picker the picker checks fail, and the same screens still come out
 * as the baseline. With RECORD=1 and an X display, ffmpeg records each crossfade.
 */
import { mkdirSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { Subprocess } from "bun";
import type { Snapshot } from "../src/lib/types";
import * as wd from "./webdriver";

const [app, dataDir, screensDir] = process.argv.slice(2);
if (!app || !dataDir || !screensDir)
  throw new Error("usage: scenery.ts <app binary> <data dir> <screens dir>");

const PORT = 4444;
const MIN = 60_000;
const SEC = 1000;
const TASK = "Write the weekly update";
const OTHER = "Clear the inbox to zero";
const DRAFT = "Call the dentist back";
const DESKTOP = [1280, 800] as const;
/** The main window's minimum size (tauri.conf.json); phone widths only exist in the preview. */
const NARROW = [760, 560] as const;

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

async function size([w, h]: readonly [number, number]) {
  await wd.setWindowSize(s, w, h);
  await sleep(600);
}

async function shot(name: string) {
  await sleep(450);
  writeFileSync(join(screensDir as string, `${name}.png`), await wd.screenshot(s));
}

/** Both window sizes of the same state, then back to desktop. */
async function pair(name: string) {
  await size(DESKTOP);
  await shot(`${name}-desktop`);
  await size(NARROW);
  await shot(`${name}-narrow`);
  await size(DESKTOP);
}

interface Box {
  x: number;
  y: number;
  w: number;
  h: number;
}
interface View {
  shown: string[];
  trigger: { label: string | null; box: Box } | null;
  popover: boolean;
  checked: string | null;
  options: string[];
  focused: string;
  sceneVisible: boolean;
  label: string | null;
  timer: string | null;
  notebookOpen: boolean;
  draft: string | null;
  boxes: Record<string, Box | null>;
}

const view = () =>
  wd.exec<View>(
    s,
    `return (() => {
      const box = (el) => { if (!el) return null; const r = el.getBoundingClientRect(); return { x: Math.round(r.x * 100) / 100, y: Math.round(r.y * 100) / 100, w: Math.round(r.width * 100) / 100, h: Math.round(r.height * 100) / 100 }; };
      const trig = document.querySelector(".scene .pick-trigger");
      const pop = document.querySelector(".pick-pop");
      const a = document.activeElement;
      return {
        shown: [...document.querySelectorAll(".scene .landscape[data-on]")].map((g) => g.dataset.scenery),
        trigger: trig ? { label: trig.getAttribute("aria-label"), box: box(trig) } : null,
        popover: !!pop && pop.checkVisibility(),
        checked: document.querySelector(".pick-card[data-checked]")?.dataset.name ?? null,
        options: [...document.querySelectorAll(".pick-card")].map((c) => c.textContent.trim()),
        focused: !a || a === document.body ? "body" : (a.className || a.tagName) + "|" + (a.getAttribute("aria-label") ?? a.textContent.trim()),
        sceneVisible: !!document.querySelector(".scene:not([data-hidden])"),
        label: document.querySelector(".scene .label .t")?.textContent ?? null,
        timer: document.querySelector(".scene .time")?.getAttribute("aria-label") ?? null,
        notebookOpen: !!document.querySelector(".scene-notebook.is-open"),
        draft: document.querySelector(".scene-notebook .slip input")?.value ?? null,
        boxes: {
          pill: box(document.querySelector(".scene .pill")),
          today: box([...document.querySelectorAll(".scene .acts .round")].pop()),
          time: box(document.querySelector(".scene .time .digits")),
          label: box(document.querySelector(".scene .label")),
          notebook: box(document.querySelector(".scene-notebook")),
          trigger: box(trig),
        },
      };
    })()`,
  );

const opacities = () =>
  wd.exec<Record<string, number>>(
    s,
    "return Object.fromEntries([...document.querySelectorAll('.scene .landscape')].map((g) => [g.dataset.scenery, Math.round(parseFloat(getComputedStyle(g).opacity) * 100) / 100]));",
  );

const same = (a: Record<string, Box | null>, b: Record<string, Box | null>, keys: string[]) =>
  keys.every((k) => JSON.stringify(a[k]) === JSON.stringify(b[k]));

const overlaps = (a: Box | null | undefined, b: Box | null | undefined) =>
  !!a && !!b && a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h;

function record(name: string): Subprocess | null {
  if (!process.env.RECORD || !process.env.DISPLAY) return null;
  return Bun.spawn(
    [
      "ffmpeg",
      "-loglevel",
      "error",
      "-y",
      "-f",
      "x11grab",
      "-framerate",
      "30",
      "-video_size",
      "1280x800",
      "-i",
      `${process.env.DISPLAY}+0,0`,
      "-t",
      "2.2",
      "-pix_fmt",
      "yuv420p",
      join(screensDir as string, `${name}.mp4`),
    ],
    { stdout: "ignore", stderr: "inherit" },
  );
}

const card = (name: string) => `.pick-card[data-name="${name}"]`;

/** Opens the picker by a real click, checks the open choices clear the task label and the
 * countdown digits, then closes it with Escape. */
async function panelClear(where: string) {
  await wd.click(s, ".scene .pick-trigger");
  await waitFor("picker open", async () => (await view()).popover, 3000);
  await sleep(300);
  const v = await view();
  const panel = await wd.exec<Box | null>(
    s,
    "const el = document.querySelector('.pick-pop'); if (!el) return null; const r = el.getBoundingClientRect(); return { x: r.x, y: r.y, w: r.width, h: r.height };",
  );
  check(
    `${where}: the open Scenery choices clear the task label and the countdown`,
    !!panel && !overlaps(panel, v.boxes.label) && !overlaps(panel, v.boxes.time),
    { panel, label: v.boxes.label, time: v.boxes.time },
  );
  await wd.keys(s, wd.KEY.Escape);
  await sleep(300);
}

/** Opens the picker with the mouse; false when this build has none. */
async function openPicker(): Promise<boolean> {
  try {
    await wd.click(s, ".scene .pick-trigger");
    await waitFor("picker open", async () => (await view()).popover, 3000);
    return true;
  } catch {
    return false;
  }
}

try {
  rmSync(dataDir as string, { recursive: true, force: true });
  mkdirSync(dataDir as string, { recursive: true });
  mkdirSync(screensDir as string, { recursive: true });
  await launch();
  await size(DESKTOP);
  for (const title of [TASK, OTHER]) {
    await wd.type(s, ".qa input", title);
    await wd.click(s, ".qa .add");
    await waitFor(`task ${title}`, async () => (await snap()).tasks.some((t) => t.title === title));
  }
  await sleep(2600);
  await wd.click(s, '[data-slot="segmented-control-item"][data-name="scene"]');
  await waitFor("scene visible", async () => (await view()).sceneVisible);

  const idle = await view();
  check(
    "a new profile shows the hills, and Scene has a named Scenery button",
    (await snap()).scenery === "hills" &&
      idle.shown.join() === "hills" &&
      idle.trigger?.label === "Scenery: Hills",
    { scenery: (await snap()).scenery, shown: idle.shown, trigger: idle.trigger?.label },
  );
  await pair("01-idle-hills");

  // Running focus on a to-do, notebook open with an unsent draft.
  const id = (await snap()).tasks.find((t) => t.title === TASK)?.id;
  await invoke("start_focus", { args: { taskId: id, category: null } });
  await advance(6 * MIN);
  await wd.click(s, ".scene-notebook-head");
  await waitFor("notebook open", async () => (await view()).notebookOpen);
  await wd.type(s, ".scene-notebook .slip input", DRAFT);
  await sleep(300);
  await pair("02-focus-hills");
  const f0 = await snap();
  const v0 = await view();

  const opened = await openPicker();
  const v1 = await view();
  check(
    "the Scenery button opens three named pictures with Hills chosen",
    opened && v1.options.join() === "Hills,Coast,Pines" && v1.checked === "hills",
    { opened, options: v1.options, checked: v1.checked },
  );

  // Pointer: Coast shows at once (the fade has started), the session stays exactly as it was.
  let coastFade: Record<string, number>[] = [];
  let shownAtOnce: string[] = [];
  const rec1 = record("crossfade-hills-to-coast");
  if (rec1) await sleep(500);
  try {
    await wd.click(s, card("coast"));
    shownAtOnce = (await view()).shown;
    const t0 = Date.now();
    while (Date.now() - t0 < 420) {
      coastFade.push({ t: Date.now() - t0, ...(await opacities()) });
      await sleep(30);
    }
  } catch {
    coastFade = [];
  }
  await rec1?.exited;
  await sleep(400);
  const f1 = await snap();
  const v2 = await view();
  check(
    "picking Coast draws it right away and saves it",
    shownAtOnce.join() === "coast" && f1.scenery === "coast" && v2.checked === "coast",
    { shownAtOnce, saved: f1.scenery, checked: v2.checked },
  );
  check(
    "the crossfade runs: Coast rises from 0 to 1 while Hills falls, within about 300 ms",
    coastFade.length > 3 &&
      coastFade.some((f) => (f.coast ?? 0) > 0.05 && (f.coast ?? 0) < 0.95) &&
      coastFade.at(-1)?.coast === 1 &&
      coastFade.at(-1)?.hills === 0,
    coastFade,
  );
  check(
    "switching mid-focus keeps the deadline, session, to-do and Pomodoro count",
    f1.phase === "focus" &&
      !f1.paused &&
      f1.deadlineMs === f0.deadlineMs &&
      f1.sessionId === f0.sessionId &&
      f1.taskId === id &&
      f1.today.pomodoros === f0.today.pomodoros &&
      JSON.stringify(f1.tasks) === JSON.stringify(f0.tasks),
    { deadline: [f0.deadlineMs, f1.deadlineMs], session: [f0.sessionId, f1.sessionId] },
  );
  check(
    "the task label, the open notebook and its unsent draft stay",
    v2.label === TASK && v2.notebookOpen && v2.draft === DRAFT && v2.popover,
    { label: v2.label, open: v2.notebookOpen, draft: v2.draft, popover: v2.popover },
  );
  check(
    "the timer, Pause, Today, Scenery button and notebook do not move",
    same(v0.boxes, v2.boxes, ["pill", "today", "time", "label", "notebook", "trigger"]),
    { before: v0.boxes, after: v2.boxes },
  );
  await shot("03-focus-coast-picker-desktop");

  // Keyboard: arrows move the choice and draw it on the same frame; Space never pauses.
  await sleep(200);
  let keyShown: string[] = [];
  let keyOpacity: Record<string, number> = {};
  try {
    await wd.exec(s, "document.querySelector(arguments[0]).focus();", [card("coast")]);
    await wd.keys(s, "\uE014");
    keyShown = (await view()).shown;
    keyOpacity = await opacities();
  } catch {}
  await sleep(500);
  const f2 = await snap();
  check(
    "ArrowRight picks Pines and draws it at once",
    keyShown.join() === "pines" && f2.scenery === "pines" && (await view()).checked === "pines",
    { keyShown, keyOpacity, saved: f2.scenery },
  );
  await wd.keys(s, wd.KEY.Space);
  await sleep(400);
  const f3 = await snap();
  check(
    "Space on a picked scenery does not pause the focus",
    f3.phase === "focus" && !f3.paused && f3.deadlineMs === f0.deadlineMs,
    { paused: f3.paused },
  );

  // Interrupting a fade: picking Coast then Hills mid-fade reverses smoothly, no jump.
  const flips: Record<string, number>[] = [];
  try {
    await wd.click(s, card("coast"));
    await sleep(90);
    flips.push({ t: 90, ...(await opacities()) });
    await wd.click(s, card("hills"));
    const t0 = Date.now();
    while (Date.now() - t0 < 420) {
      flips.push({ t: 90 + Date.now() - t0, ...(await opacities()) });
      await sleep(30);
    }
  } catch {}
  await sleep(300);
  const mid = flips[0]?.coast ?? 0;
  const next = flips[1]?.coast ?? 0;
  check(
    "a fade interrupted halfway turns back from where it was, without snapping",
    flips.length > 3 &&
      mid > 0 &&
      mid < 1 &&
      next > 0.3 &&
      (flips[1]?.hills ?? 1) < 0.5 &&
      flips.at(-1)?.hills === 1 &&
      flips.at(-1)?.coast === 0,
    flips,
  );

  // Escape closes only the picker; focus returns to its button; Scene stays.
  try {
    await wd.click(s, card("pines"));
  } catch {}
  await sleep(400);
  await wd.keys(s, wd.KEY.Escape);
  await sleep(400);
  const v3 = await view();
  const f4 = await snap();
  check(
    "Escape closes the picker, keeps Scene and returns focus to the Scenery button",
    !v3.popover && v3.sceneVisible && v3.focused.startsWith("pick-trigger"),
    { popover: v3.popover, scene: v3.sceneVisible, focused: v3.focused },
  );
  check(
    "after all the switching the session, draft and notebook are unchanged",
    f4.deadlineMs === f0.deadlineMs &&
      f4.sessionId === f0.sessionId &&
      f4.taskId === id &&
      v3.draft === DRAFT &&
      v3.notebookOpen &&
      v3.trigger?.label === "Scenery: Pines",
    { deadline: f4.deadlineMs, draft: v3.draft, trigger: v3.trigger?.label },
  );
  await pair("04-focus-pines");
  await panelClear("focus 1280×800");
  await size(NARROW);
  await panelClear("focus 760×560");
  await size(DESKTOP);

  // Paused, focus done and break: same controls and readable timer over every landscape.
  await wd.click(s, ".scene .pill");
  await sleep(400);
  await pair("05-paused-pines");
  await wd.click(s, ".scene .pill");
  await advance(19 * MIN + 3 * SEC);
  await invoke("set_scenery", { args: { scenery: "coast" } });
  await sleep(400);
  await pair("06-done-coast");
  await wd.click(s, ".scene .pill");
  await waitFor("break", async () => (await snap()).phase === "break");
  await invoke("set_scenery", { args: { scenery: "hills" } });
  await sleep(400);
  await pair("07-break-hills");
  await invoke("set_scenery", { args: { scenery: "pines" } });
  await sleep(400);
  await pair("08-break-pines");

  // The break's Water reminder is showing; the Scenery button stays visible and pressable.
  await waitFor("water reminder", async () =>
    wd.exec<boolean>(s, "return !!document.querySelector('.water-nudge')?.checkVisibility();"),
  );
  const onTop = await wd.exec<boolean>(
    s,
    "const t = document.querySelector('.scene .pick-trigger'); const r = t.getBoundingClientRect(); const hit = document.elementFromPoint(r.x + r.width / 2, r.y + r.height / 2); return !!hit && t.contains(hit);",
  );
  await wd.click(s, ".scene .pick-trigger");
  await waitFor("picker open", async () => (await view()).popover, 3000);
  await wd.click(s, card("coast"));
  await sleep(500);
  const nudgeStill = await wd.exec<boolean>(
    s,
    "return !!document.querySelector('.water-nudge')?.checkVisibility();",
  );
  check(
    "with the Water reminder up, the Scenery button is uncovered and a click picks Coast",
    onTop && (await snap()).scenery === "coast" && (await snap()).phase === "break" && nudgeStill,
    { onTop, saved: (await snap()).scenery, nudgeStill },
  );
  await shot("09-break-coast-picker-water-desktop");
  await wd.keys(s, wd.KEY.Escape);
  await sleep(300);
  await pair("09-break-coast");

  for (const [w, h] of [DESKTOP, NARROW, [1120, 760] as const, [760, 900] as const]) {
    await size([w, h]);
    const v = await view();
    check(
      `${w}×${h}: the Scenery button clears the task label, timer and buttons`,
      !!v.trigger &&
        !overlaps(v.boxes.trigger, v.boxes.label) &&
        !overlaps(v.boxes.trigger, v.boxes.time) &&
        !overlaps(v.boxes.trigger, v.boxes.pill),
      v.boxes,
    );
    await panelClear(`break ${w}×${h}`);
  }
  await size(DESKTOP);

  // The choice survives a restart.
  await kill();
  await launch();
  await size(DESKTOP);
  await wd.click(s, '[data-slot="segmented-control-item"][data-name="scene"]');
  await waitFor("scene visible", async () => (await view()).sceneVisible);
  const v4 = await view();
  check(
    "after relaunch Scene still draws Coast",
    (await snap()).scenery === "coast" &&
      v4.shown.join() === "coast" &&
      v4.trigger?.label === "Scenery: Coast",
    { saved: (await snap()).scenery, shown: v4.shown, trigger: v4.trigger?.label },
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
