/**
 * Real flow for NAU-153 (US-128, US-124): rename and delete to-dos from Today, keyboard
 * navigation and focus return, the timer never interrupted, offline sync and profile isolation.
 * Usage: bun e2e/tasks.ts <app binary> <data dir> <screens dir> [--before]
 * --before captures only the screens a build without task editing can show.
 */
import { mkdirSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { Subprocess } from "bun";
import type { AuthView, HistoryWeek, Snapshot, SyncView } from "../src/lib/types";
import { createHandler } from "../sync-service/server";
import { SyncStore } from "../sync-service/store";
import { clerkVerifier } from "../sync-service/verify";
import { startFakeClerk } from "./fake-clerk";
import * as wd from "./webdriver";

const [app, dataDir, screensDir, mode] = process.argv.slice(2);
if (!app || !dataDir || !screensDir)
  throw new Error("usage: tasks.ts <app> <data dir> <screens dir> [--before]");
const beforeOnly = mode === "--before";
rmSync(dataDir, { recursive: true, force: true });
mkdirSync(dataDir, { recursive: true });
mkdirSync(screensDir, { recursive: true });

const MIN = 60_000;
const PORT = 4444;
const SYNC_PORT = 4568;
const KEY = {
  ...wd.KEY,
  Up: "\uE013",
  Down: "\uE015",
  Home: "\uE011",
  End: "\uE010",
};
let offsetMs = 0;
let driver: Subprocess | null = null;
let s = { id: "", base: "" } as wd.Session;
const results: { check: string; ok: boolean; detail?: string }[] = [];
const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));

function check(name: string, ok: boolean, detail?: unknown) {
  results.push({ check: name, ok, detail: detail === undefined ? undefined : String(detail) });
  console.log(`${ok ? "PASS" : "FAIL"} ${name}${detail === undefined ? "" : ` — ${detail}`}`);
}

async function waitFor(what: string, fn: () => Promise<boolean>, timeout = 10_000) {
  const end = Date.now() + timeout;
  while (Date.now() < end) {
    try {
      if (await fn()) return;
    } catch {}
    await sleep(100);
  }
  throw new Error(`timed out waiting for ${what}`);
}

const clerk = startFakeClerk(4565);
const store = new SyncStore();
const handler = createHandler(
  store,
  clerkVerifier({ apiUrl: clerk.apiUrl, secretKey: clerk.secret }),
);
let service: ReturnType<typeof Bun.serve> | null = null;
const serviceUp = () => {
  service = Bun.serve({ port: SYNC_PORT, hostname: "127.0.0.1", fetch: (req) => handler(req) });
};
const serviceDown = () => {
  service?.stop(true);
  service = null;
};
const syncUrl = `http://127.0.0.1:${SYNC_PORT}`;

