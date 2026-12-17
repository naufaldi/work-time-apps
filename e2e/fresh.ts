/**
 * Real-flow check: Start fresh (NAU-353). Drives the built Tauri app (e2e-clock feature) through
 * tauri-driver: to-dos made yesterday roll over untouched, Start fresh archives only them, the
 * Scene notebook follows, Undo and Restore (from the Archive panel) bring them back, and the archive
 * survives a restart.
 * Usage: bun e2e/fresh.ts <app binary> <data dir> <screens dir> [before]
 * "before" runs the same steps against a build without Start fresh and stops after the
 * next-day screens, recording the missing offer as failures.
 */
import { Database } from "bun:sqlite";
import { mkdirSync, readdirSync, rmSync, statSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { Subprocess } from "bun";
import type { HistoryWeek, Snapshot } from "../src/lib/types";
import * as wd from "./webdriver";

const [app, dataDir, screensDir, mode] = process.argv.slice(2);
if (!app || !dataDir || !screensDir)
  throw new Error("usage: fresh.ts <app binary> <data dir> <screens dir> [before]");
const BEFORE = mode === "before";

const PORT = 4444;
const MIN = 60_000;
const OLD_OPEN = [
  "Draft the Q1 handover notes",
  "Review PR #214 feedback",
  "Write the weekly update",
];
const OLD_DONE = "Clear the inbox to zero";
const NEW = "Plan today’s standup";

let driver: Subprocess | null = null;
let s = { id: "", base: "" } as wd.Session;
let offsetMs = 0;
const results: { check: string; ok: boolean; detail?: string }[] = [];
const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));

function check(name: string, ok: boolean, detail?: unknown) {
  const d =
    detail === undefined ? undefined : typeof detail === "string" ? detail : JSON.stringify(detail);
  results.push({ check: name, ok, detail: d });
  console.log(`${ok ? "PASS" : "FAIL"} ${name}${d === undefined ? "" : ` — ${d}`}`);
}

/** Local wall time `days` from today at h:m, as epoch ms (TZ comes from the environment). */
function localAt(days: number, h: number, m: number): number {
  const d = new Date();
  d.setDate(d.getDate() + days);
  d.setHours(h, m, 0, 0);
  return d.getTime();
}

const localDay = (ms: number) => {
  const d = new Date(ms);
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
};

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
  await wd.setWindowSize(s, 1120, 760).catch(() => undefined);
  await sleep(400);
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

async function shot(name: string) {
  await sleep(450);
  writeFileSync(join(screensDir as string, `${name}.png`), await wd.screenshot(s));
}

async function addToday(title: string) {
  await wd.type(s, ".qa input", title);
  await wd.click(s, ".qa .add");
  await waitFor(`task ${title}`, async () => (await snap()).tasks.some((t) => t.title === title));
}

const texts = (css: string) =>
  wd.exec<string[]>(
    s,
    "return [...document.querySelectorAll(arguments[0])].map((e) => (e.textContent ?? '').trim());",
    [css],
  );

const todayOpen = () => texts('.today ul[aria-label="To-dos"] .row:not(.untitled) .rt-text');
const todayDone = () => texts('.today ul[aria-label="Done"] .rt-text');
const archivedRows = () => texts(".archive-panel .archive-row-title");
const archiveDays = () => texts(".archive-panel .archive-day h3");
const cardText = async () =>
  (await texts('.today [data-name="start-fresh"]'))[0]?.replace(/\s+/g, " ") ?? null;
const sorted = (v: string[]) => [...v].sort();
const same = (a: string[], b: string[]) => JSON.stringify(sorted(a)) === JSON.stringify(sorted(b));

const sceneSettled = () =>
  wd.exec<boolean>(
    s,
    `const el = document.querySelector(".scene");
     if (!el) return false;
     const cs = getComputedStyle(el);
     return cs.opacity === "1" && (cs.transform === "none" || cs.transform === "matrix(1, 0, 0, 1, 0, 0)");`,
  );

async function toScene() {
  await wd.click(s, '[data-slot="segmented-control-item"][data-name="scene"]');
  await waitFor("scene visible", () => visible(".scene:not([data-hidden])"));
  await waitFor("scene settled", sceneSettled);
  if (
    (await wd.exec<string | null>(
      s,
      "return document.querySelector('.scene-notebook-head')?.getAttribute('aria-expanded') ?? null;",
    )) !== "true"
  ) {
    await wd.click(s, ".scene-notebook-head");
  }
  await sleep(500);
}

async function toToday() {
  await wd.click(s, '[data-slot="segmented-control-item"][data-name="today"]');
  await waitFor("today visible", () => visible(".today:not([data-hidden])"));
  await sleep(300);
}

