/**
 * Real-flow check for desktop notifications (NAU-395) on the built Tauri app (e2e-clock
 * feature) through tauri-driver: the real engine, the real notification plugin and, on Linux,
 * the freedesktop notification service on the session bus.
 * Usage: bun e2e/notifications.ts <app binary> <data dir> <screens dir> <notify log>
 * Run it inside `dbus-run-session` with a notification server (for example dunst) and
 * `dbus-monitor` writing the Notify calls to <notify log>. Linux delivery proves the app's
 * path to the OS; macOS and Windows delivery and permission prompts need native machines.
 */
import { Database } from "bun:sqlite";
import { mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { Subprocess } from "bun";
import type { NotifyView, Snapshot } from "../src/lib/types";
import * as wd from "./webdriver";

const [app, dataDir, screensDir, notifyLog] = process.argv.slice(2);
if (!app || !dataDir || !screensDir || !notifyLog)
  throw new Error("usage: notifications.ts <app> <data dir> <screens dir> <notify log>");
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
  await wd.execAsync(
    s,
    "const done = arguments[arguments.length - 1]; document.fonts.ready.then(() => done(true));",
  );
  await sleep(700);
  writeFileSync(join(screensDir as string, `${name}__window__after.png`), await wd.screenshot(s));
}

const dbPath = () => join(dataDir as string, "profiles", "local", "work-time.db");
function rows(sql: string, ...params: string[]): Record<string, string | number>[] {
  const db = new Database(dbPath(), { readonly: true });
  try {
    return db.query(sql).all(...params) as Record<string, string | number>[];
  } finally {
    db.close();
  }
}
const resultOf = (key: string) =>
  rows("SELECT result FROM notifications WHERE key = ?", key)[0]?.result ?? null;
const keysLike = (prefix: string) =>
  rows(
    "SELECT key, result FROM notifications WHERE key LIKE ? ORDER BY attempted_at",
    `${prefix}%`,
  );

/** Notify calls the session bus carried, by summary (title). */
function delivered(title: string): number {
  const log = readFileSync(notifyLog as string, "utf8");
  return log.split(`string "${title}"`).length - 1;
}

/** WebKitWebDriver reports the popover's controls as not interactable mid-transition. */
const jsClick = (css: string) => wd.exec(s, "document.querySelector(arguments[0]).click()", [css]);

const PANEL = '[data-slot="popover-content"].panel';
async function openPanel() {
  await waitFor("notifications panel", async () => {
    if ((await wd.findAll(s, PANEL)).length === 0)
      await wd.exec(s, "document.querySelector('button[aria-label^=\"Notifications\"]').click()");
    await sleep(300);
    return (await wd.findAll(s, PANEL)).length > 0;
  });
  await sleep(400);
}
async function closePanel() {
  await wd.keys(s, wd.KEY.Escape);
  await sleep(300);
}
const switchOn = () =>
  wd.exec<boolean>(
    s,
    "return document.querySelector('.notify-settings [data-slot=\"switch\"]')?.getAttribute('aria-checked') === 'true'",
  );
const prefsFile = () =>
  JSON.parse(readFileSync(join(dataDir as string, "notifications.json"), "utf8"));