async function launch() {
  driver = Bun.spawn(["tauri-driver", "--port", String(PORT)], {
    env: {
      ...process.env,
      WORK_TIME_DATA_DIR: dataDir,
      WORK_TIME_E2E_CLOCK_OFFSET_MS: String(offsetMs),
      WORK_TIME_CLERK_ISSUER: clerk.issuer,
      WORK_TIME_CLERK_CLIENT_ID: "client_e2e",
      WORK_TIME_E2E_FAKE_BROWSER: "1",
      WORK_TIME_SYNC_URL: syncUrl,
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

type Failure = { error: { code: string; message: string } };
const invoke = <T>(cmd: string, args: unknown = {}) =>
  wd.execAsync<T>(
    s,
    "const done = arguments[arguments.length - 1]; window.__TAURI_INTERNALS__.invoke(arguments[0], arguments[1]).then(done, (e) => done({ error: e }));",
    [cmd, args],
  );
const snap = () => invoke<Snapshot>("get_snapshot");
const authState = () => invoke<AuthView>("auth_state");
const syncState = () => invoke<SyncView>("sync_state");
const historyFor = (day: string) => invoke<HistoryWeek>("history_query", { args: { day } });

async function advance(ms: number) {
  offsetMs += ms;
  await invoke("e2e_advance_clock", { ms });
  await sleep(300);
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
const count = (css: string) =>
  wd.exec<number>(s, "return document.querySelectorAll(arguments[0]).length", [css]);
const active = () =>
  wd.exec<string>(
    s,
    "const a = document.activeElement; return a ? (a.getAttribute('aria-label') || a.textContent || a.tagName).trim() : '';",
  );
const activeIsInput = () =>
  wd.exec<boolean>(s, "return document.activeElement?.matches('.qa input') ?? false");
const sheetOpen = () => visible('[data-slot="dialog-content"]');
const sheetInput = () =>
  wd.exec<string | null>(
    s,
    "return document.querySelector('[data-slot=\"dialog-content\"] .task-field input')?.value ?? null",
  );
const focusTitle = (title: string) =>
  wd.exec<boolean>(
    s,
    "const b = [...document.querySelectorAll('button.rt')].find((x) => x.getAttribute('aria-label') === 'Edit ' + arguments[0]); if (!b) return false; b.focus(); return document.activeElement === b;",
    [title],
  );
/** Types like a person replacing the field's text, so React sees each change. */
const setField = (css: string, value: string) =>
  wd.exec(
    s,
    "const el = document.querySelector(arguments[0]); el.focus(); const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set; set.call(el, arguments[1]); el.dispatchEvent(new Event('input', { bubbles: true }));",
    [css, value],
  );
const panelOpen = () => visible('[data-slot="popover-content"]');

async function openPanel(trigger: string) {
  await waitFor(`${trigger} panel`, async () => {
    if (!(await panelOpen())) await wd.click(s, trigger).catch(() => undefined);
    await sleep(300);
    return panelOpen();
  });
}

async function closePanel() {
  if (!(await panelOpen())) return;
  await wd.keys(s, KEY.Escape);
  await waitFor("panel closed", async () => !(await panelOpen()));
}

async function signIn(sub: string, email: string) {
  clerk.user = { sub, email };
  await openPanel(".acct-trigger");
  await wd.click(s, ".panel .btn.solid");
  await waitFor(`${sub} signed in`, async () => (await authState()).status === "signedIn", 15_000);
  await closePanel();
}

async function signOut() {
  await openPanel(".acct-trigger");
  await wd.click(s, ".panel .sign-out");
  await waitFor("signed out", async () => (await authState()).status === "signedOut");
  await closePanel();
}

async function syncNow() {
  await invoke("sync_now");
  await waitFor(
    "synced",
    async () => {
      const v = await syncState();
      return v.state === "synced" && v.pending === 0;
    },
    20_000,
  );
}

async function addTask(title: string) {
  await wd.type(s, ".qa input", title);
  await wd.click(s, ".qa .add");
  await waitFor(`task ${title}`, async () => (await snap()).tasks.some((t) => t.title === title));
}

const idOf = async (title: string) => {
  const t = (await snap()).tasks.find((x) => x.title === title);
  if (!t) throw new Error(`no task ${title}`);
  return t.id;
};

async function openEdit(title: string) {
  await waitFor(`focus ${title}`, () => focusTitle(title));
  await wd.keys(s, KEY.Enter);
  await waitFor("edit sheet open", sheetOpen);
}

async function deleteViaSheet(title: string, screen?: string) {
  await openEdit(title);
  await wd.click(s, ".task-del");
  await waitFor("delete question", () => visible('[data-name="delete-confirm"]'));
  if (screen) await shot(screen);
  const safe = await active();
  await wd.click(s, '[data-name="delete-confirm"] .btn.danger');
  await waitFor("sheet closed", async () => !(await sheetOpen()));
  await waitFor(`${title} gone`, async () => (await snap()).tasks.every((t) => t.title !== title));
  return safe;
}

const localDay = (ms: number) => {
  const d = new Date(ms);
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
};

/** Another computer on the same account, talking to the sync service directly. */
function otherComputer(sub: string, email: string) {
  const token = clerk.mint({ sub, email }).access_token;
  const auth = { authorization: `Bearer ${token}` };
  type Rec = { kind: string; id: string; fields: Record<string, { v: unknown; hlc: string }> };
  const all = async () => {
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
  const later = async (id: string) => {
    const rec = (await all()).find((r) => r.kind === "task" && r.id === id);
    const newest = Math.max(
      ...Object.values(rec?.fields ?? {}).map((f) => Number(f.hlc.slice(0, 13))),
    );
    return `${String(newest + 1000).padStart(13, "0")}-0000-windows-pc`;
  };
  const pushTask = async (id: string, fields: Record<string, unknown>) => {
    const hlc = await later(id);
    const res = await fetch(`${syncUrl}/v1/push`, {
      method: "POST",
      headers: { ...auth, "content-type": "application/json" },
      body: JSON.stringify({
        deviceId: "windows-pc",
        ops: [
          {
            opId: crypto.randomUUID(),
            kind: "task",
            id,
            fields: Object.fromEntries(Object.entries(fields).map(([k, v]) => [k, { v, hlc }])),
          },
        ],
      }),
    });
    return res.ok;
  };
  return {
    all,
    renameTask: (id: string, title: string) => pushTask(id, { title }),
    removeTask: (id: string) => pushTask(id, { deleted: true }),
  };
}

serviceUp();
try {
  await launch();
  {
    const nowMs = (await snap()).nowMs;
    const d = new Date(nowMs);
    if (d.getHours() < 7 || d.getHours() >= 17) {
      const target = new Date(nowMs);
      if (d.getHours() >= 17) target.setDate(target.getDate() + 1);
      target.setHours(9, 0, 0, 0);
      await advance(target.getTime() - nowMs);
    }
  }
  await signIn("user_ana", "ana@example.com");
  if ((await syncState()).mergeOffer) await invoke("sync_merge_local", { args: { accept: false } });

  for (const t of [
    "Write spec",
    "Reply to Ben",
    "Tulis laporan mingguan",
    "Plan sprint",
    "Old idea",
  ])
    await addTask(t);
  await invoke("task_set_done", { args: { taskId: await idOf("Reply to Ben"), done: true } });
  await wd.exec(s, "document.activeElement?.blur()");
  await sleep(400);
  await shot("today-rows");

  // A full focus on Plan sprint, then its break.
  await invoke("start_focus", { args: { taskId: await idOf("Plan sprint") } });
  await advance(25 * MIN + 1000);
  await waitFor("focus over", async () => (await snap()).phase === "focusOver");
  await invoke("start_break");
  await waitFor("break", async () => (await snap()).phase === "break");
  if (await sheetOpen()) await wd.keys(s, KEY.Escape);
  await wd.exec(s, "document.activeElement?.blur()");
  await shot("today-break");
  check("baseline screens captured", true);
  if (beforeOnly) throw new Error("__before_done__");

  // --- During a running break, deleting the to-do that opened the sheet lands on the break heading.
  const breakStats = (await snap()).today;
  await deleteViaSheet("Old idea");
  const afterBreakDelete = await active();
  check(
    "after deleting during a break, focus goes to the break timer heading (US-124)",
    /^Break · \d+:\d\d left$/.test(afterBreakDelete),
    afterBreakDelete,
  );
  const sb = await snap();
  check(
    "deleting during a break leaves the break and today's totals alone",
    sb.phase === "break" && JSON.stringify(sb.today) === JSON.stringify(breakStats),
  );
  await advance(5 * MIN + 1000);
  await waitFor("break over", async () => (await snap()).phase === "breakOver");

  // --- Once the break has ended, deleting a to-do from its sheet lands on Start focus (US-124).
  await wd.exec(s, "document.activeElement?.blur()");
  await shot("today-break-over");
  await addTask("Spare");
  const overStats = (await snap()).today;
  const startFocusShown = await wd.exec<boolean>(
    s,
    "return [...document.querySelectorAll('.today button')].some((b) => (b.textContent ?? '').trim() === arguments[0] && b.checkVisibility());",
    ["Start focus without a task"],
  );
  check("once the break has ended, Today shows a visible Start focus button", startFocusShown);
  await deleteViaSheet("Spare");
  const overActive = await active();
  check(
    "after deleting once the break has ended, focus goes to Start focus (US-124)",
    overActive === "Start focus without a task",
    overActive,
  );
  const so = await snap();
  check(
    "deleting once the break has ended leaves the break over and today's totals alone",
    so.phase === "breakOver" && JSON.stringify(so.today) === JSON.stringify(overStats),
    `${so.phase} ${JSON.stringify(overStats)} → ${JSON.stringify(so.today)}`,
  );
  await waitFor("Spare row gone", async () => (await count("button.rt")) === 4);

  // --- Arrow keys across the ledger.
  const stops = await wd.exec<string[]>(
    s,
    "return [...document.querySelectorAll('button.rt')].map((b) => b.getAttribute('tabindex'))",
  );
  check(
    "the to-do titles take one Tab stop",
    stops.filter((x) => x === "0").length === 1 && stops.length === 4,
    stops.join(","),
  );
  await focusTitle("Write spec");
  await wd.keys(s, KEY.Down);
  const down1 = await active();
  await wd.keys(s, KEY.End);
  const end = await active();
  await wd.keys(s, KEY.Home);
  const home = await active();
  await wd.keys(s, KEY.Up);
  const top = await active();
  check(
    "Down, End, Home and Up move across open and done to-dos without wrapping",
    down1 === "Edit Tulis laporan mingguan" &&
      end === "Edit Reply to Ben" &&
      home === "Edit Write spec" &&
      top === "Edit Write spec",
    `${down1} | ${end} | ${home} | ${top}`,
  );
  await wd.click(s, ".qa input");
  await wd.type(s, ".qa input", "Typing here");
  await wd.keys(s, KEY.Down, KEY.Up, KEY.Home);
  const typed = await wd.exec<string>(s, "return document.querySelector('.qa input').value");
  check(
    "arrow keys in the quick-add box stay with the typing",
    (await activeIsInput()) && typed === "Typing here",
    typed,
  );
  await setField(".qa input", "");

  await wd.click(s, ".qa input");
  const tabbed: string[] = [];
  for (let i = 0; i < 8 && !(await active()).startsWith("Edit "); i++) {
    await wd.keys(s, KEY.Tab);
    tabbed.push(await active());
  }
  check(
    "Tab from the quick-add box reaches the first to-do title",
    (await active()) === "Edit Write spec",
    tabbed.join(" → "),
  );
  await wd.keys(s, KEY.Down);
  const ring = await wd.exec<string>(
    s,
    "const a = document.activeElement; return a.getAttribute('aria-label') + '|' + a.matches(':focus-visible') + '|' + getComputedStyle(a).outlineStyle;",
  );
  check(
    "the title focus moved to by the keyboard shows a visible focus ring",
    ring.startsWith("Edit Tulis laporan mingguan|true|solid"),
    ring,
  );
  await shot("today-keyboard-focus");

  // --- Edit sheet from the keyboard, Escape closes only the sheet.
  await openEdit("Write spec");
  check("Enter on a title opens its edit sheet", (await sheetInput()) === "Write spec");
  await wd.keys(s, KEY.Down, KEY.Up);
  check(
    "arrow keys inside the sheet stay in the sheet",
    (await sheetOpen()) && (await active()).length >= 0 && (await sheetInput()) === "Write spec",
  );
  await shot("today-edit-sheet");
  await wd.keys(s, KEY.Escape);
  await waitFor("sheet closed", async () => !(await sheetOpen()));
  check(
    "Escape closes only the sheet; Today stays and focus returns to the title",
    (await visible(".today:not([data-hidden])")) && (await active()) === "Edit Write spec",
    await active(),
  );

  // --- Rename by keyboard; an empty title is refused in place.
  await openEdit("Write spec");
  await setField(".task-field input", "");
  await wd.keys(s, KEY.Enter);
  await waitFor("error", async () => (await wd.text(s, "#task-edit-error")).length > 0);
  check(
    "an empty title shows an error and keeps the sheet open",
    (await sheetOpen()) && (await wd.text(s, "#task-edit-error")) === "Give the to-do a title.",
  );
  await setField(".task-field input", "Write the spec");
  await wd.keys(s, KEY.Enter);
  await waitFor("renamed", async () =>
    (await snap()).tasks.some((t) => t.title === "Write the spec"),
  );
  await waitFor("sheet closed", async () => !(await sheetOpen()));
  check(
    "a rename saves and focus returns to the renamed title",
    (await active()) === "Edit Write the spec",
    await active(),
  );

  // --- The to-do in a running focus: rename never touches the timer, delete is refused.
  await invoke("start_focus", { args: { taskId: await idOf("Write the spec") } });
  await advance(10 * MIN);
  const r1 = await snap();
  await openEdit("Write the spec");
  const locked = await wd.exec<boolean>(
    s,
    "return document.querySelector('.task-del')?.disabled ?? false",
  );
  check(
    "Delete is disabled for the to-do in the current focus, with the reason shown",
    locked && (await visible(".task-note")),
  );
  await shot("today-active-locked");
  await setField(".task-field input", "Write the spec final");
  await wd.keys(s, KEY.Enter);
  await waitFor(
    "renamed while running",
    async () => (await snap()).taskTitle === "Write the spec final",
  );
  const r2 = await snap();
  check(
    "renaming the running to-do keeps the same focus, deadline and task",
    r2.phase === "focus" &&
      !r2.paused &&
      r2.deadlineMs === r1.deadlineMs &&
      r2.sessionId === r1.sessionId &&
      r2.taskId === r1.taskId,
    `${r1.deadlineMs} → ${r2.deadlineMs}`,
  );
  const refused = await invoke<Failure>("task_delete", { args: { taskId: r1.taskId } });
  check(
    "the engine refuses to delete the to-do in the current focus",
    refused?.error?.code !== undefined && (await snap()).phase === "focus",
    JSON.stringify(refused),
  );
  await focusTitle("Write the spec final");
  await wd.keys(s, KEY.Down, KEY.Up, KEY.Escape);
  const r3 = await snap();
  check(
    "arrow keys and Escape on Today never pause, finish or switch the focus",
    r3.phase === "focus" &&
      !r3.paused &&
      r3.deadlineMs === r1.deadlineMs &&
      r3.taskId === r1.taskId,
  );
  await invoke("finish");
  await waitFor("idle", async () => (await snap()).phase === "idle");

  // --- Delete keeps recorded effort; History shows it untitled; focus goes to Start focus.
  const day = localDay((await snap()).nowMs);
  const d0 = await snap();
  const h0 = await historyFor(day);
  const safeFirst = await deleteViaSheet("Write the spec final", "today-delete-confirm");
  check("the delete question starts on Keep it", safeFirst === "Keep it", safeFirst);
  const d1 = await snap();
  const h1 = await historyFor(day);
  check(
    "today's Pomodoros and focus minutes are unchanged after the delete",
    JSON.stringify(d1.today) === JSON.stringify(d0.today),
    `${JSON.stringify(d0.today)} → ${JSON.stringify(d1.today)}`,
  );
  check(
    "History keeps the same entries and totals, now untitled",
    h1.selected.entries.length === h0.selected.entries.length &&
      h1.selected.focusMs === h0.selected.focusMs &&
      h1.selected.pomodoros === h0.selected.pomodoros &&
      !h1.selected.entries.some((e) => e.taskTitle?.startsWith("Write the spec")),
    `${h0.selected.entries.map((e) => e.taskTitle)} → ${h1.selected.entries.map((e) => e.taskTitle)}`,
  );
  check(
    "after the delete, focus goes to Start focus (Just focus)",
    (await active()) === "Start focus without a task",
    await active(),
  );
  await wd.exec(s, "document.activeElement?.blur()");
  await shot("today-after-delete");
  await wd.click(s, '[data-name="history"]');
  await waitFor("history", () => visible(".history:not([data-hidden])"));
  await sleep(800);
  await shot("history-after-delete");

  // --- The deleted to-do cannot be linked again (SESS-18 final, AC2).
  const gone = h0.selected.entries.find(
    (e) => e.kind === "focus" && e.taskTitle === "Write the spec final",
  );
  if (!gone) throw new Error("the deleted to-do's session is not in History");
  const refusedLink = await invoke<Failure>("link_session", {
    args: { sessionId: gone.id, taskId: r1.taskId },
  });
  check(
    "linking a session to the deleted to-do is refused and leaves it untitled",
    refusedLink?.error?.message?.includes("no longer exists") === true &&
      (await historyFor(day)).selected.entries.find((e) => e.id === gone.id)?.taskTitle === null,
    JSON.stringify(refusedLink),
  );
  const goneRow = `.tl-entry[data-entry-id="${gone.id}"]`;
  await waitFor("edit button", () => visible(`${goneRow} .tl-edit`));
  await wd.click(s, `${goneRow} .tl-edit`);
  await waitFor("edit sheet", sheetOpen);
  const todoText = await wd.exec<string>(
    s,
    `const el = document.querySelector('[data-slot="dialog-content"] [aria-label="To-do"]'); return el ? el.textContent.trim() : '';`,
  );
  await wd.click(s, '[data-slot="dialog-content"] [aria-label="To-do"]');
  await waitFor("choices", async () => (await count('[data-slot="select-item"]')) > 0);
  const choices = await wd.exec<string[]>(
    s,
    `return [...document.querySelectorAll('[data-slot="select-item"]')].map((i) => (i.textContent ?? '').trim());`,
  );
  check(
    "the edit sheet shows the session untitled and offers no deleted to-do",
    todoText === "Untitled" &&
      choices.length > 0 &&
      !choices.some((c) => c.startsWith("Write the spec")),
    `${todoText} ${choices.join("|")}`,
  );
  await shot("history-edit-after-delete");
  // A closed list keeps its items in the page while it animates out, so "closed" is no visible item.
  const openChoices = () =>
    wd.exec<number>(
      s,
      `return [...document.querySelectorAll('[data-slot="select-item"]')].filter((i) => i.checkVisibility()).length;`,
    );
  await wd.keys(s, KEY.Escape);
  await waitFor("choices closed", async () => (await openChoices()) === 0);
  if (await sheetOpen()) {
    await wd.keys(s, KEY.Escape);
    await waitFor("sheet closed", async () => !(await sheetOpen()));
  }
  check(
    "Escape closes the sheet and focus returns to the entry's Edit",
    (await active()) === "Edit Untitled focus" &&
      (await visible(".history:not([data-hidden])")) === true,
    await active(),
  );
  await wd.click(s, '[data-name="today"]');
  await waitFor("today", () => visible(".today:not([data-hidden])"));
  await syncNow();

  // --- Offline edits queue and upload once.
  const other = otherComputer("user_ana", "ana@example.com");
  const tulis = await idOf("Tulis laporan mingguan");
  const ben = await idOf("Reply to Ben");
  serviceDown();
  await openEdit("Tulis laporan mingguan");
  await setField(".task-field input", "Tulis laporan bulanan");
  await wd.keys(s, KEY.Enter);
  await waitFor("renamed offline", async () =>
    (await snap()).tasks.some((t) => t.id === tulis && t.title === "Tulis laporan bulanan"),
  );
  await deleteViaSheet("Reply to Ben");
  await invoke("sync_now");
  await waitFor(
    "offline pending",
    async () => {
      const v = await syncState();
      return v.state === "offline" && v.pending === 2;
    },
    15_000,
  );
  check("offline, the rename and delete wait as 2 pending changes", true);
  await shot("today-offline-pending");
  serviceUp();
  await syncNow();
  const recs = (await other.all()).filter((r) => r.kind === "task");
  const rT = recs.find((r) => r.id === tulis);
  const rB = recs.find((r) => r.id === ben);
  check(
    "after reconnecting, the other computer sees the new title and the delete",
    rT?.fields.title?.v === "Tulis laporan bulanan" && rB?.fields.deleted?.v === true,
  );
  await syncNow();
  const recs2 = (await other.all()).filter((r) => r.kind === "task");
  // Six to-dos exist by now: the five added at the start plus Spare, deleted after the break.
  check(
    "no duplicate to-dos after a second sync",
    recs2.length === 6 && recs.length === 6,
    recs2.length,
  );

  // --- A rename synced in while the sheet is open replaces the untouched draft; Save keeps it.
  await openEdit("Tulis laporan bulanan");
  check(
    "the other computer's rename is accepted",
    await other.renameTask(tulis, "Laporan dari Windows"),
  );
  await syncNow();
  await waitFor(
    "draft follows the synced title",
    async () => (await sheetInput()) === "Laporan dari Windows",
  );
  await wd.keys(s, KEY.Enter);
  await waitFor("sheet closed", async () => !(await sheetOpen()));
  await syncNow();
  const synced = (await other.all()).find((r) => r.kind === "task" && r.id === tulis);
  check(
    "saving an untouched sheet never undoes a newer synced rename",
    (await snap()).tasks.find((t) => t.id === tulis)?.title === "Laporan dari Windows" &&
      synced?.fields.title?.v === "Laporan dari Windows",
    `${(await snap()).tasks.find((t) => t.id === tulis)?.title} / ${synced?.fields.title?.v}`,
  );

  // --- 120 characters counted like the engine (an emoji is one), then deleted elsewhere while open.
  await addTask("Scratch");
  const scratch = await idOf("Scratch");
  const long = `${"a".repeat(119)}🍅`;
  await openEdit("Scratch");
  await setField(".task-field input", long);
  await wd.keys(s, KEY.Enter);
  await waitFor("long title saved", async () => (await snap()).tasks.some((t) => t.title === long));
  check("a 120-character title ending in an emoji saves", true);
  await syncNow();
  await openEdit(long);
  check(
    "the other computer's delete of an open to-do is accepted",
    await other.removeTask(scratch),
  );
  await syncNow();
  await waitFor("sheet closes", async () => !(await sheetOpen()));
  const toast = await wd.exec<string>(
    s,
    "return document.querySelector('.toasts')?.textContent ?? ''",
  );
  check(
    "a to-do deleted elsewhere while its sheet is open closes the sheet with a notice",
    toast.includes("deleted on another computer"),
    toast,
  );

  // --- Deleted on the other computer while this one focuses on it: the run continues untitled.
  const plan = await idOf("Plan sprint");
  await invoke("start_focus", { args: { taskId: plan } });
  await advance(5 * MIN);
  const f1 = await snap();
  check("the other computer's delete is accepted", await other.removeTask(plan));
  await syncNow();
  await waitFor("pulled delete", async () => (await snap()).tasks.every((t) => t.id !== plan));
  const f2 = await snap();
  check(
    "a remote delete mid-focus keeps the same focus running as untitled",
    f2.phase === "focus" &&
      f2.deadlineMs === f1.deadlineMs &&
      f2.sessionId === f1.sessionId &&
      f2.taskId === null &&
      f2.taskTitle === null,
    JSON.stringify({ phase: f2.phase, task: f2.taskId, d: f2.deadlineMs === f1.deadlineMs }),
  );
  await waitFor("untitled row", async () => (await count('[data-task-id="untitled"]')) === 1);
  await shot("today-remote-delete-running");
  await advance(20 * MIN + 1000);
  await waitFor("focus over", async () => (await snap()).phase === "focusOver");
  check(
    "that focus still earns its Pomodoro",
    (await snap()).today.pomodoros === d1.today.pomodoros + 1,
  );
  await invoke("start_break");
  await advance(5 * MIN + 1000);
  await waitFor("break over", async () => (await snap()).phase === "breakOver");
  await syncNow();

  // --- Another profile can't see or change Ana's to-dos.
  const anaTitles = (await snap()).tasks.map((t) => t.title).sort();
  await signOut();
  await waitFor("local profile", async () =>
    (await snap()).tasks.every((t) => !anaTitles.includes(t.title)),
  );
  const rn = await invoke<Failure>("task_rename", { args: { taskId: tulis, title: "Hijacked" } });
  const dl = await invoke<Failure>("task_delete", { args: { taskId: tulis } });
  check(
    "signed out, Ana's to-dos are absent and can't be renamed or deleted",
    rn?.error?.code !== undefined && dl?.error?.code !== undefined,
    `${JSON.stringify(rn)} ${JSON.stringify(dl)}`,
  );
  await signIn("user_ana", "ana@example.com");
  await waitFor(
    "Ana's tasks back",
    async () => (await snap()).tasks.length === anaTitles.length,
    15_000,
  );
  check(
    "back in Ana's profile, her to-dos are unchanged",
    JSON.stringify((await snap()).tasks.map((t) => t.title).sort()) === JSON.stringify(anaTitles),
    anaTitles.join(", "),
  );
} catch (e) {
  const msg = e instanceof Error ? e.message : String(e);
  if (msg !== "__before_done__") {
    check("flow completed", false, msg);
    try {
      await shot("zz-failure");
    } catch {}
  }
} finally {
  await kill().catch(() => undefined);
  serviceDown();
  clerk.stop();
  writeFileSync(join(screensDir, "results.json"), JSON.stringify(results, null, 2));
  const failed = results.filter((x) => !x.ok).length;
  console.log(`\n${results.length - failed}/${results.length} checks passed`);
  process.exit(failed === 0 ? 0 : 1);
}
