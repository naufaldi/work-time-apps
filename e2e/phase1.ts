/**
 * Combined Phase 1 real flow (NAU-147): timer, reminders, History, sync and Calendar in one
 * app, against local stand-ins for Clerk and Google and the real sync service. Drives the
 * built Tauri app (e2e-clock feature).
 * Usage: bun e2e/phase1.ts <app binary> <data dir> <screens dir>
 */
import { mkdirSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { Subprocess } from "bun";
import type { AuthView, CalendarView, HistoryWeek, Snapshot, SyncView } from "../src/lib/types";
import { createHandler } from "../sync-service/server";
import { SyncStore } from "../sync-service/store";
import { clerkVerifier } from "../sync-service/verify";
import { startFakeClerk } from "./fake-clerk";
import { startFakeGoogle } from "./fake-google";
import * as wd from "./webdriver";

const [app, dataDir, screensDir] = process.argv.slice(2);
if (!app || !dataDir || !screensDir)
  throw new Error("usage: phase1.ts <app> <data dir> <screens dir>");
rmSync(dataDir, { recursive: true, force: true });
mkdirSync(dataDir, { recursive: true });
mkdirSync(screensDir, { recursive: true });

const MIN = 60_000;
const H = 60 * MIN;
const PORT = 4444;
const SYNC_PORT = 4558;
let offsetMs = 0;
let extraEnv: Record<string, string> = {};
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

async function launch() {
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
  await waitFor("app rendered", async () => (await wd.findAll(s, ".upnext")).length > 0);
}

async function kill() {
  await wd.close(s);
  driver?.kill();
  await driver?.exited;
  driver = null;
  await sleep(500);
}

const invoke = <T>(cmd: string, args: unknown = {}) =>
  wd.execAsync<T>(
    s,
    "const done = arguments[arguments.length - 1]; window.__TAURI_INTERNALS__.invoke(arguments[0], arguments[1]).then(done, (e) => done({ error: e }));",
    [cmd, args],
  );
const snap = () => invoke<Snapshot>("get_snapshot");
const cal = () => invoke<CalendarView>("calendar_state");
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
const textOf = (css: string) =>
  wd.exec<string>(s, "return document.querySelector(arguments[0])?.textContent ?? ''", [css]);
const count = (css: string) =>
  wd.exec<number>(s, "return document.querySelectorAll(arguments[0]).length", [css]);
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
  await wd.keys(s, wd.KEY.Escape);
  await waitFor("panel closed", async () => !(await panelOpen()));
}

async function showSurface(name: "today" | "history") {
  await wd.click(s, `[data-name="${name}"]`);
  await waitFor(`${name} visible`, () => visible(`.${name}:not([data-hidden])`));
}

async function addTask(title: string) {
  await wd.type(s, ".qa input", title);
  await wd.click(s, ".qa .add");
  await waitFor(`task ${title}`, async () => (await snap()).tasks.some((t) => t.title === title));
}

const titles = async () =>
  (await snap()).tasks
    .filter((t) => !t.title.startsWith("__"))
    .map((t) => t.title)
    .sort();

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

const iso = (ms: number) => new Date(ms).toISOString();
const quarter = (ms: number) => Math.ceil(ms / (15 * MIN)) * 15 * MIN;
const localDay = (ms: number) => {
  const d = new Date(ms);
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
};

// Fixtures: fake Clerk (4555), the real sync service, fake Google (4557). Every request counted.
const clerk = startFakeClerk(4555);
const google = startFakeGoogle(4557);
const store = new SyncStore();
const handler = createHandler(
  store,
  clerkVerifier({ apiUrl: clerk.apiUrl, secretKey: clerk.secret }),
);
const syncLog: string[] = [];
let service: ReturnType<typeof Bun.serve> | null = null;
const serviceUp = () => {
  service = Bun.serve({
    port: SYNC_PORT,
    hostname: "127.0.0.1",
    fetch: (req) => {
      syncLog.push(`${req.method} ${new URL(req.url).pathname}`);
      return handler(req);
    },
  });
};
const serviceDown = () => {
  service?.stop(true);
  service = null;
};
const syncUrl = `http://127.0.0.1:${SYNC_PORT}`;