try {
  await launch();

  // 1. Signed out, notifications are on by default and the panel reports the OS truthfully.
  await openPanel();
  const status = await wd.exec<string>(
    s,
    "return document.querySelector(arguments[0])?.textContent ?? ''",
    [`${PANEL} [role="status"]`],
  );
  check("switch on by default, no sign-in needed", await switchOn());
  check(
    "Linux has no permission API and the panel says so instead of claiming access",
    status === "This system has no notification permission Work Time can read.",
    status,
  );
  const view = await invoke<NotifyView>("notifications_state");
  check(
    "state: on, unknown, no prompt offered",
    view.enabled && view.permission === "unknown" && !view.canRequest,
    JSON.stringify(view),
  );
  await shot("notifications-panel-on");
  await closePanel();

  // 2. A full cycle reaches the OS once per moment.
  await invoke("start_focus", { args: { taskId: null, category: null } });
  await sleep(600);
  const session1 = (await snap()).sessionId as string;
  check(
    "focus start: one OS alert",
    resultOf(`focus-start:${session1}`) === "sent" && delivered("Focus started") === 1,
    `${resultOf(`focus-start:${session1}`)} / ${delivered("Focus started")}`,
  );

  await invoke("pause");
  await invoke("resume");
  await sleep(400);
  check("pause and resume add no alert", delivered("Focus started") === 1);

  await advance(25 * MIN);
  check(
    "focus done: one OS alert",
    resultOf(`focus-done:${session1}`) === "sent" && delivered("Focus done") === 1,
  );
  await advance(6 * MIN);
  check(
    "+5 quiet reminder: one OS alert",
    resultOf(`remind:${session1}`) === "sent" && delivered("Still outside the cycle") === 1,
  );
  await advance(10 * MIN);
  check("no repeat reminder", delivered("Still outside the cycle") === 1);
  check("badge still shows", (await snap()).badge === true);

  await invoke("start_break");
  await sleep(600);
  const brk = keysLike("break-start:");
  check(
    "manual break start: one alert, water folded in",
    brk.length === 1 &&
      brk[0]?.result === "sent" &&
      delivered("Break started · time for water") === 1 &&
      delivered("Time for water") === 0,
    JSON.stringify(brk),
  );
  await advance(5 * MIN + 2_000);
  check(
    "break over: one OS alert",
    delivered("Break over") === 1 && keysLike("break-over:")[0]?.result === "sent",
  );

  // 3. Turned off from the panel: saved on this computer, nothing reaches the OS, recorded off.
  await openPanel();
  await jsClick('.notify-settings [data-slot="switch"]');
  await waitFor("switch off", async () => !(await switchOn()));
  check("off is saved beside the profiles", prefsFile().enabled === false);
  await shot("notifications-panel-off");
  await closePanel();
  await invoke("start_focus", { args: { taskId: null, category: null } });
  await sleep(600);
  const session2 = (await snap()).sessionId as string;
  check(
    "off: the start is recorded off and not sent",
    resultOf(`focus-start:${session2}`) === "off" && delivered("Focus started") === 1,
  );
  await invoke("finish");

  // 4. Off survives a relaunch; turning on never replays the alert that was off.
  await kill();
  await launch();
  await openPanel();
  check("off after relaunch", !(await switchOn()));
  await jsClick('.notify-settings [data-slot="switch"]');
  await waitFor("switch on", switchOn);
  check("on is saved", prefsFile().enabled === true);
  await closePanel();
  await sleep(1500);
  check("turning on replays nothing", delivered("Focus started") === 1);

  // 5. Timed water reminders: one alert per card, none stacked.
  await invoke("water_settings", {
    args: { enabled: true, intervalMin: 60, target: null, timedMin: 30 },
  });
  await advance(31 * MIN);
  check(
    "timed water: one OS alert",
    delivered("Time for water") === 1 && keysLike("water:").length === 1,
    JSON.stringify(keysLike("water:")),
  );
  await advance(60 * MIN);
  check("an unanswered card never stacks", delivered("Time for water") === 1);

  // 6. Send a test through the same path.
  await openPanel();
  await wd.click(s, ".notify-acts button");
  await sleep(1500);
  check("Send a test reaches the OS", delivered("Notifications are on") === 1);
  await closePanel();
} catch (e) {
  check("flow completed", false, e instanceof Error ? e.message : e);
  await shot("notifications-failure").catch(() => undefined);
} finally {
  await kill().catch(() => undefined);
  writeFileSync(
    join(screensDir as string, "notifications-results.json"),
    JSON.stringify(results, null, 2),
  );
  const failed = results.filter((r) => !r.ok).length;
  console.log(`${results.length - failed}/${results.length} checks passed`);
  process.exit(failed ? 1 : 0);
}
