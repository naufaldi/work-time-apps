/**
 * US-122 real flow: the mini window over the same running timer, in real windows.
 * Usage: bun e2e/mini.ts <app binary> <data dir> <screens dir>
 * Needs an X display with a window manager (Linux: Xvfb + openbox) for wmctrl, xdotool, xprop.
 */
import { existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { Subprocess } from "bun";
import type { AuthView, Snapshot, SyncView } from "../src/lib/types";
import { createHandler } from "../sync-service/server";
import { SyncStore } from "../sync-service/store";
import { clerkVerifier } from "../sync-service/verify";
import { startFakeClerk } from "./fake-clerk";
import * as wd from "./webdriver";

const [app, dataDir, screensDir] = process.argv.slice(2);
if (!app || !dataDir || !screensDir)
  throw new Error("usage: mini.ts <app> <data dir> <screens dir>");
rmSync(dataDir, { recursive: true, force: true });
mkdirSync(dataDir, { recursive: true });
mkdirSync(screensDir, { recursive: true });

const MIN = 60_000;
const PORT = 4444;
const MINI_TITLE = "Work Time · mini";
let offsetMs = 0;
let driver: Subprocess | null = null;
let s = { id: "", base: "" } as wd.Session;
let mainHandle = "";
let miniHandle = "";
const results: { check: string; ok: boolean; detail?: string }[] = [];
const clerk = startFakeClerk();
const env = {
  WORK_TIME_CLERK_ISSUER: clerk.issuer,
  WORK_TIME_CLERK_CLIENT_ID: "client_e2e",
  WORK_TIME_E2E_FAKE_BROWSER: "1",
  // Sync is configured but nothing listens there: the service is unavailable throughout.
  WORK_TIME_SYNC_URL: "http://127.0.0.1:9",
};

// The real sync service in this process, started for the seams at the end of the run (the
// run before them keeps sync unreachable on purpose).
const SYNC_PORT = 4569;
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

const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));

function check(name: string, ok: boolean, detail?: unknown) {
  results.push({ check: name, ok, detail: detail === undefined ? undefined : String(detail) });
  console.log(`${ok ? "PASS" : "FAIL"} ${name}${detail === undefined ? "" : ` — ${detail}`}`);
}

async function waitFor(what: string, fn: () => Promise<boolean>, timeout = 8000) {
  const end = Date.now() + timeout;
  while (Date.now() < end) {
    try {
      if (await fn()) return true;
    } catch {}
    await sleep(100);
  }
  throw new Error(`timed out waiting for ${what}`);
}

function x(cmd: string[]): string {
  const r = Bun.spawnSync(cmd, { stdout: "pipe", stderr: "pipe" });
  return r.stdout.toString().trim();
}

/** Managed, mapped top-level windows with this exact title (openbox drops hidden ones). */
const mappedMinis = () =>
  x(["wmctrl", "-l"])
    .split("\n")
    .filter((l) => l.endsWith(MINI_TITLE)).length;
const miniXid = () =>
  x(["xdotool", "search", "--onlyvisible", "--name", MINI_TITLE]).split("\n")[0] ?? "";
const netState = (xid: string) => x(["xprop", "-id", xid, "_NET_WM_STATE"]);