/** Another computer signed in to the same account, talking to the service directly. */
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
  const push = async (ops: unknown[]) =>
    (
      await fetch(`${syncUrl}/v1/push`, {
        method: "POST",
        headers: { ...auth, "content-type": "application/json" },
        body: JSON.stringify({ deviceId: "windows-pc", ops }),
      })
    ).ok;
  return {
    all,
    async count(kind: string) {
      return (await all()).filter((r) => r.kind === kind).length;
    },
    /** A finished 5-min break on its own, recorded on Windows. */
    async finishBreak(start: number) {
      const hlc = `${String(Date.now()).padStart(13, "0")}-0000-windows-pc`;
      return push([
        {
          opId: crypto.randomUUID(),
          kind: "break",
          id: crypto.randomUUID(),
          fields: {
            core: {
              v: {
                deviceId: "windows-pc",
                afterSessionId: null,
                startedAt: start,
                deadline: start + 5 * MIN,
                endedAt: start + 5 * MIN,
              },
              hlc,
            },
          },
        },
      ]);
    },
    /** A finished 25-min untitled Pomodoro and its 5-min break, recorded on Windows. */
    async finishPomodoro(start: number) {
      const hlc = `${String(Date.now()).padStart(13, "0")}-0000-windows-pc`;
      const sessionId = crypto.randomUUID();
      const end = start + 25 * MIN;
      return push([
        {
          opId: crypto.randomUUID(),
          kind: "session",
          id: sessionId,
          fields: {
            core: {
              v: {
                deviceId: "windows-pc",
                category: "General",
                startedAt: start,
                endedAt: end,
                outcome: "completed",
                creditedAt: end,
                creditDay: localDay(end),
                segments: [{ taskId: null, start, end }],
                gap: null,
              },
              hlc,
            },
          },
        },
        {
          opId: crypto.randomUUID(),
          kind: "break",
          id: crypto.randomUUID(),
          fields: {
            core: {
              v: {
                deviceId: "windows-pc",
                afterSessionId: sessionId,
                startedAt: end,
                deadline: end + 5 * MIN,
                endedAt: end + 5 * MIN,
              },
              hlc,
            },
          },
        },
      ]);
    },
  };
}

async function signIn(sub: string, email: string) {
  clerk.user = { sub, email };
  await openPanel(".acct-trigger");
  await wd.click(s, ".panel .btn.solid");
  await waitFor(`${sub} signed in`, async () => (await authState()).status === "signedIn", 15_000);
  await closePanel();
  await waitFor("calendar follows the account", async () => (await cal()).status !== "signedOut");
}

async function signOut() {
  await openPanel(".acct-trigger");
  await wd.click(s, ".panel .sign-out");
  await waitFor("signed out", async () => (await authState()).status === "signedOut");
  await closePanel();
  await waitFor("calendar signed out", async () => (await cal()).status === "signedOut");
}

async function connectCalendar() {
  await openPanel(".cal-trigger");
  await wd.click(s, ".panel .cal-connect");
  await waitFor("calendar connected", async () => (await cal()).fetchedAtMs !== null, 15_000);
  await closePanel();
}

/** One linked or untitled focus to 0:00, then the full break from Start break. */
async function pomodoro() {
  await advance(25 * MIN + 1000);
  await waitFor("focus over", async () => (await snap()).phase === "focusOver");
  await invoke("start_break");
  await waitFor("break", async () => (await snap()).phase === "break");
  await wd.keys(s, wd.KEY.Escape);
  await advance(5 * MIN + 1000);
  await waitFor("break over", async () => (await snap()).phase === "breakOver");
}

