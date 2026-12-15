/**
 * Real-flow check for NAU-28: read-only Google Calendar meetings in Today, against local
 * stand-ins for Google and Clerk. Drives the built Tauri app (e2e-clock feature).
 * Usage: bun e2e/calendar.ts <app binary> <data dir> <screens dir>
 */
import { existsSync, mkdirSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { Subprocess } from "bun";
import type { AuthView, CalendarView, Snapshot } from "../src/lib/types";
import { startFakeClerk } from "./fake-clerk";
import { startFakeGoogle } from "./fake-google";
import * as wd from "./webdriver";

const [app, dataDir, screensDir] = process.argv.slice(2);
if (!app || !dataDir || !screensDir)
  throw new Error("usage: calendar.ts <app> <data dir> <screens dir>");
rmSync(dataDir, { recursive: true, force: true });
mkdirSync(dataDir, { recursive: true });
mkdirSync(screensDir, { recursive: true });

const MIN = 60_000;
const H = 60 * MIN;
const PORT = 4444;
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

/** textContent: WebKitWebDriver's element text drops ellipsised (overflow: hidden) spans. */
const stripText = () =>
  wd.exec<string>(s, "return document.querySelector('.upnext')?.textContent ?? ''");

async function addTask(title: string) {
  await wd.type(s, ".qa input", title);
  await wd.click(s, ".qa .add");
  await waitFor(`task ${title}`, async () => (await snap()).tasks.some((t) => t.title === title));
}

const hhmm = (ms: number) => {
  const d = new Date(ms);
  return `${String(d.getHours()).padStart(2, "0")}:${String(d.getMinutes()).padStart(2, "0")}`;
};
const iso = (ms: number) => new Date(ms).toISOString();
const quarter = (ms: number) => Math.ceil(ms / (15 * MIN)) * 15 * MIN;
const me = { email: "ana.work@example.com", self: true, responseStatus: "accepted" };
const budi = { email: "budi@example.com", responseStatus: "accepted" };
function ev(id: string, title: string, start: number, end: number, extra: object = {}) {
  return {
    id,
    summary: title,
    status: "confirmed",
    eventType: "default",
    start: { dateTime: iso(start) },
    end: { dateTime: iso(end) },
    attendees: [me, budi],
    ...extra,
  };
}

const google = startFakeGoogle();
const clerk = startFakeClerk();
const googleEnv = {
  WORK_TIME_GOOGLE_CLIENT_ID: "gcal_client_e2e",
  WORK_TIME_GOOGLE_STANDIN_URL: google.base,
  WORK_TIME_E2E_FAKE_BROWSER: "1",
  WORK_TIME_CLERK_ISSUER: clerk.issuer,
  WORK_TIME_CLERK_CLIENT_ID: "client_e2e",
};
const profileDir = (prefix: string) => {
  const name = readdirSync(join(dataDir, "profiles")).find((n) => n.startsWith(prefix));
  if (!name) throw new Error(`no profile ${prefix}`);
  return join(dataDir, "profiles", name);
};
const googleCalls = () => google.log.length;

async function signIn(sub: string, email: string) {
  clerk.user = { sub, email };
  await openPanel(".acct-trigger");
  await wd.click(s, ".panel .btn.solid");
  await waitFor("signed in", async () => (await authState()).status === "signedIn", 15_000);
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
  await waitFor("connected", async () => (await cal()).fetchedAtMs !== null, 15_000);
  await closePanel();
}

try {
  // --- A build without a Google client id says so and offers nothing it can't do.
  await launch();
  await addTask("Write the onboarding spec");
  await addTask("Review the timer engine PR");
  let c = await cal();
  check(
    "unconfigured build reports Calendar isn't set up",
    c.status === "unavailable" && (await stripText()).includes("isn’t set up"),
  );
  await openPanel(".cal-trigger");
  check(
    "Connect is disabled without a client id",
    await wd.exec<boolean>(s, "return document.querySelector('.panel .cal-connect').disabled"),
  );
  await closePanel();
  await sleep(4500);
  await shot("calendar-unavailable");

  // --- Configured, signed out: Calendar needs a Work Time account and contacts nobody.
  extraEnv = { ...googleEnv };
  await kill();
  await launch();
  c = await cal();
  check(
    "signed out, Calendar asks for a Work Time sign-in first",
    c.status === "signedOut" && (await stripText()).includes("Sign in to connect Google Calendar"),
  );
  await sleep(1500);
  await shot("today-idle");
  let calls = googleCalls();
  await advance(6 * MIN);
  await sleep(1500);
  check("signed out, the app makes no Google calls", googleCalls() === calls, google.log.join(","));

  // --- Signed in: optional, not connected by default.
  await signIn("user_ana", "ana@example.com");
  await addTask("Write the onboarding spec");
  await addTask("Review the timer engine PR");
  const ana = profileDir("acct-user_ana");
  const anaCache = join(ana, "calendar-meetings.json");
  const anaConn = join(ana, "calendar-connection.json");
  check("signed in, Calendar starts not connected", (await cal()).status === "notConnected");
  check("Today says Not connected", (await stripText()).includes("Not connected"));
  await sleep(4500);
  await openPanel(".cal-trigger");
  await shot("calendar-connect-panel");

  // Declining in the browser stores nothing; tasks and focus keep working.
  google.deny = true;
  await wd.click(s, ".panel .cal-connect");
  await waitFor("declined", async () => ((await cal()).message ?? "").includes("declined"), 15_000);
  check("declining leaves Calendar not connected", (await cal()).status === "notConnected");
  check("declining stores no connection", !existsSync(anaConn));
  await closePanel();
  await shot("calendar-declined");
  check("tasks are untouched after declining", (await snap()).tasks.length === 2);
  google.deny = false;

  // Pending, then cancel.
  google.holdAuth = true;
  await openPanel(".cal-trigger");
  await wd.click(s, ".panel .cal-connect");
  await waitFor("pending", async () => (await cal()).status === "pending");
  await shot("calendar-pending");
  await wd.click(s, ".panel .btn.quiet");
  await waitFor("cancelled", async () => (await cal()).status === "notConnected");
  check("Cancel ends the wait", ((await cal()).message ?? "").includes("cancelled"));
  await closePanel();
  google.holdAuth = false;

  // Connect: only meetings show, in local time.
  const now = (await snap()).nowMs;
  const t1 = quarter(now + H);
  const tomorrow = new Date(now);
  tomorrow.setDate(tomorrow.getDate() + 1);
  tomorrow.setHours(9, 30, 0, 0);
  const t2 = tomorrow.getTime();
  google.events = [
    ev("review", "Design review", t1, t1 + 30 * MIN, { colorId: "7" }),
    ev("focus", "Focus block", t1, t1 + H, { eventType: "focusTime" }),
    ev("solo", "Pay invoices", t1 + 30 * MIN, t1 + 45 * MIN, { attendees: [me] }),
    ev("declined", "Vendor pitch", t1 + H, t1 + 2 * H, {
      attendees: [{ ...me, responseStatus: "declined" }, budi],
    }),
    ev("ooo", "Out", t1 + 2 * H, t1 + 3 * H, { eventType: "outOfOffice" }),
    ev("standup", "Team standup", t2, t2 + 15 * MIN, {
      attendees: [me],
      hangoutLink: "https://meet.google.com/abc-defg-hij",
    }),
  ];
  await connectCalendar();
  c = await cal();
  check(
    "connecting asked for a read-only calendar scope only",
    google.authorizeScopes.every(
      (x) => x === "openid email https://www.googleapis.com/auth/calendar.events.owned.readonly",
    ),
    google.authorizeScopes.at(-1),
  );
  check(
    "only meetings show, in order",
    JSON.stringify(c.meetings.map((m) => m.title)) ===
      JSON.stringify(["Design review", "Team standup"]),
    c.meetings.map((m) => m.title).join(", "),
  );
  const strip = await stripText();
  check(
    "Up next shows local start–end and title",
    strip.includes(`${hhmm(t1)}–${hhmm(t1 + 30 * MIN)} · Design review`) &&
      strip.includes(`${hhmm(t2)}–${hhmm(t2 + 15 * MIN)} · Team standup`) &&
      strip.includes("Tomorrow"),
    strip,
  );
  check(
    "focus-time, solo, declined and out-of-office events are hidden",
    !/Focus block|Pay invoices|Vendor pitch|Out\b/.test(strip),
  );
  check(
    "the renderer never receives a Google token",
    !JSON.stringify(c).includes(google.access) &&
      !google.refreshTokens.some((t) => JSON.stringify(c).includes(t)),
  );
  const sn = await snap();
  check(
    "meetings never earn focus time",
    sn.today.focusMs === 0 && sn.today.pomodoros === 0,
    `${sn.today.focusMs}ms ${sn.today.pomodoros}`,
  );
  await shot("calendar-connected");
  await openPanel(".cal-trigger");
  check(
    "the panel shows the picked Google account, not the Work Time email",
    (await wd.text(s, ".panel")).includes("ana.work@example.com"),
  );
  await shot("calendar-panel-connected");
  await closePanel();

  // 5-minute refresh: a cancelled meeting disappears.
  google.events = google.events.map((e) =>
    (e as { id: string }).id === "review" ? { ...(e as object), status: "cancelled" } : e,
  );
  await advance(5 * MIN + 1000);
  await waitFor("cancelled meeting gone", async () =>
    (await cal()).meetings.every((m) => m.title !== "Design review"),
  );
  check("a cancelled meeting disappears on the 5-minute refresh", true);

  // Focus refresh: an edited title updates when the window regains focus.
  google.events = google.events.map((e) =>
    (e as { id: string }).id === "standup"
      ? { ...(e as object), summary: "Team standup (moved)" }
      : e,
  );
  await advance(31_000);
  await wd.exec(s, "window.dispatchEvent(new Event('focus'))");
  await waitFor("edited meeting", async () =>
    (await cal()).meetings.some((m) => m.title === "Team standup (moved)"),
  );
  check("an edited meeting updates when the window regains focus", true);

  // Offline: last list kept, marked as of.
  const fetchedAt = (await cal()).fetchedAtMs ?? 0;
  google.offline = true;
  await advance(5 * MIN + 1000);
  await waitFor("stale", async () => (await cal()).stale);
  c = await cal();
  check(
    "offline keeps the last list marked as of its fetch",
    c.status === "connected" &&
      c.meetings.length === 1 &&
      (await stripText()).includes(`as of ${hhmm(fetchedAt)}`),
  );
  await shot("calendar-stale");
  google.offline = false;

  // Disconnect with a fetch in flight that then gets a 401: no renewal, no retry, no write.
  google.holdEvents = true;
  const held = google.heldRequests;
  await advance(5 * MIN + 1000);
  await waitFor("fetch in flight", async () => google.heldRequests > held);
  await openPanel(".cal-trigger");
  await wd.click(s, ".panel .cal-disconnect");
  await waitFor("disconnected", async () => (await cal()).status === "notConnected");
  calls = googleCalls();
  google.access = "ya29.rotated";
  google.releaseEvents();
  await sleep(2000);
  c = await cal();
  check(
    "a held fetch answered 401 after Disconnect makes no further Google call",
    googleCalls() === calls,
    google.log.slice(calls).join(","),
  );
  check(
    "Disconnect during a fetch: nothing is written, cache stays empty",
    c.status === "notConnected" &&
      c.meetings.length === 0 &&
      !existsSync(anaCache) &&
      !existsSync(anaConn),
  );
  check("Disconnect leaves the timer and tasks alone", (await snap()).tasks.length === 2);
  await advance(5 * MIN + 1000);
  await sleep(1500);
  check("after Disconnect no more Calendar reads happen", googleCalls() === calls);
  await closePanel();
  await shot("calendar-disconnected");

  // Access removed in the Google Account: Calendar alone disconnects.
  await connectCalendar();
  google.revokedGrant = true;
  await advance(5 * MIN + 1000);
  await waitFor("revoked", async () =>
    ((await cal()).message ?? "").includes("removed in your Google Account"),
  );
  c = await cal();
  check(
    "removed access shows Not connected and clears meetings, sign-in untouched",
    c.status === "notConnected" &&
      !existsSync(anaCache) &&
      (await authState()).status === "signedIn",
  );
  await shot("calendar-revoked");
  google.revokedGrant = false;

  // --- Account isolation: a Calendar connection belongs to one app account.
  await connectCalendar();
  const anaRefresh = google.refreshTokens.at(-1) ?? "x";
  await signOut();
  await waitFor("Ana's grant revoked", async () => google.revoked.includes(anaRefresh));
  c = await cal();
  check(
    "app sign-out revokes the account's Calendar grant and shows no Calendar identity",
    c.status === "signedOut" &&
      c.email === null &&
      c.meetings.length === 0 &&
      !(await stripText()).includes("ana.work") &&
      !existsSync(anaConn) &&
      !existsSync(anaCache),
  );
  await shot("calendar-signed-out");
  calls = googleCalls();
  await advance(6 * MIN);
  await sleep(1500);
  check("after sign-out, no Google calls happen", googleCalls() === calls);

  await signIn("user_budi", "budi@example.com");
  c = await cal();
  check(
    "another account sees no previous Calendar connection or meetings",
    c.status === "notConnected" && c.email === null && !(await stripText()).includes("standup"),
  );
  await shot("calendar-other-account");
  google.email = "budi.cal@example.com";
  google.sub = "g_3003";
  await connectCalendar();
  check(
    "that account connects its own Google account",
    (await cal()).email === "budi.cal@example.com",
  );

  // Google unreachable at sign-out: the user is told, without naming anyone, until next sign-in.
  google.revokeFails = true;
  await signOut();
  await waitFor("revoke notice", async () =>
    ((await cal()).message ?? "").includes("may stay active"),
  );
  c = await cal();
  check(
    "if Google can't be reached at sign-out, the warning names no account",
    !(c.message ?? "").includes("@") && !(await stripText()).includes("budi"),
    c.message,
  );
  google.revokeFails = false;
  await signIn("user_ana", "ana@example.com");
  c = await cal();
  check(
    "after the next sign-in the warning is gone and Ana's old connection isn't reused",
    c.status === "notConnected" && c.message === null && c.email === null,
    JSON.stringify(c),
  );
} catch (e) {
  check("flow completed", false, e instanceof Error ? e.message : e);
  try {
    await shot("zz-failure");
  } catch {}
} finally {
  await kill().catch(() => undefined);
  google.stop();
  clerk.stop();
  writeFileSync(join(screensDir, "results.json"), JSON.stringify(results, null, 2));
  const failed = results.filter((x) => !x.ok).length;
  console.log(`\n${results.length - failed}/${results.length} checks passed`);
  process.exit(failed === 0 ? 0 : 1);
}
