/**
 * Real-flow check for History edits (US-110, US-120, P15): drives the built Tauri app
 * (e2e-clock feature) through tauri-driver with the clock placed on Monday 14 December 2026.
 * Usage: TZ=Asia/Jakarta bun e2e/history-edit.ts <app binary> <data dir> <screens dir> [--before] [--long]
 * --before records the same data on a build without the edit controls and captures only the
 * screens that exist on both builds.
 * --long runs the long-string step instead of the edit flows: a 120-character to-do title and a
 * 40-character category, the longest the engine accepts.
 */
import { mkdirSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { Subprocess } from "bun";
import type { AuthView, DayHistory, HistoryWeek, Snapshot, SyncView } from "../src/lib/types";
import { createHandler } from "../sync-service/server";
import { SyncStore } from "../sync-service/store";
import { clerkVerifier } from "../sync-service/verify";
import { startFakeClerk } from "./fake-clerk";
import * as wd from "./webdriver";

const args = process.argv.slice(2);
const before = args.includes("--before");
const long = args.includes("--long");
const [app, dataDir, screensDir] = args.filter((a) => a !== "--before" && a !== "--long");
if (!app || !dataDir || !screensDir)
  throw new Error("usage: history-edit.ts <app> <data dir> <screens dir> [--before]");
rmSync(dataDir, { recursive: true, force: true });
mkdirSync(dataDir, { recursive: true });
mkdirSync(screensDir, { recursive: true });

const MIN = 60_000;
const PORT = 4444;
const SYNC_PORT = 4559;
const DAY = "2026-12-14";
/** Local wall time on 2026-12-14 in the process time zone. */
const at = (h: number, m: number, sec = 0) => new Date(2026, 11, 14, h, m, sec).getTime();
let offsetMs = 0;
let extraEnv: Record<string, string> = {};
let driver: Subprocess | null = null;
let s = { id: "", base: "" } as wd.Session;
const results: { check: string; ok: boolean; detail?: string }[] = [];
const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));

/** Clicks by selector; a failure names the selector that could not be clicked. */
async function click(css: string) {
  try {
    await wd.click(s, css);
  } catch (e) {
    throw new Error(`click ${css}: ${e instanceof Error ? e.message : e}`);
  }
}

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