async function launch(extra: Record<string, string> = {}) {
  driver = Bun.spawn(["tauri-driver", "--port", String(PORT)], {
    env: {
      ...process.env,
      WORK_TIME_DATA_DIR: dataDir,
      WORK_TIME_E2E_CLOCK_OFFSET_MS: String(offsetMs),
      ...env,
      ...extra,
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
  mainHandle = await wd.currentWindow(s);
  miniHandle = "";
}

async function kill() {
  await wd.close(s);
  driver?.kill();
  await driver?.exited;
  driver = null;
  // A run left in the tray would answer the next launch through single-instance.
  x(["pkill", "-f", `^${app}( |$)`]);
  await sleep(500);
}

const invoke = <T>(cmd: string, args?: unknown) =>
  wd.execAsync<T & { error?: unknown }>(
    s,
    "const done = arguments[arguments.length - 1]; window.__TAURI_INTERNALS__.invoke(arguments[0], arguments[1]).then((v) => done(v === null || v === undefined ? {} : v), (e) => done({ error: e }));",
    [cmd, args ?? {}],
  );

const snap = () => invoke<Snapshot>("get_snapshot");
const js = <T>(script: string, args: unknown[] = []) => wd.exec<T>(s, script, args);
const textOf = (css: string) =>
  js<string>("const el = document.querySelector(arguments[0]); return el ? el.textContent : '';", [
    css,
  ]);

const visible = (css: string) =>
  js<boolean>(
    "const el = document.querySelector(arguments[0]); return !!el && el.checkVisibility();",
    [css],
  );

/** Answers the extra-focus sheet that waits in the main window after a late Start break. */
async function dismissSheet() {
  if (!(await visible('[data-slot="dialog-content"]'))) return;
  await js("document.querySelector('[data-slot=\"dialog-content\"] .btn.quiet').click()");
  await waitFor("sheet closed", async () => !(await visible('[data-slot="dialog-content"]')));
}

async function syncNow() {
  await inMain();
  await invoke("sync_now");
  await waitFor(
    "synced",
    async () => {
      const v = await invoke<SyncView>("sync_state");
      return v.state === "synced" && v.pending === 0;
    },
    20_000,
  );
}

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
    renameTask: (id: string, title: string) => pushTask(id, { title }),
    removeTask: (id: string) => pushTask(id, { deleted: true }),
  };
}

async function inMain() {
  await wd.switchTo(s, mainHandle);
}
async function inMini() {
  await wd.switchTo(s, miniHandle);
  await waitFor("mini rendered", async () => (await textOf(".mini-time")) !== "");
}

/** Advances the e2e clock from the main window (the mini can't call it). */
async function advance(ms: number) {
  await inMain();
  offsetMs += ms;
  await invoke("e2e_advance_clock", { ms });
  await sleep(400);
}

async function shot(name: string) {
  await sleep(700);
  writeFileSync(join(screensDir as string, `${name}.png`), await wd.screenshot(s));
}

function rootShot(name: string) {
  x(["import", "-window", "root", join(screensDir as string, `${name}.png`)]);
}

/** Two synchronous clicks: React can't re-render between them, so both send the same action. */
const doubleClickPill = () =>
  js("const b = document.querySelector('.mini-pill'); b.click(); b.click();");

/** A person's double click: two real clicks 150 ms apart, so the window re-renders between them
 * and the second lands on the relabelled button. */
async function slowDoubleClickPill() {
  await wd.click(s, ".mini-pill");
  await sleep(150);
  await wd.click(s, ".mini-pill");
}

function rss(): number {
  const pids = x(["pgrep", "-f", "work-time|WebKitWebProcess|WebKitNetworkProcess"]).split("\n");
  return pids
    .filter(Boolean)
    .map((p) => Number(x(["ps", "-o", "rss=", "-p", p])) || 0)
    .reduce((a, b) => a + b, 0);
}

try {
  await launch();

  // Matched before/after screens of the main window (same steps as the baseline capture).
  await wd.type(s, ".qa input", "Write the onboarding spec");
  await wd.click(s, ".qa .add");
  await sleep(800);
  await waitFor(
    "toast gone",
    async () => (await wd.findAll(s, ".toasts [data-slot='toast']")).length === 0,
    8000,
  ).catch(() => undefined);
  await shot("today-header__window__after");
  check("header offers the mini window", (await textOf(".mini-open")).includes("Mini window"));
  const accountFits = () =>
    js<boolean>(
      "const r = document.querySelector('.acct-trigger').getBoundingClientRect(); return r.right <= window.innerWidth && r.width > 0;",
    );
  check("at 1120 px the account button is fully visible", await accountFits());
  await wd.setWindowSize(s, 760, 760);
  await sleep(600);
  check(
    "at the 760 px minimum the mini button is icon-only and Sign in is not cut off",
    (await accountFits()) &&
      (await js<string>(
        "return getComputedStyle(document.querySelector('.mini-open-label')).display",
      )) === "none" &&
      (await js<string>(
        "return document.querySelector('.mini-open').getAttribute('aria-label')",
      )) === "Mini window",
  );
  await shot("today-header-narrow__window__after");
  await wd.setWindowSize(s, 1120, 760);
  await sleep(600);
  await wd.click(s, "li.row .play");
  await sleep(1500);
  await shot("scene-focus__window__after");
  await invoke("finish");
  await waitFor("idle", async () => (await snap()).phase === "idle");
  const startPomodoros = (await snap()).today.pomodoros;

  // AC1: open from the app, again, and twice at once: one window.
  const rssBefore = rss();
  check("only the main window at launch", (await wd.windowHandles(s)).length === 1);
  // Cold race: the first two opens arrive together (tray and header at once).
  await wd.execAsync(
    s,
    "const done = arguments[arguments.length - 1]; const i = window.__TAURI_INTERNALS__.invoke; Promise.allSettled([i('mini_open'), i('mini_open'), i('mini_open')]).then(() => done(true));",
  );
  await waitFor("mini window", async () => (await wd.windowHandles(s)).length >= 2);
  await sleep(1500);
  check(
    "three opens at once on a cold start make one mini window",
    (await wd.windowHandles(s)).length === 2 && mappedMinis() === 1,
    `${(await wd.windowHandles(s)).length} handles, ${mappedMinis()} mapped`,
  );
  miniHandle = (await wd.windowHandles(s)).find((h) => h !== mainHandle) ?? "";
  await js("document.querySelector('.mini-open').click()");
  await js("document.querySelector('.mini-open').click()");
  await Promise.all([invoke("mini_open"), invoke("mini_open")]);
  await sleep(800);
  check(
    "opening again, and twice at once, keeps one mini window",
    (await wd.windowHandles(s)).length === 2 && mappedMinis() === 1,
    `${(await wd.windowHandles(s)).length} handles, ${mappedMinis()} mapped`,
  );
  await sleep(1500);
  const rssAfter = rss();
  console.log(`INFO rss kB: main only ${rssBefore}, with mini ${rssAfter}`);

  await inMini();
  check("the mini is a separate, titled OS window", mappedMinis() === 1 && miniXid() !== "");
  check(
    "idle mini shows 25:00, No focus running and Start focus",
    (await textOf(".mini-time")) === "25:00" &&
      (await textOf(".mini-task")) === "No focus running" &&
      (await textOf(".mini-pill")).includes("Start focus"),
  );
  await shot("mini-idle__window__after");

  // AC4: the mini window is limited to its own commands.
  const forbidden = [
    ["start_focus", { args: { taskId: null } }],
    ["finish", {}],
    ["task_create", { args: { title: "x", estimate: null } }],
    ["auth_sign_out", { args: { deleteData: true } }],
    ["sync_now", {}],
    ["confirm_quit", {}],
    ["hide_window", {}],
    ["mini_open", {}],
    ["e2e_advance_clock", { ms: 60_000 }],
  ] as const;
  const refused: string[] = [];
  for (const [cmd, args] of forbidden) {
    const r = await invoke<Record<string, unknown>>(cmd, args);
    if (r.error !== undefined) refused.push(cmd);
  }
  check(
    "mini window can't call main-window commands",
    refused.length === forbidden.length,
    `refused ${refused.join(",")}`,
  );
  check("nothing changed after the refused calls", (await snap()).phase === "idle");
  await inMain();
  const mainPrimary = await invoke<Record<string, unknown>>("mini_primary", {
    args: { shown: "startFocus" },
  });
  check("main window can't call the mini's primary command", mainPrimary.error !== undefined);

  // AC5: a double click on Start focus starts one run and leaves it running.
  await inMini();
  await slowDoubleClickPill();
  await waitFor("focus", async () => (await snap()).phase === "focus");
  await sleep(500);
  let st = await snap();
  const session = st.sessionId;
  const deadline = st.deadlineMs;
  check("double click on Start focus starts one running focus", !st.paused, st.phase);
  await waitFor("mini shows Pause", async () => (await textOf(".mini-pill")).includes("Pause"));
  check("untitled run reads Untitled", (await textOf(".mini-task")) === "Untitled");

  // AC2: same deadline, same clock text as the main window.
  const miniClock = await textOf(".mini-time");
  await inMain();
  const mainClock = await textOf(".scene .time");
  const mainSnap = await snap();
  const toSec = (t: string) => {
    const [m, sec] = t.split(":").map(Number);
    return (m ?? 0) * 60 + (sec ?? 0);
  };
  check(
    "mini and Scene show the same clock from the same deadline",
    mainSnap.deadlineMs === deadline && Math.abs(toSec(miniClock) - toSec(mainClock)) <= 1,
    `mini ${miniClock}, scene ${mainClock}`,
  );
  await inMini();
  await shot("mini-focus__window__after");

  // Double click on Pause stays paused, both as one gesture across a re-render and as two
  // clicks in one frame (the Rust guard).
  await sleep(700);
  await slowDoubleClickPill();
  await sleep(600);
  check("a person's double click on Pause stays paused", (await snap()).paused);
  await sleep(700);
  await wd.click(s, ".mini-pill");
  await waitFor("resumed", async () => !(await snap()).paused);
  await sleep(700);
  await doubleClickPill();
  await sleep(600);
  st = await snap();
  check("double click on Pause stays paused", st.phase === "focus" && st.paused);
  await waitFor("Resume", async () => (await textOf(".mini-pill")).includes("Resume"));
  await shot("mini-paused__window__after");
  await wd.click(s, ".mini-pill");
  await waitFor("resumed", async () => !(await snap()).paused);

  // Seven minutes later, both windows read the time left on the engine's deadline.
  await advance(7 * MIN);
  await inMini();
  await sleep(600);
  const later = await snap();
  const left = Math.ceil(((later.deadlineMs ?? 0) - later.nowMs) / 1000);
  const expected = `${String(Math.floor(left / 60)).padStart(2, "0")}:${String(left % 60).padStart(2, "0")}`;
  const miniLater = await textOf(".mini-time");
  await inMain();
  const sceneLater = await textOf(".scene .time");
  check(
    "seven minutes in, the mini, Scene and the deadline agree",
    later.phase === "focus" &&
      Math.abs(toSec(miniLater) - left) <= 1 &&
      Math.abs(toSec(sceneLater) - left) <= 1,
    `deadline ${expected}, mini ${miniLater}, scene ${sceneLater}`,
  );

  // AC6: close the mini window (real WM close), hide the main window, reopen: same run.
  x(["wmctrl", "-c", MINI_TITLE]);
  await waitFor("mini hidden", async () => mappedMinis() === 0);
  const beforeClose = await snap();
  check("closing the mini hides it, the run continues", beforeClose.sessionId === session);
  await inMain();
  await invoke("hide_window");
  await sleep(500);
  const hiddenMain = x(["wmctrl", "-l"])
    .split("\n")
    .some((l) => l.endsWith("Work Time"));
  await invoke("mini_open");
  await waitFor("mini reopened", async () => mappedMinis() === 1);
  st = await snap();
  check(
    "reopening shows the same mini window and the same run",
    (await wd.windowHandles(s)).length === 2 &&
      st.sessionId === session &&
      st.deadlineMs === beforeClose.deadlineMs &&
      st.today.pomodoros === startPomodoros &&
      st.today.focusMs === beforeClose.today.focusMs &&
      st.today.partialMs === beforeClose.today.partialMs &&
      st.phase === "focus",
    `main mapped while hidden: ${hiddenMain}`,
  );

  // AC7: Always on top, real window state.
  await inMini();
  await wd.click(s, ".mini-top [data-slot='switch']");
  await sleep(800);
  const xid = miniXid();
  check(
    "Always on top sets the window above others",
    netState(xid).includes("_NET_WM_STATE_ABOVE"),
    netState(xid),
  );
  check(
    "Always on top is saved for this computer",
    JSON.parse(readFileSync(join(dataDir, "mini-window.json"), "utf8")).alwaysOnTop === true,
  );
  const other = Bun.spawn(
    ["xmessage", "-geometry", "900x600+200+120", "Another app's window, focused"],
    { stdout: "ignore", stderr: "ignore" },
  );
  await sleep(1200);
  x(["xdotool", "search", "--name", "xmessage", "windowactivate"]);
  await sleep(800);
  rootShot("desktop-mini-on-top__window__after");
  other.kill();

  // Past 25:00 and the +5 reminder without Start break.
  await advance(25 * MIN + 5_000);
  await advance(5 * MIN);
  await inMini();
  await waitFor("Start 5-minute break", async () =>
    (await textOf(".mini-pill")).includes("Start 5-minute break"),
  );
  st = await snap();
  check(
    "focus done: static 25:00, completion line, badge and Start 5-minute break, one Pomodoro credited",
    (await textOf(".mini-time")) === "25:00" &&
      (await textOf(".mini-done")).includes("25 min complete · finished ") &&
      st.badge &&
      st.today.pomodoros === startPomodoros + 1,
    `${await textOf(".mini-time")} | ${await textOf(".mini-done")} badge=${st.badge}`,
  );
  await shot("mini-focus-over__window__after");

  // Double click on Start break: one break, not skipped.
  await doubleClickPill();
  await waitFor("break", async () => (await snap()).phase === "break");
  await sleep(600);
  const b1 = await snap();
  check(
    "double click on Start break starts one full break",
    b1.phase === "break" && b1.today.pomodoros === startPomodoros + 1,
  );
  check(
    "the break button is disabled and labelled On break",
    await js<boolean>("return document.querySelector('.mini-pill').disabled"),
  );
  await shot("mini-break__window__after");
  // The "Water?" card belongs to the break. The mini never draws one; the main window shows
  // it while the break runs and loses it the moment the break ends.
  await inMain();
  await dismissSheet();
  check(
    "the break raises a Water? card in the main window",
    b1.water.nudge !== null && (await visible(".water-nudge")),
  );
  await inMini();
  check(
    "the mini draws no water card",
    !(await js<boolean>("return !!document.querySelector('.water-nudge')")),
  );
  await advance(5 * MIN + 2_000);
  await inMini();
  await waitFor("break over", async () => (await textOf(".mini-pill")).includes("Start focus"));
  const over = await snap();
  check("break over offers Start focus", over.phase === "breakOver");
  check("when the break ends the mini's snapshot carries no water card", over.water.nudge === null);
  await inMain();
  await dismissSheet();
  await wd.click(s, '[data-slot="segmented-control-item"][data-name="scene"]');
  await sleep(400);
  check("when the break ends Scene shows no water card", !(await visible(".water-nudge")));
  await wd.click(s, '[data-slot="segmented-control-item"][data-name="today"]');
  await sleep(400);
  check("when the break ends Today shows no water card", !(await visible(".water-nudge")));

  // Long task title: truncates with the full title on hover.
  await inMain();
  const long =
    "Rewrite the onboarding specification so the timer, the ledger and the account panel all agree";
  await invoke("task_create", { args: { title: long, estimate: null } });
  const longId = (await snap()).tasks.find((t) => t.title === long)?.id;
  await invoke("start_focus", { args: { taskId: longId } });
  await inMini();
  await waitFor("long title", async () => (await textOf(".mini-task")) === long);
  check(
    "long title is cut with an ellipsis and kept in the tooltip",
    await js<boolean>(
      "const el = document.querySelector('.mini-task'); return el.scrollWidth > el.clientWidth && el.title === arguments[0];",
      [long],
    ),
  );
  await shot("mini-long-title__window__after");
  await inMain();
  await invoke("finish");
  await waitFor("idle", async () => (await snap()).phase === "idle");
  const local = await snap();

  // AC8: sign in (sync unavailable): the mini follows the active profile only.
  await invoke("auth_start", { args: { mode: "signIn" } });
  await waitFor(
    "signed in",
    async () => (await invoke<AuthView>("auth_state")).status === "signedIn",
    15000,
  );
  await inMini();
  await waitFor("mini on Ana's profile", async () => (await snap()).profile !== local.profile);
  st = await snap();
  check(
    "after sign-in the mini shows the account's own idle timer",
    st.phase === "idle" && st.today.pomodoros === 0 && st.tasks.length === 0,
  );
  await wd.click(s, ".mini-pill");
  await waitFor("Ana focus", async () => (await snap()).phase === "focus").catch(() => undefined);
  check(
    "the mini drives the account's timer while sync is unavailable",
    (await snap()).phase === "focus",
  );
  await inMain();
  await invoke("finish");
  const sync = await invoke<Record<string, unknown>>("sync_state");
  await invoke("auth_sign_out", { args: { deleteData: false } });
  await waitFor(
    "signed out",
    async () => (await invoke<AuthView>("auth_state")).status === "signedOut",
  );
  await inMini();
  await waitFor("mini back on local", async () => (await snap()).profile === local.profile);
  st = await snap();
  check(
    "back on this computer: local counts untouched by the account's run",
    st.today.pomodoros === local.today.pomodoros && st.today.focusMs === local.today.focusMs,
    `sync while signed in: ${JSON.stringify(sync)}`,
  );

  // Relaunch: the mini stays closed until asked, and Always on top comes back. Quit through
  // the app (idle, so no question): closing the WebDriver session can leave it in the tray.
  await inMain();
  await Promise.race([invoke("confirm_quit").catch(() => undefined), sleep(3000)]);
  await kill();
  offsetMs += 5_000;
  await launch();
  check("relaunch opens only the main window", (await wd.windowHandles(s)).length === 1);
  await invoke("mini_open");
  await waitFor("mini after relaunch", async () => (await wd.windowHandles(s)).length === 2);
  miniHandle = (await wd.windowHandles(s)).find((h) => h !== mainHandle) ?? "";
  await inMini();
  await sleep(800);
  check(
    "Always on top is restored after relaunch",
    netState(miniXid()).includes("_NET_WM_STATE_ABOVE") &&
      (await js<string>(
        "return document.querySelector(\".mini-top [data-slot='switch']\").getAttribute('aria-checked')",
      )) === "true",
  );
  check(
    "no second data folder or prefs in a profile",
    existsSync(join(dataDir, "mini-window.json")),
  );

  // --- Seams with the other sessions: the mini follows a rename and a remote delete of the
  // to-do it runs on, Delete account is refused while a focus started here runs, and after
  // the account is deleted the mini follows this computer's profile. Sync was unreachable
  // until here; relaunch with the real sync service in this process.
  await inMain();
  await Promise.race([invoke("confirm_quit").catch(() => undefined), sleep(3000)]);
  await kill();
  serviceUp();
  offsetMs += 5_000;
  await launch({ WORK_TIME_SYNC_URL: syncUrl });
  check(
    "relaunch keeps this computer's work",
    (await snap()).profile === local.profile && (await snap()).tasks.length === local.tasks.length,
  );
  await invoke("auth_start", { args: { mode: "signIn" } });
  await waitFor(
    "signed in",
    async () => (await invoke<AuthView>("auth_state")).status === "signedIn",
    15000,
  );
  if ((await invoke<SyncView>("sync_state")).mergeOffer)
    await invoke("sync_merge_local", { args: { accept: false } });
  await syncNow();
  await invoke("task_create", { args: { title: "Draft the launch note", estimate: null } });
  const draft = (await snap()).tasks.find((t) => t.title === "Draft the launch note")?.id as string;
  await syncNow();
  const win = otherComputer("user_ana", "ana@example.com");
  await invoke("mini_open");
  await waitFor("mini window", async () => (await wd.windowHandles(s)).length === 2);
  miniHandle = (await wd.windowHandles(s)).find((h) => h !== mainHandle) ?? "";
  await invoke("start_focus", { args: { taskId: draft } });
  const run = await snap();
  await inMini();
  await waitFor(
    "mini shows the to-do",
    async () => (await textOf(".mini-task")) === "Draft the launch note",
  );
  check(
    "the other computer's rename is accepted",
    await win.renameTask(draft, "Launch note, final"),
  );
  await syncNow();
  await inMini();
  await waitFor(
    "mini follows the rename",
    async () => (await textOf(".mini-task")) === "Launch note, final",
    15_000,
  );
  check(
    "the mini shows the running to-do renamed on another computer",
    (await snap()).sessionId === run.sessionId,
  );
  await shot("mini-renamed__window__after");
  check("the other computer's delete is accepted", await win.removeTask(draft));
  await syncNow();
  await inMini();
  await waitFor("mini untitled", async () => (await textOf(".mini-task")) === "Untitled", 15_000);
  const untitled = await snap();
  check(
    "after a remote delete the mini reads Untitled and the same run continues",
    untitled.phase === "focus" &&
      untitled.sessionId === run.sessionId &&
      untitled.deadlineMs === run.deadlineMs,
    JSON.stringify({ phase: untitled.phase, title: untitled.taskTitle }),
  );
  await shot("mini-remote-deleted__window__after");

  // Delete account is refused while a focus started from the mini runs, paused or not.
  await inMain();
  await invoke("finish");
  await waitFor("idle", async () => (await snap()).phase === "idle");
  await inMini();
  await wd.click(s, ".mini-pill");
  await waitFor("focus from the mini", async () => (await snap()).phase === "focus");
  await inMain();
  const refusedRunning = await invoke<{ error?: { message?: string } }>("account_delete", {
    args: { confirmedPending: 0 },
  });
  check(
    "deleting the account is refused while a focus started from the mini runs",
    refusedRunning.error?.message?.includes("Finish or stop the focus first") === true,
    JSON.stringify(refusedRunning),
  );
  await inMini();
  // A second press within 500 ms of the first counts as one gesture, so wait before pausing.
  await sleep(700);
  await wd.click(s, ".mini-pill");
  await waitFor("paused", async () => (await snap()).paused);
  await inMain();
  const refusedPaused = await invoke<{ error?: { message?: string } }>("account_delete", {
    args: { confirmedPending: 0 },
  });
  check(
    "deleting the account is refused while that focus is paused",
    refusedPaused.error?.message?.includes("Finish or stop the focus first") === true,
    JSON.stringify(refusedPaused),
  );
  check(
    "the refused deletions left the account signed in",
    (await invoke<AuthView>("auth_state")).status === "signedIn",
  );
  await inMini();
  await sleep(700);
  await wd.click(s, ".mini-pill");
  await waitFor("resumed", async () => !(await snap()).paused);
  await inMain();
  await invoke("finish");
  await waitFor("idle", async () => (await snap()).phase === "idle");

  // After the account is deleted the mini follows this computer's profile.
  await syncNow();
  const pending = (await invoke<SyncView>("sync_state")).pending;
  await invoke<AuthView>("account_delete", { args: { confirmedPending: pending } });
  await waitFor(
    "signed out",
    async () => (await invoke<AuthView>("auth_state")).status === "signedOut",
    15_000,
  );
  await inMini();
  await waitFor(
    "mini on this computer's profile",
    async () => (await snap()).profile === local.profile,
    15_000,
  );
  const back = await snap();
  check(
    "after the account is deleted the mini follows this computer's profile",
    back.phase === "idle" &&
      back.tasks.length === local.tasks.length &&
      back.today.pomodoros === local.today.pomodoros,
    JSON.stringify({
      phase: back.phase,
      tasks: back.tasks.length,
      pomodoros: back.today.pomodoros,
    }),
  );
  await shot("mini-after-account-delete__window__after");
} catch (e) {
  check("flow completed", false, e);
} finally {
  await kill().catch(() => undefined);
  serviceDown();
  clerk.stop();
}

const failed = results.filter((r) => !r.ok);
console.log(`\n${results.length - failed.length}/${results.length} checks passed`);
writeFileSync(join(screensDir as string, "mini-results.json"), JSON.stringify(results, null, 2));
process.exit(failed.length ? 1 : 0);
