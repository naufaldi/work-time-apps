/**
 * Real-flow check for US-133: the quiet next-meeting hint on Focus Scene, against local
 * stand-ins for Google and Clerk. Drives the built Tauri app (e2e-clock feature).
 * Usage: bun e2e/scene-meeting.ts <app binary> <data dir> <screens dir>
 */
import { mkdirSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { Subprocess } from "bun";
import type { AuthView, CalendarView, Snapshot } from "../src/lib/types";
import { startFakeClerk } from "./fake-clerk";
import { startFakeGoogle } from "./fake-google";
import * as wd from "./webdriver";

const [app, dataDir, screensDir] = process.argv.slice(2);
if (!app || !dataDir || !screensDir)
  throw new Error("usage: scene-meeting.ts <app> <data dir> <screens dir>");
rmSync(dataDir, { recursive: true, force: true });
mkdirSync(dataDir, { recursive: true });
mkdirSync(screensDir, { recursive: true });

const MIN = 60_000;
const H = 60 * MIN;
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
      WORK_TIME_GOOGLE_CLIENT_ID: "gcal_client_e2e",
      WORK_TIME_GOOGLE_STANDIN_URL: google.base,
      WORK_TIME_E2E_FAKE_BROWSER: "1",
      WORK_TIME_CLERK_ISSUER: clerk.issuer,
      WORK_TIME_CLERK_CLIENT_ID: "client_e2e",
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
/** textContent: WebKitWebDriver's element text drops ellipsised (overflow: hidden) spans. */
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

async function showScene() {
  if (await visible(".scene:not([data-hidden])")) return;
  await wd.click(s, '[data-slot="segmented-control-item"][data-name="scene"]');
  await waitFor("scene visible", () => visible(".scene:not([data-hidden])"));
}

async function showToday() {
  if (await visible(".today:not([data-hidden])")) return;
  await wd.click(s, '[data-slot="segmented-control-item"][data-name="today"]');
  await waitFor("today visible", () => visible(".today:not([data-hidden])"));
}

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

const google = startFakeGoogle(4556);
const clerk = startFakeClerk(4555);

async function signIn(sub: string, email: string) {
  clerk.user = { sub, email };
  await openPanel(".acct-trigger");
  await wd.click(s, ".panel .btn.solid");
  await waitFor(`${sub} signed in`, async () => (await authState()).status === "signedIn", 15_000);
  await closePanel();
  await waitFor("calendar follows the account", async () => (await cal()).status !== "signedOut");
}

async function connectCalendar() {
  await openPanel(".cal-trigger");
  await wd.click(s, ".panel .cal-connect");
  await waitFor("connected", async () => (await cal()).fetchedAtMs !== null, 15_000);
  await closePanel();
}

const hint = () => textOf(".scene .meeting");
const noHint = async () => (await count(".scene .meeting")) === 0;

/**
 * Lets the harness fix the order of Calendar deliveries. Replies travel as fetch responses
 * and events as evaluated scripts, so a reply asked for before a sign-out can land after it.
 * Nothing is altered: `__calGate` holds the reply for `calendar_refresh` or `calendar_state`
 * until `__calRelease`, and `__calHold` queues the `calendar://state` event.
 */
const DELIVERY_CONTROLS = `(() => {
  const T = window.__TAURI_INTERNALS__;
  const cb = T.callbacks;
  const hold = (window.__calHold = { on: false, queue: [], id: null });
  for (const [id, fn] of cb) {
    cb.set(id, function traced(data) {
      if (hold.id === null && data && data.event === 'calendar://state') {
        hold.id = id;
        cb.set(id, (e) => (hold.on ? hold.queue.push(e) : fn(e)));
      }
      return fn(data);
    });
  }
  const realFetch = (window.__realFetch = window.fetch.bind(window));
  const gates = (window.__calGate = { refresh: null, state: null });
  window.fetch = (input, init) => {
    const p = realFetch(input, init);
    const url = typeof input === 'string' ? input : (input && input.url) || '';
    const name = url.includes('calendar_refresh') ? 'refresh' : url.includes('calendar_state') ? 'state' : null;
    if (!name) return p;
    return new Promise((res, rej) => {
      const done = () => p.then(res, rej);
      if (gates[name]) gates[name].push(done);
      else done();
    });
  };
  window.__calRelease = (name) => {
    const q = gates[name] || [];
    gates[name] = null;
    for (const f of q) f();
  };
})()`;

/** Advances the app's clock to `target` in steps of at most ten minutes. */
async function advanceTo(target: number) {
  let left = target - (await snap()).nowMs;
  while (left > 0) {
    const step = Math.min(left, 10 * MIN);
    await advance(step);
    left -= step;
  }
}

try {
  // --- Signed out: Scene says nothing about meetings and contacts nobody.
  await launch();
  await wd.exec(s, DELIVERY_CONTROLS);
  const callsAtStart = google.log.length;
  await showScene();
  check("signed out, Scene shows no meeting hint", await noHint());
  await shot("scene-signed-out");
  check("signed out, the hint makes no Google call", google.log.length === callsAtStart);

  // --- Signed in, not connected: still no hint.
  await showToday();
  await signIn("user_ana", "ana@example.com");
  await addTask("Write the onboarding spec");
  await showScene();
  check("not connected, Scene shows no meeting hint", await noHint());

  // --- Connected: the next meeting, and only a meeting, in local time.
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
    ev("standup", "Team standup", t2, t2 + 15 * MIN, {
      attendees: [me],
      hangoutLink: "https://meet.google.com/abc-defg-hij",
    }),
  ];
  await showToday();
  await connectCalendar();
  await showScene();
  check(
    "only meetings reach the app",
    JSON.stringify((await cal()).meetings.map((m) => m.title)) ===
      JSON.stringify(["Design review", "Team standup"]),
    (await cal()).meetings.map((m) => m.title).join(", "),
  );
  check(
    "Scene shows 'Meeting at HH:MM' for the next meeting",
    (await hint()) === `Meeting at ${hhmm(t1)}`,
    await hint(),
  );
  const sceneText = await textOf(".scene");
  check(
    "the hint names no focus block, solo reminder or declined event",
    !/Focus block|Pay invoices|Vendor pitch/.test(sceneText),
  );
  const controls = await wd.exec<{
    withHint: number;
    withoutHint: number;
    hintTag: string;
    inside: number;
  }>(
    s,
    `const scene = document.querySelector('.scene');
     const sel = 'button, input, select, textarea, a[href], [tabindex]';
     const hint = scene.querySelector('.meeting');
     const clone = scene.cloneNode(true);
     clone.querySelector('.meeting')?.remove();
     return {
       withHint: scene.querySelectorAll(sel).length,
       withoutHint: clone.querySelectorAll(sel).length,
       hintTag: hint ? hint.tagName : '',
       inside: hint ? hint.querySelectorAll(sel).length : -1,
     };`,
  );
  check(
    "the hint adds no control to Scene",
    controls.hintTag === "P" && controls.inside === 0 && controls.withHint === controls.withoutHint,
    JSON.stringify(controls),
  );
  const strip = await textOf(".upnext");
  check(
    "Today's Up next is unchanged",
    strip.includes(`${hhmm(t1)}–${hhmm(t1 + 30 * MIN)} · Design review`) &&
      strip.includes(`${hhmm(t2)}–${hhmm(t2 + 15 * MIN)} · Team standup`),
    strip,
  );
  await shot("scene-meeting-idle");

  // --- The hint stays while focusing, and the meeting earns nothing.
  const task = (await snap()).tasks.find((t) => t.title === "Write the onboarding spec");
  await invoke("start_focus", { args: { taskId: task?.id ?? null } });
  await waitFor("focus", async () => (await snap()).phase === "focus");
  await advance(5 * MIN);
  check(
    "the hint stays while focusing",
    (await hint()) === `Meeting at ${hhmm(t1)}` && (await snap()).phase === "focus",
    await hint(),
  );
  await shot("scene-meeting-focus");
  await advance(20 * MIN + 1000);
  await waitFor("focus over", async () => (await snap()).phase === "focusOver");
  await invoke("start_break");
  await waitFor("break", async () => (await snap()).phase === "break");
  await advance(5 * MIN + 1000);
  await waitFor("break over", async () => (await snap()).phase === "breakOver");
  const after = await snap();
  check(
    "one Pomodoro from the focus, nothing from the meeting",
    after.today.pomodoros === 1 && after.today.focusMs === 25 * MIN,
    `${after.today.pomodoros} ${after.today.focusMs}`,
  );

  // --- While the meeting runs the hint keeps its start time, like Up next's first row.
  await advanceTo(t1 + 10 * MIN);
  await waitFor(
    "hint on the running meeting",
    async () => (await hint()) === `Meeting at ${hhmm(t1)}`,
  );
  const running = await wd.exec<boolean>(
    s,
    "return !!document.querySelector('.upnext .mtg-tag.is-now')",
  );
  check(
    "while the meeting runs the hint keeps its start time, like Up next's 'now' row",
    (await hint()) === `Meeting at ${hhmm(t1)}` && running,
    `${await hint()} / now tag ${running}`,
  );
  await shot("scene-meeting-in-progress");

  // --- SESS-18 final, AC6: the category control, the meeting hint and the Mini window button
  // sit apart at 1120x760 and at the 760 px minimum.
  const layout = () =>
    wd.exec<{ missing: string[]; overlaps: string[]; outside: string[]; width: number }>(
      s,
      `const boxes = {
         chip: document.querySelector('.cat-chip'),
         hint: document.querySelector('.scene .meeting'),
         mini: document.querySelector('.mini-open'),
       };
       const rects = {};
       const missing = [];
       for (const [k, el] of Object.entries(boxes)) {
         if (el) rects[k] = el.getBoundingClientRect();
         else missing.push(k);
       }
       const names = Object.keys(rects);
       const overlaps = [];
       for (let i = 0; i < names.length; i++) {
         for (let j = i + 1; j < names.length; j++) {
           const a = rects[names[i]];
           const b = rects[names[j]];
           if (a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom) {
             overlaps.push(names[i] + ' x ' + names[j]);
           }
         }
       }
       const outside = names.filter((k) => {
         const r = rects[k];
         return r.left < 0 || r.top < 0 || r.right > window.innerWidth || r.bottom > window.innerHeight;
       });
       return { missing, overlaps, outside, width: window.innerWidth };`,
    );
  const wide = await layout();
  check(
    "at 1120 px the category control, the meeting hint and the Mini window button sit apart inside the window",
    wide.width === 1120 &&
      wide.missing.length === 0 &&
      wide.overlaps.length === 0 &&
      wide.outside.length === 0,
    JSON.stringify(wide),
  );
  await wd.setWindowSize(s, 760, 760);
  await sleep(800);
  const narrow = await layout();
  check(
    "at the 760 px minimum they still sit apart inside the window",
    narrow.width === 760 &&
      narrow.missing.length === 0 &&
      narrow.overlaps.length === 0 &&
      narrow.outside.length === 0,
    JSON.stringify(narrow),
  );
  await shot("scene-meeting-narrow");
  await wd.setWindowSize(s, 1120, 760);
  await sleep(600);

  // --- When that meeting has ended the hint moves to the next one.
  await advanceTo(t1 + 31 * MIN);
  await waitFor("hint moved on", async () => (await hint()) === `Meeting at ${hhmm(t2)}`);
  check("when the meeting ends the hint moves to the next one", true, await hint());
  await shot("scene-meeting-next");

  // --- Offline: the last list stays in Today, marked; Scene does not hint from it.
  const fetchedAt = (await cal()).fetchedAtMs ?? 0;
  google.offline = true;
  await advance(5 * MIN + 1000);
  await waitFor("stale", async () => (await cal()).stale);
  await sleep(1000);
  const staleStrip = await textOf(".upnext");
  check("offline, Scene shows no hint from the stale list", await noHint(), await hint());
  check(
    "offline, Today's strip still shows the last list as of its fetch",
    staleStrip.includes(`as of ${hhmm(fetchedAt)}`) && staleStrip.includes("Team standup"),
    staleStrip,
  );
  await shot("scene-offline");
  google.offline = false;
  await advance(5 * MIN + 1000);
  await waitFor("fresh again", async () => !(await cal()).stale);
  await waitFor("hint back", async () => (await hint()) === `Meeting at ${hhmm(t2)}`);

  // --- Sign-out on Scene, with a Calendar reply asked for the account before it delivered
  // after it, and before the signed-out view reaches the renderer.
  await wd.exec(
    s,
    "window.__calHold.on = true; window.__calGate.refresh = []; window.__calGate.state = [];",
  );
  await wd.exec(s, "window.dispatchEvent(new Event('focus'))");
  await sleep(500);
  await openPanel(".acct-trigger");
  await wd.click(s, ".panel .sign-out");
  await waitFor("signed out", async () => (await authState()).status === "signedOut");
  await closePanel();
  await wd.exec(s, "window.__calRelease('refresh')");
  await sleep(600);
  check(
    "a Calendar reply for the previous account, delivered after sign-out, is not drawn",
    await noHint(),
    await hint(),
  );
  check(
    "nor does that reply reach Today's strip",
    !/Design review|Team standup/.test(await textOf(".upnext")),
    await textOf(".upnext"),
  );
  await wd.exec(
    s,
    `window.__calRelease('state');
     window.__calHold.on = false;
     for (const e of window.__calHold.queue.splice(0)) window.__TAURI_INTERNALS__.callbacks.get(window.__calHold.id)(e);
     window.fetch = window.__realFetch;`,
  );
  await waitFor("calendar signed out", async () => (await cal()).status === "signedOut");
  await waitFor("hint gone", noHint);
  check("after sign-out Scene shows no meeting hint", await noHint());
  check(
    "after sign-out Scene names no meeting",
    !/Meeting at|Design review|Team standup/.test(await textOf(".scene")),
  );
  await shot("scene-signed-out-after");

  // --- Another account: no hint until it connects its own Calendar.
  await signIn("user_budi", "budi@example.com");
  check("another account sees no meeting hint", await noHint());
  google.email = "budi.cal@example.com";
  google.sub = "g_3003";
  const t3 = quarter((await snap()).nowMs + 45 * MIN);
  google.events = [ev("oneone", "1:1 with Sari", t3, t3 + 30 * MIN)];
  await showToday();
  await connectCalendar();
  await showScene();
  await waitFor("own hint", async () => (await hint()) === `Meeting at ${hhmm(t3)}`);
  check(
    "that account's own meeting hints, and none of the previous account's",
    (await hint()) === `Meeting at ${hhmm(t3)}` &&
      !/Design review|Team standup/.test(await textOf(".scene")),
    await hint(),
  );
  await shot("scene-other-account");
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