const archiveSettled = () =>
  wd.exec<boolean>(
    s,
    `const p = document.querySelector(".side-panel.archive-panel");
     if (!p) return false;
     const r = p.getBoundingClientRect();
     return Math.abs(r.right - innerWidth) < 1 && getComputedStyle(p).opacity === "1";`,
  );

async function openArchive() {
  await wd.click(s, ".archive-link");
  await waitFor("Archive panel", () => visible(".archive-panel .side-panel-body"));
  await waitFor("Archive panel settled", archiveSettled, 5000);
  await sleep(200);
}

async function closeArchive() {
  await wd.keys(s, wd.KEY.Escape);
  await waitFor(
    "Archive panel closed",
    async () => !(await wd.exec<boolean>(s, "return !!document.querySelector('.archive-panel');")),
    5000,
  );
}

const sceneState = async () => ({
  count: (await texts(".scene-notebook-count"))[0] ?? null,
  rows: await texts(".scene-notebook-row-title"),
});

function dbFile(): string {
  const found: string[] = [];
  const walk = (dir: string) => {
    for (const f of readdirSync(dir)) {
      const p = join(dir, f);
      if (statSync(p).isDirectory()) walk(p);
      else if (f === "work-time.db") found.push(p);
    }
  };
  walk(dataDir as string);
  if (found.length !== 1) throw new Error(`expected one database, found ${found.length}`);
  return found[0] as string;
}