async function launchAt(target: number) {
  offsetMs = target - 20_000 - Date.now();
  driver = Bun.spawn(["tauri-driver", "--port", String(PORT)], {
    env: {
      ...process.env,
      WORK_TIME_DATA_DIR: dataDir,
      WORK_TIME_E2E_CLOCK_OFFSET_MS: String(offsetMs),
      ...extraEnv,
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
  await advanceTo(target);
}

async function kill() {
  await wd.close(s);
  driver?.kill();
  await driver?.exited;
  driver = null;
  await sleep(500);
}

const invoke = <T>(cmd: string, body?: unknown) =>
  wd.execAsync<T>(
    s,
    "const done = arguments[arguments.length - 1]; window.__TAURI_INTERNALS__.invoke(arguments[0], arguments[1]).then(done, (e) => done({ error: e }));",
    [cmd, body ?? {}],
  );
const snap = () => invoke<Snapshot>("get_snapshot");
const authState = () => invoke<AuthView>("auth_state");
const syncState = () => invoke<SyncView>("sync_state");
const historyFor = (day: string) => invoke<HistoryWeek>("history_query", { args: { day } });

async function advance(ms: number) {
  if (ms <= 0) return;
  await invoke("e2e_advance_clock", { ms });
  await sleep(300);
}

async function advanceTo(target: number) {
  await advance(target - (await snap()).nowMs);
}

async function shot(name: string) {
  await sleep(700);
  writeFileSync(join(screensDir as string, `${name}.png`), await wd.screenshot(s));
}

const visible = (css: string) =>
  wd.exec<boolean>(
    s,
    "const el = document.querySelector(arguments[0]); return !!el && el.checkVisibility();",
    [css],
  );
const textOf = (css: string) =>
  wd.exec<string>(
    s,
    "const el = document.querySelector(arguments[0]); return el ? el.textContent : '';",
    [css],
  );
const count = (css: string) =>
  wd.exec<number>(s, "return document.querySelectorAll(arguments[0]).length", [css]);
const attr = (css: string, name: string) =>
  wd.exec<string | null>(
    s,
    "const el = document.querySelector(arguments[0]); return el ? el.getAttribute(arguments[1]) : null",
    [css, name],
  );
const inputValue = (css: string) =>
  wd.exec<string>(s, "const el = document.querySelector(arguments[0]); return el ? el.value : ''", [
    css,
  ]);
const activeLabel = () =>
  wd.exec<string>(
    s,
    "const el = document.activeElement; return el ? el.getAttribute('aria-label') ?? el.tagName : ''",
  );

/** Marks the one dialog card that is on screen, so selectors can be scoped to it. */
const markCard = () =>
  wd.exec<boolean>(
    s,
    `const cards = [...document.querySelectorAll('.card')];
     for (const c of cards) c.removeAttribute('data-live');
     const live = cards.find((c) => c.checkVisibility());
     if (!live) return false;
     live.setAttribute('data-live', '1');
     return true;`,
  );
const cardOpen = async () => (await markCard()) === true;
const cardGone = async () => (await markCard()) === false;

async function taskId(title: string) {
  const t = (await snap()).tasks.find((x) => x.title === title);
  if (!t) throw new Error(`no task ${title}`);
  return t.id;
}

async function showToday() {
  await click('[data-name="today"]');
  await waitFor("today visible", () => visible(".today:not([data-hidden])"));
}

async function showHistory() {
  await click('[data-name="history"]');
  await waitFor("history visible", () => visible(".history:not([data-hidden])"));
  await waitFor("history loaded", async () => (await count(".hist-grid")) === 1);
}

async function showScene() {
  await click('[data-name="scene"]');
  await waitFor("scene visible", () => visible(".scene:not([data-hidden])"));
}

async function addTask(title: string) {
  await fill(".qa input", title);
  await click(".qa .add");
  await waitFor(
    `task ${title}`,
    async () => (await snap()).tasks.some((t) => t.title === title),
    15_000,
  );
}

const focusEntry = '.tl-entry[data-kind="focus"]';
const editButton = `${focusEntry} .tl-edit`;

/** Opens a UI SDK Select by its label and picks the item that starts with `text`. */
async function pickChoice(label: string, text: string) {
  await markCard();
  await click(`[data-live="1"] [aria-label="${label}"]`);
  await waitFor("choices open", async () => (await count('[data-slot="select-item"]')) > 0);
  const found = await wd.exec<boolean>(
    s,
    `const items = [...document.querySelectorAll('[data-slot="select-item"]')];
     for (const i of items) i.removeAttribute('data-pick');
     const el = items.find((i) => (i.textContent ?? '').trim().startsWith(arguments[0]));
     if (!el) return false;
     el.setAttribute('data-pick', '1');
     return true;`,
    [text],
  );
  if (!found) throw new Error(`no choice ${text}`);
  await click('[data-pick="1"]');
  await sleep(400);
}

/**
 * Waits, briefly, until nothing on the page is still transitioning. WebKitGTK loses the caret
 * after an insertion made while an ancestor is animating, and the next characters then land at
 * the start of the field. A person is not typing yet while a sheet is still sliding in.
 */
async function settle(ms = 1500) {
  const end = Date.now() + ms;
  while (Date.now() < end) {
    const running = await wd.exec<number>(
      s,
      "return document.getAnimations().filter((a) => a.playState === 'running').length",
    );
    if (running === 0) return;
    await sleep(100);
  }
}

/** Empties the field with the keyboard and types `value`, one real key press per character. */
async function fill(sel: string, value: string) {
  // A person clicks the field, empties it with the keyboard and types. Every selection change
  // comes from a real input event: focusing or setting the value from script leaves WebKit's
  // editor selection behind, and the next keystroke then replaces the whole field. WebKit's
  // element send-keys also reorders and drops characters, so each character is its own key press.
  await settle();
  await click(sel);
  await wd.keys(s, "\uE010");
  for (let i = 0, n = (await inputValue(sel)).length; i < n; i++) {
    await wd.keys(s, "\uE003");
    await sleep(25);
  }
  const emptied = await inputValue(sel);
  if (emptied !== "") throw new Error(`${sel} could not be emptied: ${JSON.stringify(emptied)}`);
  for (const ch of value) {
    await wd.keys(s, ch);
    await sleep(30);
  }
  const got = await inputValue(sel);
  if (got !== value) {
    const state = await wd.exec<string>(
      s,
      `const el = document.querySelector(arguments[0]);
       return JSON.stringify({
         value: el.value,
         selection: [el.selectionStart, el.selectionEnd],
         focused: document.activeElement === el,
         matches: document.querySelectorAll(arguments[0]).length,
       });`,
      [sel],
    );
    throw new Error(
      `${sel} holds ${JSON.stringify(got)}, typed ${JSON.stringify(value)}: ${state}`,
    );
  }
}

/** Fills a field of the one dialog card that is on screen. */
async function setField(css: string, value: string) {
  await markCard();
  await fill(`[data-live="1"] ${css}`, value);
}

async function saveIn(row: "category" | "minutes") {
  await markCard();
  const marked = await wd.exec<boolean>(
    s,
    `const forms = [...document.querySelectorAll('[data-live="1"] form.edit-row')];
     for (const b of document.querySelectorAll('[data-save]')) b.removeAttribute('data-save');
     const btn = forms[arguments[0]]?.querySelector('button[type="submit"]');
     if (!btn) return false;
     btn.setAttribute('data-save', '1');
     return true;`,
    [row === "category" ? 0 : 1],
  );
  if (!marked) throw new Error(`no ${row} form`);
  await click('[data-save="1"]');
  await sleep(500);
}

const taskOf = async (id: string) => (await snap()).tasks.find((t) => t.id === id);

try {
  // --- The data every screen below shares: two to-dos, one untitled 25-minute focus, a
  // 7-minute Outside cycle, Start break, and the break run out.
  await launchAt(at(9, 0));
  await showToday();
  await addTask("Write spec");
  await addTask("Fix login bug");
  const spec = await taskId("Write spec");
  const bug = await taskId("Fix login bug");
  await click(".just button");
  await waitFor("focus", async () => (await snap()).phase === "focus");
  await advance(25 * MIN + 2_000);
  await waitFor("focus over", async () => (await snap()).phase === "focusOver");
  await advance(7 * MIN);
  await showToday();
  await click(".cycle-card .go");
  await waitFor("break", async () => (await snap()).phase === "break");
  await waitFor("extra focus sheet", cardOpen);
  await markCard();
  await click('[data-live="1"] .btn.quiet');
  await waitFor("sheet skipped", cardGone);
  // The break's "Water?" nudge stays until it is answered; skip it so it never covers a control.
  await waitFor("water nudge", async () => (await count(".water-nudge")) === 1);
  await click(".water-nudge .btn.quiet");
  await waitFor("nudge answered", async () => (await count(".water-nudge")) === 0);
  await advance(5 * MIN + 1_000);
  await waitFor("break over", async () => (await snap()).phase === "breakOver");
  const day0 = await snap();
  check(
    "before any edit: 25 focus minutes, 1 Pomodoro, both to-dos untouched",
    day0.today.focusMs === 25 * MIN &&
      day0.today.pomodoros === 1 &&
      (await taskOf(spec))?.pomodoros === 0 &&
      (await taskOf(bug))?.pomodoros === 0,
    JSON.stringify(day0.today),
  );
  await shot("today-before-link");

  await showHistory();
  check(
    "History shows the focus and the break once",
    (await count(".tl-entry")) === 2 &&
      (await count(focusEntry)) === 1 &&
      (await count('.tl-entry[data-kind="break"]')) === 1,
    await count(".tl-entry"),
  );
  await shot("history-read");

  if (long) {
    // --- Long strings (plan §4): a 120-character to-do title and a 40-character category.
    const LONG_TITLE =
      "Write the quarterly planning document for the whole product team, then review every section with design and engineering.";
    const LONG_CATEGORY = "Writing the quarterly planning documents";
    check(
      "the long strings are the longest the engine accepts",
      LONG_TITLE.length === 120 && LONG_CATEGORY.length === 40,
      `${LONG_TITLE.length} and ${LONG_CATEGORY.length} characters`,
    );
    await showToday();
    await addTask(LONG_TITLE);
    await click(`[aria-label="Start focus on ${LONG_TITLE}"]`);
    await waitFor("focus", async () => (await snap()).phase === "focus");
    await advance(25 * MIN + 2_000);
    await waitFor("focus over", async () => (await snap()).phase === "focusOver");
    await advance(7 * MIN);
    await showToday();
    await click(".cycle-card .go");
    await waitFor("break", async () => (await snap()).phase === "break");
    await waitFor("extra focus sheet", cardOpen);
    await markCard();
    await click('[data-live="1"] .btn.quiet');
    await waitFor("sheet skipped", cardGone);
    // A second break inside the water interval brings no nudge; answer one if it shows anyway.
    await sleep(800);
    if ((await count(".water-nudge")) > 0) {
      await click(".water-nudge .btn.quiet");
      await waitFor("nudge answered", async () => (await count(".water-nudge")) === 0);
    }
    await advance(5 * MIN + 1_000);
    await waitFor("break over", async () => (await snap()).phase === "breakOver");
    await showHistory();
    const longRow = '.tl-entry[data-long="1"]';
    const markLong = () =>
      wd.exec<boolean>(
        s,
        `const el = [...document.querySelectorAll('.tl-entry')].find(
           (x) => x.querySelector('.tl-title')?.textContent === arguments[0]);
         if (!el) return false;
         el.setAttribute('data-long', '1');
         return true;`,
        [LONG_TITLE],
      );
    const rowFits = () =>
      wd.exec<{
        right: number;
        editRight: number | null;
        window: number;
        overflow: boolean;
        clipped: boolean;
        ellipsis: string;
      }>(
        s,
        `const el = document.querySelector(arguments[0]);
         const title = el.querySelector('.tl-title');
         const edit = el.querySelector('.tl-edit');
         return {
           right: Math.round(el.getBoundingClientRect().right),
           editRight: edit ? Math.round(edit.getBoundingClientRect().right) : null,
           window: window.innerWidth,
           overflow: document.documentElement.scrollWidth > window.innerWidth,
           clipped: title.scrollWidth > title.clientWidth,
           ellipsis: getComputedStyle(title).textOverflow,
         };`,
        [longRow],
      );
    const chipFits = (sel: string) =>
      wd.exec<{
        right: number;
        window: number;
        overflow: boolean;
        clipped: boolean;
        ellipsis: string;
      }>(
        s,
        `const el = document.querySelector(arguments[0]);
         return {
           right: Math.round(el.closest('.chip, .cat-chip').getBoundingClientRect().right),
           window: window.innerWidth,
           overflow: document.documentElement.scrollWidth > window.innerWidth,
           clipped: el.scrollWidth > el.clientWidth,
           ellipsis: getComputedStyle(el).textOverflow,
         };`,
        [sel],
      );
    await waitFor("long row", async () => (await markLong()) === true);
    await shot("long-title-row");
    const row = await rowFits();
    check(
      "a 120-character to-do title stays inside the timeline row",
      !row.overflow &&
        row.right <= row.window &&
        (row.editRight ?? 0) <= row.window &&
        row.clipped &&
        row.ellipsis === "ellipsis",
      JSON.stringify(row),
    );

    if (!before) {
      await click(`${longRow} .tl-edit`);
      await waitFor("edit sheet", cardOpen);
      await shot("long-title-sheet");
      const sheetFits = () =>
        wd.exec<{
          cardRight: number;
          cardBottom: number;
          worst: number;
          window: number;
          windowHeight: number;
          overflow: boolean;
          labelHeight: number;
          todo: string;
          category: string;
        }>(
          s,
          `const card = document.querySelector('[data-live="1"]');
           const box = card.getBoundingClientRect();
           const controls = [...card.querySelectorAll(
             '[aria-label="To-do"], #edit-category, [aria-label="Extra focus minutes"], .btn, .ghost-btn')];
           return {
             cardRight: Math.round(box.right),
             cardBottom: Math.round(box.bottom),
             worst: Math.max(...controls.map((c) => Math.round(c.getBoundingClientRect().right))),
             window: window.innerWidth,
             windowHeight: window.innerHeight,
             overflow: document.documentElement.scrollWidth > window.innerWidth,
             labelHeight: Math.round(card.querySelector('.setting > span').getBoundingClientRect().height),
             todo: card.querySelector('[aria-label="To-do"]').textContent ?? '',
             category: card.querySelector('#edit-category').value,
           };`,
        );
      const sheet = await sheetFits();
      check(
        "the sheet holds the 120-character title with every control inside the card",
        sheet.todo === LONG_TITLE &&
          !sheet.overflow &&
          sheet.worst <= sheet.cardRight &&
          sheet.cardRight <= sheet.window &&
          sheet.cardBottom <= sheet.windowHeight &&
          sheet.labelHeight <= 24,
        JSON.stringify(sheet),
      );
      await setField("#edit-category", LONG_CATEGORY);
      await saveIn("category");
      await waitFor("long category", async () => {
        await markLong();
        return (await textOf(`${longRow} .chip-text`)) === LONG_CATEGORY;
      });
      await markCard();
      await shot("long-category-sheet");
      const sheet2 = await sheetFits();
      check(
        "the sheet holds the 40-character category with every control inside the card",
        sheet2.category === LONG_CATEGORY &&
          !sheet2.overflow &&
          sheet2.worst <= sheet2.cardRight &&
          sheet2.cardRight <= sheet2.window &&
          sheet2.cardBottom <= sheet2.windowHeight,
        JSON.stringify(sheet2),
      );
      await click('[data-live="1"] .btn.quiet');
      await waitFor("sheet closed", cardGone);
      await markLong();
      await shot("long-category-row");
      const rowChip = await chipFits(`${longRow} .chip-text`);
      check(
        "a 40-character category ends in an ellipsis in the timeline row",
        !rowChip.overflow &&
          rowChip.right <= rowChip.window &&
          rowChip.clipped &&
          rowChip.ellipsis === "ellipsis",
        JSON.stringify(rowChip),
      );
      await showScene();
      await click(".cat-chip");
      await waitFor("category sheet", cardOpen);
      await setField('[aria-label="Category"]', LONG_CATEGORY);
      await markCard();
      await click('[data-live="1"] button[type="submit"]');
      await waitFor("chip", async () => (await textOf(".cat-chip .chip-text")) === LONG_CATEGORY);
      await waitFor("sheet closed", cardGone);
      await shot("long-category-chip");
      const sceneChip = await chipFits(".cat-chip .chip-text");
      check(
        "a 40-character category ends in an ellipsis in the Scene chip",
        !sceneChip.overflow &&
          sceneChip.right <= sceneChip.window &&
          sceneChip.clipped &&
          sceneChip.ellipsis === "ellipsis",
        JSON.stringify(sceneChip),
      );
      await click(".cat-chip");
      await waitFor("category sheet", cardOpen);
      await shot("long-category-scene-sheet");
      const field = await wd.exec<{
        value: string;
        fits: boolean;
        right: number;
        cardRight: number;
      }>(
        s,
        `const el = document.querySelector('[data-live="1"] [aria-label="Category"]');
         return {
           value: el.value,
           fits: el.scrollWidth <= el.clientWidth,
           right: Math.round(el.getBoundingClientRect().right),
           cardRight: Math.round(el.closest('.card').getBoundingClientRect().right),
         };`,
      );
      check(
        "the Scene sheet shows the 40-character category in full",
        field.value === LONG_CATEGORY && field.fits && field.right <= field.cardRight,
        JSON.stringify(field),
      );
      await markCard();
      await click('[data-live="1"] .btn.quiet');
      await waitFor("sheet closed", cardGone);
    }
  } else if (!before) {
    check(
      "only the focus entry offers Edit, named after the entry",
      (await count(editButton)) === 1 &&
        (await attr(editButton, "aria-label")) === "Edit Untitled focus",
      await attr(editButton, "aria-label"),
    );

    // --- The sheet: to-do, category and the bounded extra focus.
    await click(editButton);
    await waitFor("edit sheet", cardOpen);
    await markCard();
    check(
      "the sheet opens on the entry's own values",
      (await textOf('[data-live="1"] [aria-label="To-do"]')) === "Untitled" &&
        (await inputValue('[data-live="1"] #edit-category')) === "General" &&
        (await inputValue('[data-live="1"] [aria-label="Extra focus minutes"]')) === "0" &&
        (await textOf('[data-live="1"] .extra-field span')) === "of 7 min",
      [
        await textOf('[data-live="1"] [aria-label="To-do"]'),
        await inputValue('[data-live="1"] #edit-category'),
        await textOf('[data-live="1"] .extra-field span'),
      ].join(" | "),
    );
    await shot("history-edit-sheet");

    // --- US-120: link the finished untitled session to a to-do.
    await pickChoice("To-do", "Write spec");
    await waitFor("entry named", async () => (await attr(focusEntry, "aria-label")) !== null);
    const linked = await snap();
    const day1 = await historyFor(DAY);
    check(
      "linking gives the to-do the minutes and the Pomodoro",
      (await taskOf(spec))?.pomodoros === 1 &&
        (await taskOf(spec))?.focusMs === 25 * MIN &&
        (await taskOf(bug))?.pomodoros === 0,
      JSON.stringify((await taskOf(spec)) ?? {}),
    );
    check(
      "linking leaves the day exactly as it was",
      linked.today.pomodoros === 1 &&
        linked.today.focusMs === 25 * MIN &&
        day1?.selected.focusMs === 25 * MIN &&
        day1?.selected.breakMs === 5 * MIN &&
        day1?.selected.pomodoros === 1 &&
        day1?.selected.entries.length === 2,
      JSON.stringify(day1?.selected && { ...day1.selected, entries: day1.selected.entries.length }),
    );
    check(
      "the entry now reads as the to-do",
      ((await attr(focusEntry, "aria-label")) ?? "").startsWith("Write spec:") &&
        (await textOf(`${focusEntry} .tl-title`)) === "Write spec",
      await attr(focusEntry, "aria-label"),
    );
    await wd.keys(s, wd.KEY.Escape);
    await waitFor("sheet closed", cardGone);
    await shot("history-after-link");

    await showToday();
    check(
      "Today's ledger shows the moved effort",
      (await textOf(`li.row[data-task-id="${spec}"] .effort-text`)) === "took 1 Pomodoro · 25m" &&
        (await textOf(`li.row[data-task-id="${bug}"] .effort-text`)) === "not started",
      await textOf(`li.row[data-task-id="${spec}"] .effort-text`),
    );
    await shot("today-after-link");

    // --- Linking again moves the attribution; clearing it makes the session untitled.
    await showHistory();
    await click(editButton);
    await waitFor("edit sheet", cardOpen);
    await pickChoice("To-do", "Fix login bug");
    const relinked = await snap();
    check(
      "linking again moves the attribution with no duplicate",
      (await taskOf(spec))?.pomodoros === 0 &&
        (await taskOf(bug))?.pomodoros === 1 &&
        (await taskOf(bug))?.focusMs === 25 * MIN &&
        relinked.today.pomodoros === 1 &&
        (await count(".tl-entry")) === 2,
      JSON.stringify({ spec: await taskOf(spec), bug: await taskOf(bug) }),
    );
    await pickChoice("To-do", "Untitled");
    const cleared = await snap();
    check(
      "clearing the link makes the session untitled again and keeps the day",
      (await taskOf(spec))?.pomodoros === 0 &&
        (await taskOf(bug))?.pomodoros === 0 &&
        cleared.today.focusMs === 25 * MIN &&
        cleared.today.pomodoros === 1 &&
        (await textOf(`${focusEntry} .tl-title`)) === "Untitled focus",
      await textOf(`${focusEntry} .tl-title`),
    );
    await pickChoice("To-do", "Write spec");

    // --- P15: tag the session from History.
    await setField("#edit-category", "Study");
    await saveIn("category");
    await waitFor("chip Study", async () => (await textOf(`${focusEntry} .chip`)) === "Study");
    check(
      "History totals focus by the new category",
      (await textOf('.cat-row[data-cat="Study"] .cat-time')) === "25min" &&
        (await textOf('.cat-row[data-cat="Study"] .cat-share')) === "83%" &&
        (await textOf('.cat-row[data-kind="break"] .cat-time')) === "5min" &&
        (await count('.cat-row[data-cat="General"]')) === 0,
      [
        await textOf('.cat-row[data-cat="Study"] .cat-time'),
        await textOf('.cat-row[data-cat="Study"] .cat-share'),
        await textOf('.cat-row[data-kind="break"] .cat-time'),
      ].join(" | "),
    );
    await wd.keys(s, wd.KEY.Escape);
    await waitFor("sheet closed", cardGone);
    await shot("history-category");

    // --- US-110: bounded extra focus, replaced rather than added.
    await click(editButton);
    await waitFor("edit sheet", cardOpen);
    await setField('[aria-label="Extra focus minutes"]', "9");
    await saveIn("minutes");
    check(
      "a value above the gap is refused in place and changes nothing",
      (await textOf('[data-live="1"] .extra-error')).includes("Up to 7 min") &&
        (await attr(focusEntry, "aria-label"))?.includes("25min") === true &&
        ((await attr(focusEntry, "aria-label")) ?? "").includes("edited") === false,
      await textOf('[data-live="1"] .extra-error'),
    );
    const minutes = '[aria-label="Extra focus minutes"]';
    const saved = async (n: number) => {
      await waitFor(`${n} edited`, async () =>
        ((await attr(focusEntry, "aria-label")) ?? "").includes(`+${n}min edited`),
      );
      // The sheet follows the saved value back; wait for that before typing the next one.
      await waitFor(
        `sheet shows ${n}`,
        async () => (await inputValue(`[data-live="1"] ${minutes}`)) === String(n),
      );
    };
    await setField(minutes, "5");
    await saveIn("minutes");
    await saved(5);
    await setField(minutes, "7");
    await saveIn("minutes");
    await waitFor("7 edited", async () =>
      ((await attr(focusEntry, "aria-label")) ?? "").includes("+7min edited"),
    );
    const edited = await snap();
    const day2 = await historyFor(DAY);
    check(
      "7 replaces 5: 32 focus minutes, still one Pomodoro, break untouched",
      edited.today.focusMs === 32 * MIN &&
        edited.today.pomodoros === 1 &&
        day2?.selected.focusMs === 32 * MIN &&
        day2?.selected.breakMs === 5 * MIN &&
        day2?.selected.pomodoros === 1 &&
        (await taskOf(spec))?.focusMs === 32 * MIN &&
        (await taskOf(spec))?.pomodoros === 1,
      JSON.stringify(edited.today),
    );
    const closedWithDone = await (async () => {
      await wd.keys(s, wd.KEY.Escape);
      await waitFor("sheet closed", cardGone);
      return true;
    })();
    check(
      "Escape closes the sheet without leaving History, focus back on the entry's Edit",
      closedWithDone &&
        (await visible(".history:not([data-hidden])")) === true &&
        (await activeLabel()) === "Edit Write spec",
      await activeLabel(),
    );
    await shot("history-extra-focus");
    await click(editButton);
    await waitFor("edit sheet", cardOpen);
    await markCard();
    await click('[data-live="1"] .btn.quiet');
    await waitFor("sheet closed", cardGone);
    check("Done closes the sheet too", true);

    // --- P15 at the start and while running, in Scene.
    await showScene();
    check(
      "Scene offers the next focus's category, defaulting to General",
      (await attr(".cat-chip", "aria-label")) === "Category for the next focus: General",
      await attr(".cat-chip", "aria-label"),
    );
    await click(".cat-chip");
    await waitFor("category sheet", cardOpen);
    await shot("scene-category-sheet");
    await markCard();
    await setField('[aria-label="Category"]', "Deep work");
    await markCard();
    await click('[data-live="1"] button[type="submit"]');
    await waitFor("chip Deep work", async () => (await textOf(".cat-chip")) === "Deep work");
    await waitFor("sheet closed", cardGone);
    await shot("scene-category-idle");
    await click(".pill");
    await waitFor("focus", async () => (await snap()).phase === "focus");
    check(
      "the focus started here carries its category",
      (await attr(".cat-chip", "aria-label")) === "Category of this focus: Deep work" &&
        (await snap()).sessionCategory === "Deep work",
      await attr(".cat-chip", "aria-label"),
    );
    await shot("scene-category-running");
    await click(".cat-chip");
    await waitFor("category sheet", cardOpen);
    await setField('[aria-label="Category"]', "");
    await markCard();
    await click('[data-live="1"] button[type="submit"]');
    check(
      "an empty category is refused in place",
      (await textOf('[data-live="1"] .extra-error')) === "Give the category a name.",
      await textOf('[data-live="1"] .extra-error'),
    );
    await shot("scene-category-error");
    await setField('[aria-label="Category"]', "Reading");
    await markCard();
    await click('[data-live="1"] button[type="submit"]');
    await waitFor("chip Reading", async () => (await textOf(".cat-chip")) === "Reading");
    await waitFor("sheet closed", cardGone);
    check(
      "a running focus can be re-tagged",
      (await snap()).sessionCategory === "Reading",
      (await snap()).sessionCategory ?? "null",
    );

    // A second, partial focus keeps its own category and offers no extra focus.
    await advance(18 * MIN);
    await showToday();
    await click('li.row[data-task-id="untitled"] [aria-label^="Finish now"]');
    await waitFor("partial", async () => (await snap()).phase === "idle");
    await showHistory();
    const partial = '.tl-entry[data-outcome="partial"]';
    check(
      "the partial focus keeps its category and has no extra-focus field",
      (await textOf(`${partial} .chip`)) === "Reading" &&
        (await textOf('.cat-row[data-cat="Reading"] .cat-time')) === "18min" &&
        (await textOf('.cat-row[data-cat="Study"] .cat-time')) === "32min",
      await textOf(`${partial} .chip`),
    );
    await click(`${partial} .tl-edit`);
    await waitFor("edit sheet", cardOpen);
    await markCard();
    check(
      "a partial focus offers no extra focus and says why",
      (await count('[data-live="1"] [aria-label="Extra focus minutes"]')) === 0 &&
        (await textOf('[data-live="1"] .edit-why')) ===
          "This focus was stopped before 25:00, so it has no extra focus to edit.",
      await textOf('[data-live="1"] .edit-why'),
    );
    await wd.keys(s, wd.KEY.Escape);
    await waitFor("sheet closed", cardGone);

    // --- Sync: the edits reach another computer once, and its later category edit comes back
    // without undoing this computer's link.
    const clerk = startFakeClerk(4556);
    const store = new SyncStore();
    const handler = createHandler(
      store,
      clerkVerifier({ apiUrl: clerk.apiUrl, secretKey: clerk.secret }),
    );
    const service = Bun.serve({ port: SYNC_PORT, hostname: "127.0.0.1", fetch: handler });
    const syncUrl = `http://127.0.0.1:${SYNC_PORT}`;
    extraEnv = {
      WORK_TIME_CLERK_ISSUER: clerk.issuer,
      WORK_TIME_CLERK_CLIENT_ID: "client_e2e",
      WORK_TIME_E2E_FAKE_BROWSER: "1",
      WORK_TIME_SYNC_URL: syncUrl,
    };
    const session = (await historyFor(DAY))?.selected.entries.find(
      (x) => x.kind === "focus" && x.outcome === "completed",
    )?.id as string;
    const dayBeforeSignIn = (await historyFor(DAY))?.selected;
    await kill();
    await launchAt(at(12, 0));
    clerk.user = { sub: "user_ana", email: "ana@example.com" };
    await click(".acct-trigger");
    await waitFor("account panel", async () => visible('[data-slot="popover-content"]'));
    await click(".panel .btn.solid");
    await waitFor("signed in", async () => (await authState()).status === "signedIn", 15_000);
    await wd.keys(s, wd.KEY.Escape).catch(() => undefined);
    await waitFor("merge offer", async () => (await syncState()).mergeOffer !== null, 15_000);
    await invoke("sync_merge_local", { args: { accept: true } });
    await waitFor(
      "synced",
      async () => {
        const v = await syncState();
        if (v.pending > 0) await invoke("sync_now");
        return v.state === "synced" && v.pending === 0;
      },
      20_000,
    );

    const token = clerk.mint({ sub: "user_ana", email: "ana@example.com" }).access_token;
    const auth = { authorization: `Bearer ${token}` };
    type Rec = { kind: string; id: string; fields: Record<string, { v: unknown; hlc: string }> };
    const all = async (): Promise<Rec[]> => {
      const out: Rec[] = [];
      let after = 0;
      for (;;) {
        const page = (await (
          await fetch(`${syncUrl}/v1/changes?after=${after}&limit=500`, { headers: auth })
        ).json()) as { records: Rec[]; cursor: number; more: boolean };
        out.push(...page.records);
        after = page.cursor;
        if (!page.more) break;
      }
      return out;
    };
    const push = (ops: unknown[]) =>
      fetch(`${syncUrl}/v1/push`, {
        method: "POST",
        headers: { ...auth, "content-type": "application/json" },
        body: JSON.stringify({ deviceId: "windows-pc", ops }),
      });
    const hlc = (ms: number) => `${String(ms).padStart(13, "0")}-0000-windows-pc`;

    const records = await all();
    const sessions = records.filter((r) => r.kind === "session");
    const mine = sessions.find((r) => r.id === session);
    check(
      "the other computer holds one record per session, with the link, category and extra focus",
      sessions.length === 2 &&
        mine?.fields.link?.v === spec &&
        mine?.fields.category?.v === "Study" &&
        mine?.fields.extra_min?.v === 7 &&
        records.filter((r) => r.kind === "task").length === 2,
      JSON.stringify({
        sessions: sessions.length,
        link: mine?.fields.link?.v,
        category: mine?.fields.category?.v,
        extra: mine?.fields.extra_min?.v,
      }),
    );
    const before2 = (await historyFor(DAY))?.selected;
    // Compared with the day as it stood before the relaunch, not with a literal: a focus keeps
    // counting the real seconds that pass between commands.
    const sameDay = (a: DayHistory | undefined, b: DayHistory | undefined) =>
      a !== undefined &&
      b !== undefined &&
      a.day === b.day &&
      a.focusMs === b.focusMs &&
      a.breakMs === b.breakMs &&
      a.partialMs === b.partialMs &&
      a.pomodoros === b.pomodoros &&
      a.categories.map((c) => `${c.kind}:${c.name}:${c.ms}`).join("|") ===
        b.categories.map((c) => `${c.kind}:${c.name}:${c.ms}`).join("|") &&
      a.entries
        .map((x) => `${x.id}:${x.kind}:${x.outcome}:${x.taskTitle}:${x.category}:${x.extraMin}`)
        .join("|") ===
        b.entries
          .map((x) => `${x.id}:${x.kind}:${x.outcome}:${x.taskTitle}:${x.category}:${x.extraMin}`)
          .join("|");
    check(
      "the signed-in app still shows the same day after the move into the account",
      sameDay(before2, dayBeforeSignIn),
      JSON.stringify(
        before2 && { f: before2.focusMs, p: before2.pomodoros, n: before2.entries.length },
      ),
    );

    // The other computer re-tags the session (later clock) and sends an older link (must lose).
    await push([
      {
        opId: crypto.randomUUID(),
        kind: "session",
        id: session,
        fields: { category: { v: "Reading", hlc: hlc(Date.now() + 60_000) } },
      },
      {
        opId: crypto.randomUUID(),
        kind: "session",
        id: session,
        fields: { link: { v: bug, hlc: hlc(Date.now() - 3_600_000) } },
      },
    ]);
    await waitFor(
      "pulled",
      async () => {
        await invoke("sync_now");
        const w = await historyFor(DAY);
        return w?.selected.entries.find((x) => x.id === session)?.category === "Reading";
      },
      20_000,
    );
    const after2 = await snap();
    const day3 = await historyFor(DAY);
    check(
      "the other computer's category arrives and this computer's link stays",
      day3?.selected.entries.find((x) => x.id === session)?.category === "Reading" &&
        day3?.selected.entries.find((x) => x.id === session)?.taskTitle === "Write spec" &&
        (await taskOf(spec))?.pomodoros === 1 &&
        (await taskOf(bug))?.pomodoros === 0 &&
        after2.today.pomodoros === 1,
      JSON.stringify(day3?.selected.entries.find((x) => x.id === session)),
    );
    await showHistory();
    await shot("history-other-computer");

    // --- Account isolation: another account sees nothing and can change nothing.
    clerk.user = { sub: "user_ben", email: "ben@example.com" };
    await click(".acct-trigger");
    await waitFor("account panel", async () => visible(".panel .sign-out"));
    await click(".panel .sign-out");
    await waitFor("signed out", async () => (await authState()).status === "signedOut");
    // Signing out leaves the panel open with its Sign in button, and the next account signs in
    // from there.
    await waitFor("sign-in button", async () => visible(".panel .btn.solid"));
    await click(".panel .btn.solid");
    await waitFor("ben signed in", async () => (await authState()).status === "signedIn", 15_000);
    await wd.keys(s, wd.KEY.Escape).catch(() => undefined);
    await waitFor("ben history", async () => (await count(".tl-entry")) === 0, 15_000);
    const refused = await invoke<{ error?: { code?: string } }>("link_session", {
      args: { sessionId: session, taskId: spec },
    });
    const refusedCat = await invoke<{ error?: { code?: string } }>("set_session_category", {
      args: { sessionId: session, category: "Study" },
    });
    check(
      "another account sees an empty History and cannot touch the first account's session",
      (await count(".tl-entry")) === 0 &&
        (await count(editButton)) === 0 &&
        refused.error?.code === "notFound" &&
        refusedCat.error?.code === "notFound",
      JSON.stringify({ refused: refused.error, refusedCat: refusedCat.error }),
    );
    await shot("ben-history-empty");
    service.stop(true);
    clerk.stop();
  }
} catch (e) {
  check("flow completed", false, e instanceof Error ? e.message : e);
  try {
    await shot("zz-failure");
  } catch {}
} finally {
  await kill().catch(() => undefined);
  writeFileSync(join(screensDir, "results.json"), JSON.stringify(results, null, 2));
  const failed = results.filter((x) => !x.ok).length;
  console.log(`\n${results.length - failed}/${results.length} checks passed`);
  process.exit(failed === 0 ? 0 : 1);
}