const fullEnv = {
  WORK_TIME_CLERK_ISSUER: clerk.issuer,
  WORK_TIME_CLERK_CLIENT_ID: "client_e2e",
  WORK_TIME_E2E_FAKE_BROWSER: "1",
  WORK_TIME_SYNC_URL: syncUrl,
  WORK_TIME_GOOGLE_CLIENT_ID: "gcal_client_e2e",
  WORK_TIME_GOOGLE_STANDIN_URL: google.base,
};

try {
  // --- No external configuration at all: every Phase 1 provider says so, the timer still runs.
  await launch();
  // Keep every step, and the other computer's sessions 3–5 h earlier, inside one local day.
  {
    const nowMs = (await snap()).nowMs;
    const d = new Date(nowMs);
    if (d.getHours() < 6 || d.getHours() >= 18) {
      const target = new Date(nowMs);
      if (d.getHours() >= 18) target.setDate(target.getDate() + 1);
      target.setHours(9, 0, 0, 0);
      await advance(target.getTime() - nowMs);
    }
  }
  const a0 = await authState();
  const c0 = await cal();
  const s0 = await syncState();
  check(
    "with no Clerk, sync or Google config, sign-in, sync and Calendar say they aren't set up",
    a0.status === "unconfigured" && c0.status === "unavailable" && s0.state !== "synced",
    `${a0.status} / ${c0.status} / ${s0.state}`,
  );
  await addTask("Local only task");
  await invoke("start_focus", { args: { taskId: null } });
  await advance(10 * MIN);
  check("the timer runs without any provider", (await snap()).phase === "focus");
  await shot("p1-01-unconfigured-focus");
  await invoke("finish");
  await waitFor("finished", async () => (await snap()).phase !== "focus");
  check(
    "a partial without providers still records 10 minutes",
    (await snap()).today.focusMs >= 10 * MIN,
  );

  // --- Everything configured, signed out: no Clerk, sync or Google traffic at all.
  extraEnv = fullEnv;
  serviceUp();
  await kill();
  offsetMs += 5_000;
  await launch();
  const googleBefore = google.log.length;
  const syncBefore = syncLog.length;
  await advance(6 * MIN);
  await sleep(2000);
  check(
    "signed out, the app makes no sync or Google calls (US-121)",
    google.log.length === googleBefore && syncLog.length === syncBefore,
    `${google.log.slice(googleBefore)} ${syncLog.slice(syncBefore)}`,
  );
  check(
    "signed out, Today asks for a Work Time sign-in before Calendar",
    (await cal()).status === "signedOut" && (await syncState()).state === "off",
  );

  // --- Ana signs in, keeps her signed-out work separate, connects Calendar.
  await signIn("user_ana", "ana@example.com");
  if ((await syncState()).mergeOffer) await invoke("sync_merge_local", { args: { accept: false } });
  await addTask("Write spec");
  const now = (await snap()).nowMs;
  const t1 = quarter(now + 2 * H);
  google.events = [
    {
      id: "review",
      summary: "Design review",
      status: "confirmed",
      eventType: "default",
      start: { dateTime: iso(t1) },
      end: { dateTime: iso(t1 + 30 * MIN) },
      attendees: [
        { email: "ana.work@example.com", self: true, responseStatus: "accepted" },
        { email: "budi@example.com", responseStatus: "accepted" },
      ],
    },
  ];
  await connectCalendar();
  check(
    "Calendar connects for the signed-in account and shows the meeting",
    (await cal()).meetings.map((m) => m.title).join() === "Design review",
  );

  // A full Pomodoro on the task, with the quiet +5 reminder and badge in between.
  const spec = (await snap()).tasks.find((t) => t.title === "Write spec")?.id ?? "";
  await invoke("start_focus", { args: { taskId: spec } });
  await advance(25 * MIN + 1000);
  await waitFor("focus over", async () => (await snap()).phase === "focusOver");
  await advance(5 * MIN + 1000);
  await waitFor("badge", async () => (await snap()).badge);
  check("+5 after the deadline the badge shows while sync and Calendar run (US-109)", true);
  await invoke("start_break");
  await waitFor("break", async () => (await snap()).phase === "break");
  check("Start break clears the badge", !(await snap()).badge);
  await wd.keys(s, wd.KEY.Escape);
  await advance(5 * MIN + 1000);
  await waitFor("break over", async () => (await snap()).phase === "breakOver");
  const anaToday = await snap();
  const specTask = anaToday.tasks.find((t) => t.id === spec);
  check(
    "one Pomodoro, 25 focus minutes; the meeting earns nothing",
    anaToday.today.pomodoros === 1 &&
      specTask?.pomodoros === 1 &&
      anaToday.today.focusMs === 25 * MIN,
    `${anaToday.today.pomodoros} ${anaToday.today.focusMs}`,
  );
  await invoke("water_log", { args: { kind: "drank", nudgeId: null } });
  check("Ana logs a drink; the timer is untouched", (await snap()).water.drinksToday === 1);
  await shot("p1-02-ana-today-calendar");

  // Upload: the service holds the session and break exactly once.
  await syncNow();
  const anaWin = otherComputer("user_ana", "ana@example.com");
  check(
    "sync uploads the finished session and break once",
    (await anaWin.count("session")) === 1 && (await anaWin.count("break")) === 1,
    `${await anaWin.count("session")} sessions / ${await anaWin.count("break")} breaks`,
  );
  check(
    "the drink reaches the service once (TRD §6.3 water logs)",
    (await anaWin.count("water")) === 1,
    await anaWin.count("water"),
  );
  await syncNow();
  check(
    "a second sync uploads nothing again",
    (await anaWin.count("session")) === 1 && (await anaWin.count("water")) === 1,
  );

  // History open while the other computer's work arrives: it refreshes without leaving the view.
  const today = localDay((await snap()).nowMs);
  await showSurface("history");
  await waitFor(
    "own focus listed",
    async () => (await count('.tl-entry[data-kind="focus"]')) === 1,
  );
  await shot("p1-03-history-before-pull");
  check(
    "the other computer's session and break are accepted",
    await anaWin.finishPomodoro((await snap()).nowMs - 3 * H),
  );
  await syncNow();
  await waitFor(
    "History shows the pulled session without a view switch",
    async () =>
      (await count('.tl-entry[data-kind="focus"]')) === 2 &&
      (await count('.tl-entry[data-kind="break"]')) === 2,
    10_000,
  );
  const hist = await historyFor(today);
  check(
    "History lists both computers' sessions once, Pomodoros 2, focus 50m, break 10m (US-119)",
    hist.selected.pomodoros === 2 &&
      hist.selected.focusMs === 50 * MIN &&
      hist.selected.breakMs === 10 * MIN &&
      hist.selected.entries.filter((e) => !e.thisDevice).length === 2,
    JSON.stringify({
      p: hist.selected.pomodoros,
      f: hist.selected.focusMs,
      b: hist.selected.breakMs,
    }),
  );
  check(
    "the History screen labels the other computer's entries",
    (await textOf(".history")).toLowerCase().includes("other"),
    await textOf(".tl-entry .tl-meta"),
  );
  // A pulled break changes neither today's focus nor its Pomodoros; History must still refresh.
  check(
    "the other computer's lone break is accepted",
    await anaWin.finishBreak((await snap()).nowMs - 5 * H),
  );
  await syncNow();
  await waitFor(
    "History shows a pulled break without a view switch",
    async () => (await count('.tl-entry[data-kind="break"]')) === 3,
    10_000,
  ).then(
    () => check("History refreshes after a sync that only adds a break", true),
    async () =>
      check(
        "History refreshes after a sync that only adds a break",
        false,
        `${await count('.tl-entry[data-kind="break"]')} breaks on screen, engine has ${
          (await historyFor(today)).selected.entries.filter((e) => e.kind === "break").length
        }`,
      ),
  );
  await shot("p1-04-history-after-pull");
  check(
    "pulled credit counts once in today's header too",
    (await snap()).today.pomodoros === 2,
    (await snap()).today.pomodoros,
  );
  await syncNow();
  check("pulling again doesn't double the credit", (await snap()).today.pomodoros === 2);

  // --- Account switch: Ben sees none of Ana's tasks, sessions, History or Calendar.
  await showSurface("today");
  // Unsent drafts belong to the account that typed them.
  await wd.type(s, ".qa input", "Ana private draft");
  await wd.click(s, '[data-name="scene"]');
  await waitFor("scene visible", () => visible(".scene:not([data-hidden])"));
  await wd.type(s, ".slip input", "Ana scene draft");
  await showSurface("today");
  const anaRefresh = google.refreshTokens.at(-1) ?? "x";
  await signOut();
  await waitFor("Ana's Calendar grant revoked", async () => google.revoked.includes(anaRefresh));
  const googleAtSignOut = google.log.length;
  await signIn("user_ben", "ben@example.com");
  await syncNow();
  const benHist = await historyFor(today);
  check(
    "account B: no tasks, no Pomodoros, empty History, Calendar not connected",
    (await titles()).length === 0 &&
      (await snap()).today.pomodoros === 0 &&
      benHist.selected.entries.length === 0 &&
      (await cal()).status === "notConnected" &&
      (await cal()).meetings.length === 0,
    `${await titles()} / ${benHist.selected.entries.length} / ${(await cal()).status}`,
  );
  check("account B sees none of Ana's drinks", (await snap()).water.drinksToday === 0);
  const drafts = await wd.exec<string[]>(
    s,
    "return [...document.querySelectorAll('.qa input, .slip input')].map((i) => i.value)",
  );
  check(
    "account B sees none of Ana's unsent Today or Scene drafts",
    drafts.length === 2 && drafts.every((v) => v === ""),
    JSON.stringify(drafts),
  );
  await advance(6 * MIN);
  await sleep(1500);
  check("account B without Calendar makes no Google calls", google.log.length === googleAtSignOut);
  await showSurface("history");
  await waitFor("B history empty", async () => (await count(".tl-entry")) === 0);
  await shot("p1-05-ben-history-empty");
  await showSurface("today");
  await addTask("Ben's task");
  await syncNow();
  const ben = otherComputer("user_ben", "ben@example.com");
  check(
    "B's sync holds only B's data",
    (await ben.count("session")) === 0 &&
      (await ben.all()).filter((r) => r.kind === "task").length === 1,
  );
  await signOut();

  // --- Back to Ana with a fresh copy: everything restored once, Calendar asks again.
  clerk.user = { sub: "user_ana", email: "ana@example.com" };
  await openPanel(".acct-trigger");
  await wd.click(s, ".panel .btn.solid");
  await waitFor("ana back", async () => (await authState()).status === "signedIn", 15_000);
  await closePanel();
  await syncNow();
  const back = await snap();
  const backHist = await historyFor(today);
  check(
    "back on A: tasks, Pomodoros and History are A's, once each",
    JSON.stringify(await titles()) === JSON.stringify(["Write spec"]) &&
      back.today.pomodoros === 2 &&
      backHist.selected.entries.filter((e) => e.kind === "focus").length === 2 &&
      back.tasks.find((t) => t.title === "Write spec")?.pomodoros === 1,
    `${await titles()} p=${back.today.pomodoros} focus=${backHist.selected.entries.length}`,
  );
  check(
    "Ana's drinks are still hers on this computer",
    (await snap()).water.drinksToday === 1,
    (await snap()).water.drinksToday,
  );
  check(
    "A's revoked Calendar connection is not reused",
    (await cal()).status === "notConnected" && (await cal()).email === null,
  );
  await connectCalendar();
  check("A reconnects Calendar and sees the meeting again", (await cal()).meetings.length === 1);

  // --- Offline: the timer still works, work queues, Calendar keeps its last list.
  serviceDown();
  google.offline = true;
  await invoke("start_focus", { args: { taskId: null } });
  await pomodoro();
  await invoke("sync_now");
  await waitFor("offline", async () => (await syncState()).state === "offline", 20_000);
  await advance(5 * MIN + 1000);
  await waitFor("calendar stale", async () => (await cal()).stale);
  check(
    "offline: the Pomodoro still counts, sync waits, Calendar shows its last list",
    (await snap()).today.pomodoros === 3 &&
      (await syncState()).pending > 0 &&
      (await cal()).meetings.length === 1,
    `p=${(await snap()).today.pomodoros} pending=${(await syncState()).pending}`,
  );
  await openPanel(".acct-trigger");
  await shot("p1-06-offline-account");
  await closePanel();
  serviceUp();
  google.offline = false;
  await syncNow();
  check(
    "reconnecting uploads the offline session once",
    (await anaWin.count("session")) === 3,
    await anaWin.count("session"),
  );
  await shot("p1-07-ana-reconnected");

  // --- Delete this computer's copy, then sign back in: everything returns exactly once.
  const before = await snap();
  const beforeHist = await historyFor(today);
  const effort = (x: Snapshot) =>
    JSON.stringify(x.tasks.map((t) => [t.title, t.pomodoros, t.focusMs, t.partialMs]).sort());
  await openPanel(".acct-trigger");
  await wd.click(s, ".panel .panel-link:not(.sync-now-link)");
  await waitFor("delete confirm", () => visible(".panel .btn.danger"));
  await wd.click(s, ".panel .btn.danger");
  await waitFor("deleted", async () => (await authState()).status === "signedOut");
  check(
    "after deleting this computer's copy, none of Ana's work is shown",
    !(await titles()).includes("Write spec") && (await snap()).water.drinksToday === 0,
    `${await titles()} drinks=${(await snap()).water.drinksToday}`,
  );
  await wd.click(s, ".panel .btn.solid");
  await waitFor("ana restored", async () => (await authState()).status === "signedIn", 15_000);
  await closePanel();
  await waitFor(
    "restored from sync",
    async () => (await snap()).today.pomodoros === before.today.pomodoros,
    20_000,
  );
  await syncNow();
  const after = await snap();
  const afterHist = await historyFor(today);
  check(
    "restore brings back every task, Pomodoro, History entry (same device labels) and drink once",
    effort(after) === effort(before) &&
      after.today.pomodoros === before.today.pomodoros &&
      after.today.focusMs === before.today.focusMs &&
      JSON.stringify(afterHist.selected.entries.map((e) => [e.id, e.thisDevice]).sort()) ===
        JSON.stringify(beforeHist.selected.entries.map((e) => [e.id, e.thisDevice]).sort()) &&
      afterHist.selected.breakMs === beforeHist.selected.breakMs &&
      after.water.drinksToday === before.water.drinksToday,
    `p=${after.today.pomodoros}/${before.today.pomodoros} entries=${afterHist.selected.entries.length}/${beforeHist.selected.entries.length} drinks=${after.water.drinksToday}/${before.water.drinksToday}`,
  );
  check(
    "the restore uploads nothing new",
    (await anaWin.count("session")) === 3 && (await anaWin.count("water")) === 1,
  );
  await showSurface("history");
  await shot("p1-08-history-after-restore");
} catch (e) {
  check("flow completed", false, e instanceof Error ? e.message : e);
  try {
    await shot("zz-failure");
  } catch {}
} finally {
  await kill().catch(() => undefined);
  serviceDown();
  google.stop();
  clerk.stop();
  writeFileSync(join(screensDir, "results.json"), JSON.stringify(results, null, 2));
  const failed = results.filter((x) => !x.ok).length;
  console.log(`\n${results.length - failed}/${results.length} checks passed`);
  process.exit(failed === 0 ? 0 : 1);
}