try {
  rmSync(dataDir as string, { recursive: true, force: true });
  mkdirSync(dataDir as string, { recursive: true });
  mkdirSync(screensDir as string, { recursive: true });

  // Yesterday afternoon: plan four to-dos, finish one full Pomodoro and its break, check one off.
  const yesterday = localAt(-1, 14, 0);
  offsetMs = yesterday - Date.now();
  await launch();
  await addToday(OLD_OPEN[0] as string);
  await addToday(OLD_OPEN[1] as string);
  await addToday(OLD_OPEN[2] as string);
  await addToday(OLD_DONE);
  let y = await snap();
  const draftId = y.tasks.find((t) => t.title === OLD_OPEN[0])?.id as string;
  const doneId = y.tasks.find((t) => t.title === OLD_DONE)?.id as string;
  await invoke("task_set_done", { args: { taskId: doneId, done: true } });
  await invoke("start_focus", { args: { taskId: draftId } });
  await advance(25 * MIN + 2000);
  await invoke("start_break");
  await advance(5 * MIN + 2000);
  y = await snap();
  check(
    "yesterday: one Pomodoro on the draft and one to-do checked off",
    y.tasks.find((t) => t.id === draftId)?.pomodoros === 1 &&
      y.tasks.some((t) => t.id === doneId && t.doneAt !== null),
    y.tasks.map((t) => [t.title, t.pomodoros, t.doneAt !== null]),
  );
  const yDay = localDay(y.nowMs);
  await kill();

  // Next morning, after a restart.
  offsetMs = localAt(0, 9, 30) - Date.now();
  await launch();
  await sleep(2600);
  const morning = await snap();
  check(
    "rollover keeps every to-do from yesterday listed",
    same(await todayOpen(), OLD_OPEN) && same(await todayDone(), [OLD_DONE]),
    { open: await todayOpen(), done: await todayDone() },
  );
  const historyBefore = await invoke<HistoryWeek>("history_query", { args: { day: yDay } });
  await shot("today-next-day");
  await toScene();
  const sceneBefore = await sceneState();
  check(
    "Scene lists yesterday's three open to-dos",
    sceneBefore.count === "3 open" && same(sceneBefore.rows, OLD_OPEN),
    sceneBefore,
  );
  await shot("scene-next-day");
  await toToday();

  const card = await cardText();
  check(
    "Start fresh is offered with the count of to-dos from before today",
    !!card?.includes("4 to-dos from before today") && card.includes("3 open, 1 done"),
    card,
  );
  check(
    "nothing is archived on its own",
    ((morning as Partial<Snapshot>).archived ?? []).length === 0 && morning.tasks.length === 4,
    morning.tasks.length,
  );
  if (BEFORE) throw new Error("before mode: no Start fresh in this build");

  // Today's own work is not part of the offer.
  await addToday(NEW);
  await sleep(2600);
  check(
    "a to-do added today is not counted",
    ((await cardText()) ?? "").includes("4 to-dos from before today"),
    await cardText(),
  );

  // Start fresh, then Undo.
  await wd.click(s, '[data-name="start-fresh"] .ghost-btn');
  await waitFor("archived", async () => (await snap()).archived.length === 4);
  await waitFor("archived on screen", async () => (await todayOpen()).length === 1);
  check(
    "Start fresh leaves only today's to-do in Today",
    same(await todayOpen(), [NEW]) &&
      (await todayDone()).length === 0 &&
      (await cardText()) === null,
    { open: await todayOpen(), done: await todayDone() },
  );
  await waitFor("undo toast", () => visible(".toast-action"));
  const toast = (await texts(".toasts"))[0] ?? "";
  check(
    "the toast names how many were archived and offers Undo",
    toast.includes("Archived 4 to-dos"),
    toast,
  );
  await wd.click(s, ".toast-action");
  await waitFor("undone", async () => (await snap()).archived.length === 0);
  await waitFor("undone on screen", async () => (await todayOpen()).length === 4);
  check(
    "Undo brings all four back",
    same(await todayOpen(), [...OLD_OPEN, NEW]) && same(await todayDone(), [OLD_DONE]),
    await todayOpen(),
  );
  await sleep(2600);

  // Start fresh for real.
  await wd.click(s, '[data-name="start-fresh"] .ghost-btn');
  await waitFor("archived again", async () => (await snap()).archived.length === 4);
  await sleep(6500);
  const fresh = await snap();
  check(
    "today's to-do stays and the offer is gone",
    same(
      fresh.tasks.map((t) => t.title),
      [NEW],
    ) && fresh.olderTaskIds.length === 0,
    fresh.tasks.map((t) => t.title),
  );
  const archivedDraft = fresh.archived.find((t) => t.id === draftId);
  check(
    "the archived draft keeps its Pomodoro and minutes",
    archivedDraft?.pomodoros === 1 && archivedDraft.focusMs === 25 * MIN,
    archivedDraft,
  );
  const historyAfter = await invoke<HistoryWeek>("history_query", { args: { day: yDay } });
  check(
    "History for yesterday reads the same",
    JSON.stringify(historyAfter.selected) === JSON.stringify(historyBefore.selected),
    historyAfter.selected.entries.map((e) => e.taskTitle),
  );
  check(
    "Today shows a compact Archive link, not the archived rows",
    (await texts(".today .archive-link"))[0]?.replace(/\s+/g, " ").includes("Archive 4") === true &&
      (await texts(".today .archive-row-title")).length === 0,
    await texts(".today .archive-link"),
  );
  await shot("today-after-start-fresh");
  await openArchive();
  check(
    "the Archive panel lists the four under today's date",
    same(await archivedRows(), [...OLD_OPEN, OLD_DONE]) &&
      JSON.stringify(await archiveDays()) === JSON.stringify(["Today"]),
    { rows: await archivedRows(), days: await archiveDays() },
  );
  await shot("archive-panel");
  await closeArchive();
  await toScene();
  const sceneAfter = await sceneState();
  check(
    "Scene shows only today's open to-do",
    sceneAfter.count === "1 open" && same(sceneAfter.rows, [NEW]),
    sceneAfter,
  );
  await shot("scene-after-start-fresh");
  await toToday();
  await kill();

  // Restart: still archived, then restore one.
  await launch();
  const relaunched = await snap();
  check(
    "the archive survives a restart",
    relaunched.archived.length === 4 &&
      same(
        relaunched.tasks.map((t) => t.title),
        [NEW],
      ),
    relaunched.tasks.map((t) => t.title),
  );
  await openArchive();
  await wd.click(s, `.archive-row[data-task-id="${draftId}"] .restore`);
  await waitFor("restored", async () => (await snap()).tasks.some((t) => t.id === draftId));
  await sleep(500);
  check(
    "three stay archived",
    same(await archivedRows(), [OLD_OPEN[1] as string, OLD_OPEN[2] as string, OLD_DONE]),
    await archivedRows(),
  );
  await closeArchive();
  const draftRow = (await texts(`.today .row[data-task-id="${draftId}"] .rm`))[0] ?? "";
  check(
    "Restore brings the draft back with its effort",
    same(await todayOpen(), [NEW, OLD_OPEN[0] as string]) &&
      draftRow.includes("took 1 Pomodoro · 25m"),
    { open: await todayOpen(), row: draftRow },
  );
  check(
    "the restored draft is offered again as older",
    ((await cardText()) ?? "").includes("1 to-do from before today") &&
      ((await cardText()) ?? "").includes("Start fresh archives it."),
    await cardText(),
  );
  await sleep(2400);
  await shot("today-after-restore");
  await toScene();
  const sceneRestored = await sceneState();
  check(
    "Scene lists the restored draft again",
    sceneRestored.count === "2 open" && same(sceneRestored.rows, [NEW, OLD_OPEN[0] as string]),
    sceneRestored,
  );
  await toToday();
  await kill();

  const db = new Database(dbFile(), { readonly: true });
  const rows = db
    .query(
      "SELECT COUNT(*) AS n, SUM(deleted) AS gone, SUM(archived_at IS NOT NULL) AS archived FROM tasks",
    )
    .get() as { n: number; gone: number; archived: number };
  db.close();
  check(
    "no to-do was deleted; three rows carry an archive time",
    rows.n === 5 && rows.gone === 0 && rows.archived === 3,
    rows,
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
