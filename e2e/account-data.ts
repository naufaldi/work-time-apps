/**
 * Export and account deletion (NAU-154, US-121/130/131) in the real app, against a local fake
 * Clerk and the real sync service in this process. No real account, Clerk or server is used.
 * Usage: bun e2e/account-data.ts <app binary> <data dir> <screens dir> [--before]
 * --before stops after the screens that exist on the baseline build.
 */
import { mkdirSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { Subprocess } from "bun";
import type { AuthView, HistoryWeek, Snapshot, SyncView } from "../src/lib/types";
import { createHandler } from "../sync-service/server";
import { SyncStore } from "../sync-service/store";
import { clerkVerifier } from "../sync-service/verify";
import { startFakeClerk } from "./fake-clerk";
import * as wd from "./webdriver";

const args = process.argv.slice(2);
const before = args.includes("--before");
const [app, dataDir, screensDir] = args.filter((a) => !a.startsWith("--"));
if (!app || !dataDir || !screensDir)
  throw new Error("usage: account-data.ts <app> <data dir> <screens dir> [--before]");
rmSync(dataDir, { recursive: true, force: true });
mkdirSync(dataDir, { recursive: true });
mkdirSync(screensDir, { recursive: true });
const xdgConfig = `${dataDir}-xdg`;
const downloads = `${dataDir}-downloads`;
for (const d of [xdgConfig, downloads]) {
  rmSync(d, { recursive: true, force: true });
  mkdirSync(d, { recursive: true });
}
writeFileSync(join(xdgConfig, "user-dirs.dirs"), `XDG_DOWNLOAD_DIR="${downloads}"\n`);

const MIN = 60_000;
const PORT = 4444;
const SYNC_PORT = 4578;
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

const clerk = startFakeClerk(4575);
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

async function launch() {
  driver = Bun.spawn(["tauri-driver", "--port", String(PORT)], {
    env: {
      ...process.env,
      XDG_CONFIG_HOME: xdgConfig,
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
  await waitFor("app rendered", async () => (await wd.findAll(s, ".upnext")).length > 0);
}

async function kill() {
  await wd.close(s);
  driver?.kill();
  await driver?.exited;
  driver = null;
  await sleep(500);
}

type Fail = { error: { code: string; message: string } };
const invoke = <T>(cmd: string, a: unknown = {}) =>
  wd.execAsync<T>(
    s,
    "const done = arguments[arguments.length - 1]; window.__TAURI_INTERNALS__.invoke(arguments[0], arguments[1]).then(done, (e) => done({ error: e }));",
    [cmd, a],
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
const textOf = (css: string) =>
  wd.exec<string>(s, "return document.querySelector(arguments[0])?.textContent ?? ''", [css]);
const disabled = (css: string) =>
  wd.exec<boolean>(s, "return !!document.querySelector(arguments[0])?.disabled", [css]);
const panelOpen = () => visible('[data-slot="popover-content"]');

async function openPanel() {
  await waitFor("account panel", async () => {
    if (!(await panelOpen())) await wd.click(s, ".acct-trigger").catch(() => undefined);
    await sleep(300);
    return panelOpen();
  });
}

async function closePanel() {
  if (!(await panelOpen())) return;
  await wd.keys(s, wd.KEY.Escape);
  await waitFor("panel closed", async () => !(await panelOpen()));
}

async function addTask(title: string) {
  await wd.type(s, ".qa input", title);
  await wd.click(s, ".qa .add");
  await waitFor(`task ${title}`, async () => (await snap()).tasks.some((t) => t.title === title));
}

const titles = async () => (await snap()).tasks.map((t) => t.title).sort();

async function signIn(sub: string, email: string) {
  clerk.user = { sub, email };
  await openPanel();
  await wd.click(s, ".panel .btn.solid");
  await waitFor(`${sub} signed in`, async () => (await authState()).status === "signedIn", 15_000);
  if ((await syncState()).mergeOffer) await invoke("sync_merge_local", { args: { accept: false } });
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

/** One focus to 0:00 on the current task, then the full break. */
async function pomodoro(taskId: string | null) {
  await invoke("start_focus", { args: { taskId } });
  await advance(25 * MIN + 1000);
  await waitFor("focus over", async () => (await snap()).phase === "focusOver");
  await invoke("start_break");
  await waitFor("break", async () => (await snap()).phase === "break");
  await wd.keys(s, wd.KEY.Escape);
  await advance(5 * MIN + 1000);
  await waitFor("break over", async () => (await snap()).phase === "breakOver");
}

const taskId = async (title: string) =>
  (await snap()).tasks.find((t) => t.title === title)?.id ?? null;

const serverCount = (account: string) =>
  store.db
    .query<{ n: number }, [string]>("SELECT COUNT(*) AS n FROM records WHERE account_id = ?")
    .get(account)?.n ?? 0;

/** Another computer of the same account, talking to the service directly at a known epoch. */
function otherComputer(sub: string, email: string, epoch: number) {
  const token = clerk.mint({ sub, email }).access_token;
  const auth = { authorization: `Bearer ${token}`, "content-type": "application/json" };
  const hlc = () => `${String(Date.now()).padStart(13, "0")}-0000-other-pc`;
  return {
    push: async (title: string) =>
      (
        await fetch(`${syncUrl}/v1/push`, {
          method: "POST",
          headers: auth,
          body: JSON.stringify({
            epoch,
            ops: [
              {
                opId: crypto.randomUUID(),
                kind: "task",
                id: crypto.randomUUID(),
                fields: {
                  title: { v: title, hlc: hlc() },
                  created_at: { v: Date.now(), hlc: hlc() },
                  deleted: { v: false, hlc: hlc() },
                },
              },
            ],
          }),
        })
      ).status,
    pull: async () =>
      (await fetch(`${syncUrl}/v1/changes?after=0&epoch=${epoch}`, { headers: auth })).status,
    deleteAccount: async () =>
      (
        await fetch(`${syncUrl}/v1/account/delete`, {
          method: "POST",
          headers: auth,
          body: JSON.stringify({ epoch, requestId: crypto.randomUUID().replaceAll("-", "") }),
        })
      ).status,
  };
}

const exported = () => readdirSync(downloads).filter((f) => !f.startsWith("."));

async function exportFile(kind: "csv" | "json") {
  const known = new Set(exported());
  await wd.click(s, `.panel .export-${kind}`);
  await waitFor(`${kind} saved`, async () => exported().some((f) => !known.has(f)));
  await waitFor("export message", async () =>
    (await textOf(".panel .export-msg")).includes("Saved"),
  );
  const name = exported().find((f) => !known.has(f)) as string;
  return { name, text: readFileSync(join(downloads, name), "utf8") };
}

function csvRows(text: string): string[][] {
  const rows: string[][] = [];
  let row: string[] = [];
  let cell = "";
  let quoted = false;
  const t = text.replace(/^\uFEFF/, "");
  for (let i = 0; i < t.length; i++) {
    const c = t[i];
    if (quoted) {
      if (c === '"' && t[i + 1] === '"') {
        cell += '"';
        i++;
      } else if (c === '"') quoted = false;
      else cell += c;
    } else if (c === '"') quoted = true;
    else if (c === ",") {
      row.push(cell);
      cell = "";
    } else if (c === "\n") {
      row.push(cell);
      rows.push(row);
      row = [];
      cell = "";
    } else if (c !== "\r") cell += c;
  }
  if (cell || row.length) rows.push([...row, cell]);
  return rows;
}

const profiles = () => readdirSync(join(dataDir, "profiles")).sort();

try {
  serviceUp();
  await launch();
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
  const today = (() => {
    const d = new Date(Date.now() + offsetMs);
    return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
  })();

  // --- Signed out: this computer's own work.
  await addTask('Local draft, "v1"');
  await pomodoro(await taskId('Local draft, "v1"'));
  await addTask("=SUM(A1:A9)");
  await invoke("start_focus", { args: { taskId: await taskId("=SUM(A1:A9)") } });
  await advance(10 * MIN);
  await invoke("finish");
  await waitFor("partial", async () => (await snap()).phase !== "focus");

  // --- A focus that switches to-do mid-run (NAU-154): each to-do keeps its own minutes.
  await addTask("Split first");
  await addTask("Split second");
  const splitFirst = await taskId("Split first");
  const splitSecond = await taskId("Split second");
  // 10 minutes on the first to-do, then the running focus is linked to the second and runs to
  // 0:00, so the Pomodoro belongs to the second.
  await invoke("start_focus", { args: { taskId: splitFirst } });
  await advance(10 * MIN);
  await invoke("start_focus", { args: { taskId: splitSecond } });
  await advance(15 * MIN + 1000);
  await waitFor("split focus over", async () => (await snap()).phase === "focusOver");
  await invoke("start_break");
  await waitFor("break", async () => (await snap()).phase === "break");
  await wd.keys(s, wd.KEY.Escape);
  await advance(5 * MIN + 1000);
  await waitFor("break over", async () => (await snap()).phase === "breakOver");
  // A partial one: 6 minutes on the second to-do, 4 on the first, stopped early.
  await invoke("start_focus", { args: { taskId: splitSecond } });
  await advance(6 * MIN);
  await invoke("start_focus", { args: { taskId: splitFirst } });
  await advance(4 * MIN);
  await invoke("finish");
  await waitFor("idle", async () => (await snap()).phase === "idle");

  await openPanel();
  await shot("account-signed-out");

  if (!before) {
    // --- Export signed out: CSV and JSON add up to History, formulas are neutralised.
    const csv = await exportFile("csv");
    await shot("account-export-done");
    const rows = csvRows(csv.text);
    const hist = (await historyFor(today)).selected;
    const sum = (kind: string) =>
      rows
        .slice(1)
        .filter((r) => r[0] === today && r[1] === kind)
        .reduce((a, r) => a + Number(r[4]), 0);
    check(
      "signed-out CSV adds up to History (focus, break, Pomodoros)",
      Math.abs(sum("focus") - hist.focusMs / MIN) < 0.05 &&
        Math.abs(sum("break") - hist.breakMs / MIN) < 0.05 &&
        rows.slice(1).reduce((a, r) => a + Number(r[6]), 0) === hist.pomodoros,
      `focus ${sum("focus")} vs ${hist.focusMs / MIN}, pomodoros ${hist.pomodoros}`,
    );
    check(
      "CSV keeps commas and quotes and neutralises a formula title",
      rows.some((r) => r[7] === 'Local draft, "v1"') && rows.some((r) => r[7] === "'=SUM(A1:A9)"),
      rows.map((r) => r[7]).join("|"),
    );
    const json = await exportFile("json");
    const doc = JSON.parse(json.text);
    const day = doc.days.find((d: { date: string }) => d.date === today);
    check(
      "signed-out JSON day totals equal History exactly",
      day?.focusMs === hist.focusMs &&
        day?.breakMs === hist.breakMs &&
        day?.pomodoros === hist.pomodoros,
      JSON.stringify(day),
    );
    check("a second export never overwrites the first", exported().length === 2, exported().join());

    // --- NAU-154: the split focuses are exported per to-do, and each to-do's CSV minutes and
    // Pomodoros equal the effort Today shows for it.
    const effort = (await snap()).tasks;
    const perTask = new Map<string, { minutes: number; pomodoros: number }>();
    for (const r of rows.slice(1)) {
      if (r[1] !== "focus") continue;
      const cur = perTask.get(r[7] as string) ?? { minutes: 0, pomodoros: 0 };
      cur.minutes += Number(r[4]);
      cur.pomodoros += Number(r[6]);
      perTask.set(r[7] as string, cur);
    }
    // A title a spreadsheet would run is written with a leading apostrophe (checked above).
    const cellFor = (title: string) => (/^[=+\-@\t\r]/.test(title) ? `'${title}` : title);
    check(
      "each to-do's CSV minutes and Pomodoros equal Today's per-to-do effort",
      effort.length === 4 &&
        effort.every((t) => {
          const c = perTask.get(cellFor(t.title));
          return (
            c !== undefined &&
            Math.abs(c.minutes - t.focusMs / MIN) < 0.05 &&
            c.pomodoros === t.pomodoros
          );
        }),
      effort
        .map((t) => {
          const c = perTask.get(cellFor(t.title));
          return `${t.title}: ${c?.minutes ?? 0} vs ${t.focusMs / MIN} min, ${c?.pomodoros ?? 0} vs ${t.pomodoros} pomodoros`;
        })
        .join("; "),
    );
    const splitRows = rows
      .slice(1)
      .filter((r) => r[1] === "focus" && (r[7] === "Split first" || r[7] === "Split second"));
    const completedSplit = splitRows.filter((r) => r[5] === "completed");
    const partialSplit = splitRows.filter((r) => r[5] === "partial");
    const splitDetail = splitRows.map((r) => `${r[5]} ${r[7]} ${r[4]} p${r[6]}`).join(" | ");
    check(
      "the completed split focus has a row per to-do, with the Pomodoro on the one it finished on",
      completedSplit.length === 2 &&
        completedSplit.find((r) => r[7] === "Split first")?.[6] === "0" &&
        completedSplit.find((r) => r[7] === "Split second")?.[6] === "1",
      splitDetail,
    );
    check(
      "the partial split focus has a row per to-do and no Pomodoro",
      partialSplit.length === 2 && partialSplit.every((r) => r[6] === "0"),
      splitDetail,
    );
    const splitEntry = (await historyFor(today)).selected.entries.find(
      (e) => e.kind === "focus" && e.outcome === "completed" && e.taskTitle === "Split second",
    );
    const splitSession = doc.sessions.find((x: { id: string }) => x.id === splitEntry?.id);
    check(
      "the JSON's taskTime gives each to-do of the split focus its own time",
      splitSession?.taskTime?.length === 2 &&
        splitSession.taskTime[0].task === "Split first" &&
        splitSession.taskTime[0].taskId === splitFirst &&
        Math.abs(splitSession.taskTime[0].focusMs / MIN - 10) < 0.5 &&
        splitSession.taskTime[1].task === "Split second" &&
        splitSession.taskTime[1].taskId === splitSecond &&
        Math.abs(splitSession.taskTime[1].focusMs / MIN - 15) < 0.5,
      JSON.stringify(splitSession?.taskTime),
    );
    check(
      "every session's taskTime adds up to its own focus",
      doc.sessions.every(
        (x: { taskTime?: { focusMs: number }[]; focusMs: number }) =>
          Array.isArray(x.taskTime) && x.taskTime.reduce((a, t) => a + t.focusMs, 0) === x.focusMs,
      ),
      doc.sessions.map((x: { taskTime?: unknown }) => JSON.stringify(x.taskTime)).join(" "),
    );
  }
  await closePanel();

  // --- Ana signs in and syncs her own work.
  await signIn("user_ana", "ana@example.com");
  await closePanel();
  await addTask("Ana plan");
  await pomodoro(await taskId("Ana plan"));
  await syncNow();
  await openPanel();
  await shot("account-signed-in");
  if (before) throw new Error("before-only run done");

  // --- Ana's export: only her work, no identity or secrets.
  const anaCsv = await exportFile("csv");
  const anaRows = csvRows(anaCsv.text);
  const anaHist = (await historyFor(today)).selected;
  const anaSum = (kind: string) =>
    anaRows
      .slice(1)
      .filter((r) => r[0] === today && r[1] === kind)
      .reduce((a, r) => a + Number(r[4]), 0);
  check(
    "signed-in CSV adds up to History (focus, break, Pomodoros)",
    Math.abs(anaSum("focus") - anaHist.focusMs / MIN) < 0.05 &&
      Math.abs(anaSum("break") - anaHist.breakMs / MIN) < 0.05 &&
      anaRows.slice(1).reduce((a, r) => a + Number(r[6]), 0) === anaHist.pomodoros,
    `focus ${anaSum("focus")} vs ${anaHist.focusMs / MIN}, pomodoros ${anaHist.pomodoros}`,
  );
  const anaJson = await exportFile("json");
  const anaDoc = JSON.parse(anaJson.text);
  const anaDay = anaDoc.days.find((d: { date: string }) => d.date === today);
  check(
    "signed-in JSON day totals equal History exactly",
    anaDay?.focusMs === anaHist.focusMs &&
      anaDay?.breakMs === anaHist.breakMs &&
      anaDay?.pomodoros === anaHist.pomodoros,
    JSON.stringify(anaDay),
  );
  const anaCsvAgain = await exportFile("csv");
  check(
    "exporting CSV twice saves two files and never overwrites the first",
    anaCsvAgain.name !== anaCsv.name &&
      anaCsvAgain.text === anaCsv.text &&
      exported().includes(anaCsv.name) &&
      exported().includes(anaCsvAgain.name),
    `${anaCsv.name} and ${anaCsvAgain.name}`,
  );
  check(
    "Ana's export holds her work and none of the signed-out profile's",
    anaJson.text.includes("Ana plan") && !anaJson.text.includes("Local draft"),
  );
  check(
    "the export carries no account id, email, token or device id",
    !/user_ana|ana@example\.com|at_[0-9a-f]{16}|rt_[0-9a-f]{16}|deviceId|device_id|sync_epoch/.test(
      anaJson.text,
    ),
  );
  await closePanel();

  // --- History edits and a deleted to-do (SESS-18 final, AC2/AC3): the export follows the
  // latest link, carries the category, and never names a to-do that was deleted.
  await addTask("Linked later");
  await addTask("Secret plan");
  const linkedLater = await taskId("Linked later");
  const secretPlan = await taskId("Secret plan");
  await invoke("start_focus", { args: { taskId: null } });
  await advance(10 * MIN);
  await invoke("finish");
  await waitFor("idle", async () => (await snap()).phase === "idle");
  const edited = (await historyFor(today)).selected;
  const first = edited.entries.find((e) => e.kind === "focus" && e.taskTitle === "Ana plan");
  const second = edited.entries.filter((e) => e.kind === "focus").at(-1);
  if (!first || !second) throw new Error("the two sessions are not in History");
  await invoke("link_session", { args: { sessionId: first.id, taskId: linkedLater } });
  await invoke("set_session_category", { args: { sessionId: first.id, category: "Study" } });
  await invoke("link_session", { args: { sessionId: second.id, taskId: secretPlan } });
  await invoke("set_session_category", { args: { sessionId: second.id, category: "Deep work" } });
  const beforeDelete = (await historyFor(today)).selected;
  await invoke("task_delete", { args: { taskId: secretPlan } });
  const refusedLink = await invoke<Fail>("link_session", {
    args: { sessionId: second.id, taskId: secretPlan },
  });
  const afterDelete = (await historyFor(today)).selected;
  const untitled = afterDelete.entries.find((e) => e.id === second.id);
  check(
    "a link to a deleted to-do is refused; its session reads untitled with the same totals",
    refusedLink.error?.message?.includes("no longer exists") === true &&
      untitled?.taskId === null &&
      untitled?.taskTitle === null &&
      afterDelete.focusMs === beforeDelete.focusMs &&
      afterDelete.pomodoros === beforeDelete.pomodoros &&
      afterDelete.entries.length === beforeDelete.entries.length,
    `${JSON.stringify(refusedLink)} ${JSON.stringify(untitled)}`,
  );
  await openPanel();
  const editCsv = await exportFile("csv");
  const editJson = await exportFile("json");
  await shot("account-export-after-edits");
  const editRows = csvRows(editCsv.text);
  const editHist = (await historyFor(today)).selected;
  const editSum = (kind: string, category?: string) =>
    editRows
      .slice(1)
      .filter(
        (r) => r[0] === today && r[1] === kind && (category === undefined || r[8] === category),
      )
      .reduce((a, r) => a + Number(r[4]), 0);
  check(
    "after the edits the CSV still adds up to History (focus, break, Pomodoros)",
    Math.abs(editSum("focus") - editHist.focusMs / MIN) < 0.05 &&
      Math.abs(editSum("break") - editHist.breakMs / MIN) < 0.05 &&
      editRows.slice(1).reduce((a, r) => a + Number(r[6]), 0) === editHist.pomodoros,
    `focus ${editSum("focus")} vs ${editHist.focusMs / MIN}, pomodoros ${editHist.pomodoros}`,
  );
  const csvKinds = new Set(editRows.slice(1).map((r) => `${r[8]}|${r[1]}`));
  check(
    "the CSV's minutes by category equal History's By category",
    editHist.categories.every((c) => Math.abs(editSum(c.kind, c.name) - c.ms / MIN) < 0.05) &&
      csvKinds.size === editHist.categories.length,
    editHist.categories
      .map((c) => `${c.name} ${editSum(c.kind, c.name)} vs ${c.ms / MIN}`)
      .join("; "),
  );
  const editDoc = JSON.parse(editJson.text);
  const byCategory = new Map<string, number>();
  for (const x of editDoc.sessions) {
    byCategory.set(x.category, (byCategory.get(x.category) ?? 0) + x.focusMs);
  }
  const jsonFirst = editDoc.sessions.find((x: { id: string }) => x.id === first.id);
  const jsonSecond = editDoc.sessions.find((x: { id: string }) => x.id === second.id);
  check(
    "the JSON's focus by category equals History's, and the relinked session is under its latest to-do",
    editHist.categories
      .filter((c) => c.kind === "focus")
      .every((c) => byCategory.get(c.name) === c.ms) &&
      jsonFirst?.task === "Linked later" &&
      jsonFirst?.category === "Study" &&
      editRows.some((r) => r[7] === "Linked later" && r[8] === "Study"),
    `${JSON.stringify([...byCategory])} ${JSON.stringify(jsonFirst?.task)}`,
  );
  check(
    "neither export names the deleted to-do, by title or by id",
    !editCsv.text.includes("Secret plan") &&
      !editJson.text.includes("Secret plan") &&
      !editCsv.text.includes(secretPlan as string) &&
      !editJson.text.includes(secretPlan as string) &&
      jsonSecond?.task === null &&
      jsonSecond?.segments.every((g: { taskId: string | null }) => g.taskId === null) === true &&
      !editDoc.tasks.some((t: { id: string }) => t.id === secretPlan) &&
      editRows.some((r) => r[8] === "Deep work" && r[7] === ""),
    `${editCsv.name} ${editJson.name}`,
  );
  await closePanel();
  await syncNow();

  // Cara exists only on the server, to prove deletion is scoped.
  const cara = otherComputer("user_cara", "cara@example.com", 0);
  check("another account's data is on the service", (await cara.push("Cara's notes")) === 200);
  const anaWin = otherComputer("user_ana", "ana@example.com", 0);
  check("Ana's Windows PC syncs at epoch 0", (await anaWin.push("From Windows")) === 200);
  await syncNow();
  const anaOnServer = serverCount("user_ana");

  // --- Offline: delete fails safely and nothing changes.
  serviceDown();
  await addTask("Unsynced idea");
  await openPanel();
  await wd.click(s, ".panel .delete-account-link");
  await waitFor("delete confirm", () => visible(".panel .delete-account-input"));
  check(
    "the confirmation counts the unsynced change and asks to type delete",
    (await textOf(".panel .delete-account-confirm")).includes("1 change") &&
      (await disabled(".panel .delete-account-go")),
    await textOf(".panel .delete-account-confirm"),
  );
  await wd.type(s, ".panel .delete-account-input", "delete");
  await shot("account-delete-confirm");
  const phaseBefore = (await snap()).phase;
  await wd.click(s, ".panel .delete-account-go");
  await waitFor("offline error", async () =>
    (await textOf(".panel .delete-account-error")).includes("Nothing was deleted"),
  );
  await shot("account-delete-offline");
  check(
    "offline: still signed in as Ana, every to-do and the timer unchanged, profile kept",
    (await authState()).status === "signedIn" &&
      (await titles()).join() ===
        ["Ana plan", "From Windows", "Linked later", "Unsynced idea"].join() &&
      (await snap()).phase === phaseBefore &&
      profiles().some((p) => p.startsWith("acct-user_ana")),
    `${(await authState()).status} ${await titles()} ${profiles()}`,
  );
  await closePanel();

  // --- During a focus the action is refused.
  await invoke("start_focus", { args: { taskId: null } });
  const refused = await invoke<Fail>("account_delete", { args: { confirmedPending: 0 } });
  check(
    "deleting during a focus is refused (P18)",
    refused.error?.message?.includes("Finish or stop the focus first") === true,
    JSON.stringify(refused),
  );
  await openPanel();
  check(
    "the Delete account link is disabled during a focus",
    await disabled(".panel .delete-account-link"),
  );
  await closePanel();
  await invoke("finish");
  await waitFor("idle", async () => (await snap()).phase !== "focus");

  // --- Online: the account is deleted on the service and this computer.
  serviceUp();
  await syncNow();
  const revokedBefore = clerk.revoked.length;
  // The count the person confirmed is checked again in Rust, before anything is sent.
  const onServerBefore = serverCount("user_ana");
  const wrong = await invoke<Fail>("account_delete", { args: { confirmedPending: 99 } });
  check(
    "a deletion whose confirmed count no longer matches is refused before anything is sent",
    wrong.error?.message?.includes("Something changed on this computer since you confirmed") ===
      true &&
      serverCount("user_ana") === onServerBefore &&
      (await authState()).status === "signedIn",
    JSON.stringify(wrong),
  );
  await openPanel();
  await wd.click(s, ".panel .delete-account-link");
  await waitFor("delete confirm", () => visible(".panel .delete-account-input"));
  await wd.type(s, ".panel .delete-account-input", "delete");
  await wd.click(s, ".panel .delete-account-go");
  await waitFor("signed out", async () => (await authState()).status === "signedOut", 15_000);
  await shot("account-deleted");
  check(
    "the service holds nothing for Ana, and Cara's data is untouched",
    anaOnServer > 0 && serverCount("user_ana") === 0 && serverCount("user_cara") === 1,
    `ana ${anaOnServer}→${serverCount("user_ana")} cara ${serverCount("user_cara")}`,
  );
  check(
    "Ana's profile left this computer; the signed-out work stays",
    !profiles().some((p) => p.startsWith("acct-user_ana")) &&
      (await titles()).includes('Local draft, "v1"'),
    `${profiles()} ${await titles()}`,
  );
  check("the Clerk session was revoked", clerk.revoked.length > revokedBefore);
  check(
    "the panel says the account was deleted",
    (await textOf(".panel")).includes("deleted from the sync service and this computer"),
  );
  await closePanel();

  // --- Ana's Windows PC still on the old epoch can't bring anything back.
  check(
    "a stale computer's upload and download are refused after the delete",
    (await anaWin.push("Resurrected")) === 410 && (await anaWin.pull()) === 410,
  );
  check("the service still holds nothing for Ana", serverCount("user_ana") === 0);

  // --- Signing in again as Ana starts fresh.
  await signIn("user_ana", "ana@example.com");
  await syncNow();
  check(
    "signing in again shows none of the deleted work",
    !(await titles()).some((t) => ["Ana plan", "From Windows", "Unsynced idea"].includes(t)),
    await titles(),
  );
  await openPanel();
  await wd.click(s, ".panel .sign-out");
  await waitFor("signed out", async () => (await authState()).status === "signedOut");
  await closePanel();

  // --- Ben: his account is deleted from another computer while this one has unsynced work.
  await signIn("user_ben", "ben@example.com");
  await closePanel();
  await addTask("Ben notes");
  await syncNow();
  const benOther = otherComputer("user_ben", "ben@example.com", 0);
  check("Ben deletes his account on another computer", (await benOther.deleteAccount()) === 200);
  await addTask("Ben offline idea");
  await invoke("sync_now");
  await waitFor("deleted state", async () => (await syncState()).state === "deleted", 20_000);
  await invoke("sync_now");
  await sleep(1500);
  check(
    "this computer stops syncing and uploads nothing back",
    (await syncState()).state === "deleted" && serverCount("user_ben") === 0,
    `${(await syncState()).state} ${serverCount("user_ben")}`,
  );
  check(
    "its own work stays on this computer",
    (await titles()).join() === ["Ben notes", "Ben offline idea"].join(),
  );
  await openPanel();
  await shot("account-deleted-elsewhere");
  check(
    "the panel says the account was deleted and offers export and removing the copy",
    (await textOf(".panel")).includes("This account was deleted") &&
      (await visible(".panel .export-json")) &&
      !(await visible(".panel .delete-account-link")),
  );
  const benJson = await exportFile("json");
  check("Ben can still export his unsynced work", benJson.text.includes("Ben offline idea"));
  check(
    "Ben's export holds none of Ana's work",
    !benJson.text.includes("Ana plan") && !benJson.text.includes("From Windows"),
    benJson.name,
  );
  await wd.click(s, ".panel .panel-link:not(.sync-now-link)");
  await waitFor("delete copy confirm", () => visible(".panel .btn.danger"));
  await wd.click(s, ".panel .btn.danger");
  await waitFor("ben signed out", async () => (await authState()).status === "signedOut");
  check(
    "removing this computer's copy signs out and leaves nothing of Ben here or on the service",
    !profiles().some((p) => p.startsWith("acct-user_ben")) && serverCount("user_ben") === 0,
    profiles(),
  );
  await closePanel();

  // --- Restart: nothing comes back.
  await kill();
  offsetMs += 5_000;
  await launch();
  check(
    "after a restart the app is signed out with only the signed-out work",
    (await authState()).status === "signedOut" &&
      (await titles()).every((t) => !t.startsWith("Ana") && !t.startsWith("Ben")),
    await titles(),
  );
} catch (e) {
  const done = e instanceof Error && e.message === "before-only run done";
  if (!done) {
    check("flow completed", false, e instanceof Error ? e.message : e);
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
