/**
 * Real-flow check: drives the built Tauri app (e2e-clock feature) through tauri-driver.
 * Usage: bun e2e/flow.ts <app binary> <data dir> <screens dir>
 */
import { existsSync, mkdirSync, readdirSync, rmSync, writeFileSync } from "node:fs";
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
  throw new Error("usage: flow.ts <app> <data dir> <screens dir>");
rmSync(dataDir, { recursive: true, force: true });
mkdirSync(dataDir, { recursive: true });
mkdirSync(screensDir, { recursive: true });

const MIN = 60_000;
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
  await waitFor("app rendered", async () => (await wd.findAll(s, ".sent")).length > 0);
}

async function kill() {
  await wd.close(s);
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

/** WebKitWebDriver can briefly return empty element text right after a view switch. */
async function waitForText(css: string, expected: string, timeout = 3000) {
  const end = Date.now() + timeout;
  let text = "";
  let error = "";
  let polls = 0;
  while (true) {
    polls += 1;
    try {
      text = await wd.text(s, css);
      error = "";
      if (text.includes(expected)) return { text, polls, error };
    } catch (e) {
      error = String(e);
    }
    if (Date.now() >= end) return { text, polls, error };
    await sleep(100);
  }
}

const snap = () =>
  wd.execAsync<Snapshot>(
    s,
    "const done = arguments[arguments.length - 1]; window.__TAURI_INTERNALS__.invoke('get_snapshot').then(done, (e) => done({ error: e }));",
  );

async function advance(ms: number) {
  offsetMs += ms;
  await wd.execAsync(
    s,
    "const done = arguments[arguments.length - 1]; window.__TAURI_INTERNALS__.invoke('e2e_advance_clock', { ms: arguments[0] }).then(done, (e) => done({ error: e }));",
    [ms],
  );
  await sleep(400);
}

async function shot(name: string) {
  await sleep(700);
  writeFileSync(join(screensDir as string, `${name}.png`), await wd.screenshot(s));
}

const authState = () =>
  wd.execAsync<AuthView>(
    s,
    "const done = arguments[arguments.length - 1]; window.__TAURI_INTERNALS__.invoke('auth_state').then(done, (e) => done({ error: e }));",
  );

const syncState = () =>
  wd.execAsync<SyncView>(
    s,
    "const done = arguments[arguments.length - 1]; window.__TAURI_INTERNALS__.invoke('sync_state').then(done, (e) => done({ error: e }));",
  );

/** Opens the account panel; retries when a closing panel or a re-render swallowed the click. */
async function openAccount() {
  const open = () => visible('[data-slot="popover-content"]');
  await waitFor("account panel", async () => {
    if (!(await open())) await wd.click(s, ".acct-trigger").catch(() => undefined);
    await new Promise((r) => setTimeout(r, 300));
    return open();
  });
}

const visible = (css: string) =>
  wd.exec<boolean>(
    s,
    "const el = document.querySelector(arguments[0]); return !!el && el.checkVisibility();",
    [css],
  );

const row = (title: string) => `li.row[data-task-id="${title}"]`;

async function taskIdByTitle(title: string): Promise<string> {
  const t = (await snap()).tasks.find((x) => x.title === title);
  if (!t) throw new Error(`no task ${title}`);
  return t.id;
}

async function rowText(title: string) {
  return wd.text(s, row(await taskIdByTitle(title)));
}

/** Clears with real keystrokes: WebDriver clear() empties the DOM without React seeing it. */
async function clearField(css: string) {
  const value = () =>
    wd.exec<string>(s, `return document.querySelector(${JSON.stringify(css)}).value`);
  await waitFor(`${css} cleared`, async () => {
    const v = await value();
    if (v !== "") await wd.type(s, css, `\uE010${"\uE003".repeat(v.length + 2)}`);
    return (await value()) === "";
  });
}

async function addTask(title: string) {
  await wd.type(s, ".qa input", title);
  await wd.click(s, ".qa .add");
  await waitFor(`task ${title}`, async () => (await snap()).tasks.some((t) => t.title === title));
}

try {
  await launch();
  await shot("01-today-empty");
  check("starts idle with no Pomodoros", (await snap()).phase === "idle");

  await wd.exec(
    s,
    `
    window.rowMotion = [];
    document.addEventListener("animationstart", ({target}) => {
      if (!target.matches("li.row")) return;
      window.rowMotion.push({
        title: target.querySelector(".rt").textContent,
        duration: getComputedStyle(target).animationDuration,
        transform: getComputedStyle(target).transform
      });
    });
  `,
  );
  await wd.type(s, ".qa input", "Write the onboarding spec");
  await wd.keys(s, wd.KEY.Enter);
  await waitFor("keyboard task visible", async () =>
    visible(row(await taskIdByTitle("Write the onboarding spec"))),
  );
  await addTask("Review the timer engine PR");
  await sleep(300);
  const motion = await wd.exec<{ title: string; duration: string; transform: string }[]>(
    s,
    "return window.rowMotion",
  );
  check(
    "Enter adds instantly; only the clicked addition fades in place",
    (await wd.exec<boolean>(s, "return matchMedia('(prefers-reduced-motion: reduce)').matches"))
      ? motion.length === 0
      : motion.length === 1 &&
          motion[0]?.title === "Review the timer engine PR" &&
          motion[0].duration === "0.14s" &&
          motion[0].transform === "none",
    JSON.stringify(motion),
  );
  await addTask("Reply to design feedback");
  await shot("02-today-tasks");

  // Empty and overlong titles are refused inline.
  await wd.click(s, ".qa .add");
  check("empty title shows an inline message", (await wd.text(s, ".qa-error")).includes("title"));

  // Start from a row: one click opens Scene.
  const spec = await taskIdByTitle("Write the onboarding spec");
  await wd.click(s, `${row(spec)} .play`);
  await waitFor("scene visible", () => visible(".scene:not([data-hidden])"));
  let st = await snap();
  const deadline = st.deadlineMs;
  check("row play starts focus on that task", st.phase === "focus" && st.taskId === spec);
  await shot("03-scene-focus");
  const endsScene = await wd.text(s, ".ssub");

  // T goes back to Today without touching the deadline.
  await wd.keys(s, "t");
  await waitFor("today visible", () => visible(".today:not([data-hidden])"));
  check("T switches to Today, deadline unchanged", (await snap()).deadlineMs === deadline);
  const expectedEnd = endsScene.split(" · ")[0] as string;
  const todaySub = await waitForText(".sub", expectedEnd);
  const todayMatches =
    /^ends \d{2}:\d{2}$/.test(expectedEnd) && todaySub.text.includes(expectedEnd);
  check(
    "Today shows the same end time",
    todayMatches,
    todayMatches
      ? endsScene
      : `expected ${JSON.stringify(expectedEnd)} in Today .sub; last text ${JSON.stringify(todaySub.text)} after ${todaySub.polls} poll(s)${todaySub.error ? `; last error ${JSON.stringify(todaySub.error)}` : ""}`,
  );

  // Add mid-run from Today.
  await addTask("Draft release notes");
  check("adding from Today keeps the deadline", (await snap()).deadlineMs === deadline);
  await shot("04-today-active-added");

  await advance(10 * MIN);
  // Segment control back to Scene, then jot from the slip.
  await wd.click(s, '[data-slot="segmented-control-item"][data-name="scene"]');
  await waitFor("scene visible", () => visible(".scene:not([data-hidden])"));
  await wd.type(s, ".slip input", "Book the dentist");
  await wd.click(s, ".slip button");
  await waitFor("toast", async () => (await wd.text(s, ".toasts")).includes("timer untouched"));
  st = await snap();
  check(
    "jotting from Scene keeps the deadline and the phase",
    st.deadlineMs === deadline && st.phase === "focus",
  );
  await shot("05-scene-jot-toast");

  // Space pauses, Space resumes; the deadline moves by the pause.
  await wd.exec(s, "document.activeElement?.blur()");
  await wd.keys(s, wd.KEY.Space);
  await waitFor("paused", async () => (await snap()).paused);
  await shot("06-scene-paused");
  await advance(3 * MIN);
  await wd.keys(s, wd.KEY.Space);
  await waitFor("resumed", async () => !(await snap()).paused);
  st = await snap();
  check(
    "a 3-minute pause delays the deadline by 3 minutes",
    Math.abs((st.deadlineMs ?? 0) - ((deadline ?? 0) + 3 * MIN)) < 2000,
    st.deadlineMs,
  );

  // Reach 0:00: exactly one credit, then Outside cycle.
  await advance(15 * MIN + 2000);
  await waitFor("focus over", async () => (await snap()).phase === "focusOver");
  st = await snap();
  check("25:00 credits exactly one Pomodoro", st.today.pomodoros === 1, st.today.pomodoros);
  await shot("07-scene-focus-done");
  await advance(6 * MIN);
  await waitFor("badge", async () => (await snap()).badge);
  await shot("08-scene-badge");
  check("the badge shows after +5", await visible(".badge"));

  // Start break: the break starts immediately and the extra-focus sheet opens.
  await wd.click(s, ".pill");
  await waitFor("break", async () => (await snap()).phase === "break");
  st = await snap();
  const breakEnd = st.breakDeadlineMs;
  check("break ends 5:00 after the click", Math.abs((breakEnd ?? 0) - (st.nowMs + 5 * MIN)) < 3000);
  await waitFor("sheet", () => visible('[data-slot="dialog-content"]'));
  await shot("09-extra-sheet");
  const max = st.gapEdit?.maxMinutes ?? 0;
  await clearField(".extra-field input");
  await wd.type(s, ".extra-field input", String(max + 3));
  await wd.click(s, ".row-acts .btn.solid");
  await waitFor("error", async () => (await wd.text(s, ".extra-error")).length > 0);
  await shot("10-extra-error");
  check("minutes above the gap are refused", (await snap()).today.focusMs === 25 * MIN);
  await clearField(".extra-field input");
  await wd.type(s, ".extra-field input", "5");
  await wd.click(s, ".row-acts .btn.solid");
  await waitFor("sheet closed", async () => !(await visible('[data-slot="dialog-content"]')));
  st = await snap();
  check(
    "adding 5 gives 30 focus minutes and still one Pomodoro",
    st.today.focusMs === 30 * MIN && st.today.pomodoros === 1,
    `${st.today.focusMs / MIN}m`,
  );
  check("the sheet never moved the break", st.breakDeadlineMs === breakEnd);
  await shot("11-scene-break");

  await advance(5 * MIN + 1000);
  await waitFor("break over", async () => (await snap()).phase === "breakOver");
  await shot("12-scene-break-over");

  // Partial: 18 minutes then finish from Today.
  await wd.click(s, ".round");
  await waitFor("today visible", () => visible(".today:not([data-hidden])"));
  const review = await taskIdByTitle("Review the timer engine PR");
  await wd.click(s, `${row(review)} .play`);
  await waitFor("focus", async () => (await snap()).phase === "focus");
  await wd.keys(s, wd.KEY.Escape);
  await waitFor("today visible", () => visible(".today:not([data-hidden])"));
  await advance(18 * MIN);
  await wd.click(s, `${row(review)} [aria-label^="Finish now"]`);
  await waitFor("idle", async () => (await snap()).phase === "idle");
  const r = (await snap()).tasks.find((t) => t.id === review);
  check(
    "stopping at 18m records 18m partial and 0 Pomodoros",
    r?.pomodoros === 0 && Math.floor((r?.partialMs ?? 0) / MIN) === 18,
  );
  check(
    "the row says so",
    (await rowText("Review the timer engine PR")).includes("took 0 Pomodoros · 18m (18m partial)"),
  );
  check(
    "spec row shows 1 Pomodoro and 30m",
    (await rowText("Write the onboarding spec")).includes("took 1 Pomodoro · 30m"),
  );
  await shot("13-today-partial");

  // Untitled run, then name it by pressing play on a row: elapsed time moves.
  await wd.click(s, ".just button");
  await waitFor("focus", async () => (await snap()).phase === "focus");
  await shot("14-scene-untitled");
  await advance(5 * MIN);
  await wd.keys(s, "t");
  await waitFor("today visible", () => visible(".today:not([data-hidden])"));
  await shot("15-today-untitled-row");
  const reply = await taskIdByTitle("Reply to design feedback");
  const before = (await snap()).deadlineMs;
  await wd.click(s, `${row(reply)} .play`);
  await waitFor("named", async () => (await snap()).taskId === reply);
  check("naming the run keeps its deadline", (await snap()).deadlineMs === before);

  // Crash: kill the app mid-focus, relaunch 30 min later.
  await kill();
  offsetMs += 30 * MIN;
  await launch();
  await waitFor("gap prompt", () => visible('[data-slot="alert-dialog-content"]'));
  st = await snap();
  check(
    "relaunch after a crash asks keep or discard, nothing credited",
    st.phase === "gapPending" && st.today.pomodoros === 1,
  );
  await shot("16-gap-prompt");
  await wd.keys(s, wd.KEY.Escape);
  await sleep(300);
  check(
    "Escape does not dismiss the keep/discard prompt",
    await visible('[data-slot="alert-dialog-content"]'),
  );
  await wd.click(s, '[data-slot="alert-dialog-content"] .btn.solid');
  await waitFor("resolved", async () => (await snap()).phase === "focusOver");
  st = await snap();
  check(
    "keep credits the run to the named task once",
    st.today.pomodoros === 2 && st.tasks.find((t) => t.id === reply)?.pomodoros === 1,
  );
  await wd.click(s, '[data-slot="segmented-control-item"][data-name="today"]');
  await shot("17-today-after-keep");

  // Check off the spec: effort stays visible.
  const specCheckbox = `${row(spec)} [data-slot="checkbox"]`;
  await wd.click(s, specCheckbox);
  await waitFor(
    "done",
    async () => (await snap()).tasks.find((t) => t.id === spec)?.doneAt != null,
  );
  check(
    "checked-off task keeps its effort",
    (await rowText("Write the onboarding spec")).includes("took 1 Pomodoro · 30m"),
  );
  await shot("18-today-done");

  // Quit confirm during a focus.
  await wd.click(s, `${row(review)} .play`);
  await waitFor("focus", async () => (await snap()).phase === "focus");
  await wd.exec(s, "window.__TAURI_INTERNALS__.invoke('request_quit')");
  await waitFor("quit dialog", () => visible('[data-slot="alert-dialog-content"]'));
  await shot("19-quit-confirm");
  await wd.click(s, '[data-slot="alert-dialog-content"] .btn.quiet');
  await waitFor(
    "dialog closed",
    async () => !(await visible('[data-slot="alert-dialog-content"]')),
  );
  check("cancel keeps the focus running", (await snap()).phase === "focus");

  // Persistence: a normal relaunch (well within 60 s) keeps everything.
  const totals = (await snap()).tasks.map((t) => [
    t.title,
    t.pomodoros,
    t.focusMs,
    t.partialMs,
    t.doneAt !== null,
  ]);
  await kill();
  offsetMs += 5_000;
  await launch();
  st = await snap();
  check("relaunch within 60 s continues the focus", st.phase === "focus" && st.taskId === review);
  check(
    "tasks and totals survive relaunch",
    JSON.stringify(
      st.tasks.map((t) => [t.title, t.pomodoros, t.focusMs, t.partialMs, t.doneAt !== null]),
    ) === JSON.stringify(totals),
  );
  await shot("20-today-after-relaunch");

  // --- Account (NAU-27): unconfigured build says so and offers nothing it can't do.
  await openAccount();
  let a = await authState();
  check(
    "unconfigured build reports it, no fake success",
    a.status === "unconfigured" && (a.message ?? "").includes("isn't set up"),
  );
  check(
    "sign-in and register are disabled while unconfigured",
    await wd.exec<boolean>(
      s,
      "return [...document.querySelectorAll('.panel .row-acts button')].every((b) => b.disabled)",
    ),
  );
  await shot("21-account-unconfigured");
  await wd.keys(s, wd.KEY.Escape);
  await waitFor("panel closed", async () => !(await visible('[data-slot="popover-content"]')));
  check(
    "Escape closes the account panel first, the focus keeps running",
    (await snap()).phase === "focus",
  );

  // Configured against a local fake Clerk (OIDC), with a scripted browser.
  const clerk = startFakeClerk();
  extraEnv = {
    WORK_TIME_CLERK_ISSUER: clerk.issuer,
    WORK_TIME_CLERK_CLIENT_ID: "client_e2e",
    WORK_TIME_E2E_FAKE_BROWSER: "1",
  };
  await kill();
  offsetMs += 5_000;
  await launch();
  await openAccount();
  const p18 = async () =>
    (await wd.text(s, ".panel")).includes("Finish or stop the focus first") &&
    (await wd.exec<boolean>(
      s,
      "return [...document.querySelectorAll('.panel .row-acts button')].every((b) => b.disabled)",
    ));
  await waitFor("account panel shows the focus blocker", p18).catch(() => undefined);
  check("sign-in waits while a focus runs (P18)", await p18());
  await shot("22-account-blocked-during-focus");
  await wd.keys(s, wd.KEY.Escape);
  await wd.click(s, `${row(review)} [aria-label^="Finish now"]`);
  await waitFor("idle", async () => (await snap()).phase === "idle");
  const localTitles = (await snap()).tasks.map((t) => t.title).sort();

  clerk.hold = true;
  await openAccount();
  await wd.click(s, ".panel .btn.solid");
  await waitFor("pending", async () => (await authState()).status === "pending");
  await shot("23-account-pending");
  await wd.click(s, ".panel .btn.quiet");
  await waitFor("cancelled", async () => (await authState()).status === "signedOut");
  check(
    "cancel leaves the app signed out and usable",
    (await authState()).message === "Sign-in cancelled." &&
      (await snap()).tasks.length === localTitles.length,
  );

  clerk.hold = false;
  await wd.click(s, ".panel .btn.solid");
  await waitFor("signed in", async () => (await authState()).status === "signedIn", 15000);
  a = await authState();
  check(
    "sign-in completes with PKCE and shows the account email",
    a.account?.email === "ana@example.com" && clerk.exchanges === 1,
  );
  check("the renderer never receives a token", !JSON.stringify(a).includes(clerk.accessToken));
  check("the account starts with its own empty profile", (await snap()).tasks.length === 0);
  await wd.keys(s, wd.KEY.Escape);
  await addTask("Ana's account task");
  await openAccount();
  await shot("24-account-signed-in");

  const profiles = () => readdirSync(join(dataDir, "profiles")).sort();
  const titles = async () => (await snap()).tasks.map((t) => t.title).sort();

  // Sign out keeps the account's data in its own profile and clears its access.
  await wd.click(s, ".panel .sign-out");
  await waitFor("signed out", async () => (await authState()).status === "signedOut");
  await waitFor("revoked", async () => clerk.revoked.length === 1);
  check(
    "sign-out returns to this computer's local to-dos only",
    JSON.stringify(await titles()) === JSON.stringify(localTitles),
  );
  check("sign-out revokes the refresh token at Clerk", clerk.revoked[0] === clerk.refreshToken);
  check(
    "sign-out keeps the account's profile apart and removes the session",
    profiles().length === 2 &&
      profiles().includes("local") &&
      !existsSync(join(dataDir, "session.json")) &&
      !existsSync(join(dataDir, "signout-pending.json")),
    profiles().join(","),
  );
  await shot("25-account-signed-out");

  await wd.click(s, ".panel .btn.solid");
  await waitFor("signed in again", async () => (await authState()).status === "signedIn", 15000);
  check(
    "signing back in shows only that account's kept to-dos",
    JSON.stringify(await titles()) === JSON.stringify(["Ana's account task"]),
  );

  // Deleting this computer's copy is a separate, confirmed action.
  await wd.click(s, ".panel .panel-link");
  await waitFor("delete warning", async () =>
    (await wd.text(s, ".panel")).includes("this is the only copy"),
  );
  check(
    "deleting asks first and keeps the session until confirmed",
    (await authState()).status === "signedIn",
  );
  await shot("26-account-delete-confirm");
  await wd.click(s, ".panel .btn.danger");
  await waitFor("deleted", async () => (await authState()).status === "signedOut");
  check(
    "delete and sign out removes the account's data from this computer",
    JSON.stringify(profiles()) === JSON.stringify(["local"]) &&
      !existsSync(join(dataDir, "session.json")) &&
      JSON.stringify(await titles()) === JSON.stringify(localTitles),
    profiles().join(","),
  );
  await shot("27-account-deleted");

  await wd.click(s, ".panel .btn.solid");
  await waitFor("signed in fresh", async () => (await authState()).status === "signedIn", 15000);
  check("after deletion, signing in starts that account fresh", (await snap()).tasks.length === 0);
  await wd.keys(s, wd.KEY.Escape);
  await addTask("Ana's second task");
  await kill();
  offsetMs += 5_000;
  await launch();
  a = await authState();
  check(
    "the session survives relaunch through the OS keychain",
    a.status === "signedIn" &&
      JSON.stringify(await titles()) === JSON.stringify(["Ana's second task"]),
    a.status,
  );

  // Sign-in config removed: the saved account needs sign-in, and sign-out still works.
  extraEnv = {};
  await kill();
  offsetMs += 5_000;
  await launch();
  check(
    "without Clerk config the saved account needs sign-in",
    (await authState()).status === "needsSignIn",
  );
  await openAccount();
  await shot("28-account-needs-signin");
  await wd.click(s, ".panel .sign-out");
  await waitFor("back to local", async () => (await authState()).status === "unconfigured");
  check(
    "needs-sign-in can sign out back to this computer's to-dos, keeping the account's data",
    JSON.stringify(await titles()) === JSON.stringify(localTitles) && profiles().length === 2,
    profiles().join(","),
  );
  check(
    "without Clerk config, sign-out says the server sign-in wasn't revoked",
    ((await authState()).message ?? "").includes("may stay active on the server"),
    (await authState()).message ?? "",
  );

  // Sync (NAU-27): the real sync service on this computer, checking tokens with the fake Clerk.
  const SYNC_PORT = 4556;
  const store = new SyncStore();
  const handler = createHandler(
    store,
    clerkVerifier({ apiUrl: clerk.apiUrl, secretKey: clerk.secret }),
  );
  let service: ReturnType<typeof Bun.serve> | null = null;
  const serviceUp = () => {
    service = Bun.serve({ port: SYNC_PORT, hostname: "127.0.0.1", fetch: handler });
  };
  const serviceDown = () => {
    service?.stop(true);
    service = null;
  };
  serviceUp();
  const syncUrl = `http://127.0.0.1:${SYNC_PORT}`;
  /** Another computer signed in to the same account, talking to the service directly. */
  const otherComputer = (sub: string, email: string) => {
    const token = clerk.mint({ sub, email }).access_token;
    const auth = { authorization: `Bearer ${token}` };
    return {
      async titles() {
        const out: { title: string; deleted: boolean }[] = [];
        let after = 0;
        for (;;) {
          const page = (await (
            await fetch(`${syncUrl}/v1/changes?after=${after}`, { headers: auth })
          ).json()) as {
            records: { kind: string; fields: Record<string, { v: unknown }> }[];
            cursor: number;
            more: boolean;
          };
          for (const r of page.records)
            if (r.kind === "task")
              out.push({
                title: String(r.fields.title?.v),
                deleted: r.fields.deleted?.v === true,
              });
          after = page.cursor;
          if (!page.more) break;
        }
        return out.map((t) => t.title).sort();
      },
      async sessions() {
        const page = (await (
          await fetch(`${syncUrl}/v1/changes?after=0&limit=500`, { headers: auth })
        ).json()) as { records: { kind: string }[] };
        return page.records.filter((r) => r.kind === "session").length;
      },
      async addTask(title: string) {
        const hlc = `${String(Date.now()).padStart(13, "0")}-0000-windows-pc`;
        const id = crypto.randomUUID();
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
                fields: {
                  title: { v: title, hlc },
                  created_at: { v: Date.now(), hlc },
                  deleted: { v: false, hlc },
                  done_at: { v: null, hlc },
                  estimate: { v: null, hlc },
                },
              },
            ],
          }),
        });
        return res.ok;
      },
    };
  };
  const syncedNow = async () => {
    await wd.click(s, ".panel .sync-now-link").catch(() => undefined);
    await waitFor(
      "synced",
      async () => {
        const v = await syncState();
        return v.state === "synced" && v.pending === 0;
      },
      15000,
    );
  };

  extraEnv = {
    WORK_TIME_CLERK_ISSUER: clerk.issuer,
    WORK_TIME_CLERK_CLIENT_ID: "client_e2e",
    WORK_TIME_E2E_FAKE_BROWSER: "1",
    WORK_TIME_SYNC_URL: syncUrl,
  };
  await kill();
  offsetMs += 5_000;
  await launch();
  check(
    "signed out, sync stays off and makes no requests",
    (await syncState()).state === "off",
    (await syncState()).state,
  );
  clerk.user = { sub: "user_ana", email: "ana@example.com" };
  await openAccount();
  await wd.click(s, ".panel .btn.solid");
  await waitFor("ana signed in", async () => (await authState()).status === "signedIn", 15000);
  await waitFor("merge offer", async () => (await syncState()).mergeOffer !== null, 10000);
  await waitFor("merge prompt shown", () => visible(".panel .merge"));
  check(
    "first sign-in asks before moving signed-out work into the account (P13)",
    (await wd.text(s, ".panel .merge")).includes("from before you signed in") &&
      JSON.stringify(await titles()) === JSON.stringify(["Ana's second task"]),
    await wd.text(s, ".panel .merge"),
  );
  await shot("30-sync-merge-offer");
  await wd.click(s, ".panel .merge-move");
  const merged = [...localTitles, "Ana's second task"].sort();
  await waitFor("merged", async () => JSON.stringify(await titles()) === JSON.stringify(merged));
  check("Move brings the signed-out to-dos into the account", true);
  await syncedNow();
  const win = otherComputer("user_ana", "ana@example.com");
  check(
    "the account's to-dos and finished focus reach the service once",
    JSON.stringify(await win.titles()) === JSON.stringify(merged) && (await win.sessions()) > 0,
    `${await win.titles()} / ${await win.sessions()} sessions`,
  );
  await waitFor("panel synced label", async () =>
    (await wd.text(s, ".panel .sync-line")).includes("Synced"),
  );
  await shot("31-sync-synced");

  check("another computer's new to-do is accepted", await win.addTask("From Windows"));
  await syncedNow();
  await waitFor("pulled", async () => (await titles()).includes("From Windows"), 10000);
  await wd.keys(s, wd.KEY.Escape);
  const fromWindows = await taskIdByTitle("From Windows");
  await waitFor("row shown", () => visible(row(fromWindows)));
  check("a to-do added on the other computer shows in Today after sync", true);
  await shot("32-sync-pulled-from-other-computer");

  // Offline: work queues, the panel says so, and reconnecting uploads it once.
  serviceDown();
  await addTask("Written offline");
  await openAccount();
  await wd.click(s, ".panel .sync-now-link");
  await waitFor("offline", async () => (await syncState()).state === "offline", 20000);
  await waitFor("offline label", async () =>
    (await wd.text(s, ".panel .sync-line")).includes("Offline · 1 pending"),
  );
  check(
    "offline shows the pending count and keeps the to-do",
    (await titles()).includes("Written offline"),
  );
  await shot("33-sync-offline-pending");
  serviceUp();
  await syncedNow();
  const afterReconnect = await win.titles();
  check(
    "reconnecting uploads the offline to-do exactly once",
    afterReconnect.filter((t) => t === "Written offline").length === 1,
    afterReconnect.join(","),
  );

  // Sign-out with unsynced work warns first and keeps that work for the next sign-in.
  serviceDown();
  await wd.keys(s, wd.KEY.Escape);
  await addTask("Not synced yet");
  await openAccount();
  await wd.click(s, ".panel .sync-now-link");
  await waitFor("offline again", async () => (await syncState()).pending > 0, 20000);
  const warned = async () => (await wd.text(s, ".panel")).includes("1 change not yet synced");
  await waitFor("pending warning", async () => {
    if (!(await warned())) await wd.click(s, ".panel .sign-out").catch(() => undefined);
    await sleep(300);
    return warned();
  });
  check("sign-out with unsynced work warns with Sync now / Sign out anyway", true);
  await shot("34-sync-signout-pending");
  await wd.click(s, ".panel .sign-out-anyway");
  await waitFor("ana signed out", async () => (await authState()).status === "signedOut");
  check(
    "after moving, the signed-out profile no longer holds the moved to-dos",
    (await titles()).length === 0,
    (await titles()).join(","),
  );

  // Account B on the same computer sees nothing of A's.
  serviceUp();
  clerk.user = { sub: "user_ben", email: "ben@example.com" };
  await wd.click(s, ".panel .btn.solid");
  await waitFor("ben signed in", async () => (await authState()).status === "signedIn", 15000);
  await syncedNow();
  check(
    "account B starts empty: none of A's to-dos or sessions",
    (await titles()).length === 0 &&
      (await snap()).today.pomodoros === 0 &&
      (await syncState()).mergeOffer === null,
    (await titles()).join(","),
  );
  await shot("35-sync-account-b-empty");
  await wd.keys(s, wd.KEY.Escape);
  await addTask("Ben's task");
  await openAccount();
  await syncedNow();
  const ben = otherComputer("user_ben", "ben@example.com");
  check(
    "A's unsynced work never uploads under B",
    JSON.stringify(await ben.titles()) === JSON.stringify(["Ben's task"]),
    (await ben.titles()).join(","),
  );
  await wd.click(s, ".panel .sign-out");
  await waitFor("ben signed out", async () => (await authState()).status === "signedOut");

  clerk.user = { sub: "user_ana", email: "ana@example.com" };
  await wd.click(s, ".panel .btn.solid");
  await waitFor("ana back", async () => (await authState()).status === "signedIn", 15000);
  await syncedNow();
  const anaAll = [...merged, "From Windows", "Not synced yet", "Written offline"].sort();
  check(
    "back on A, the kept unsynced change uploads to A only",
    JSON.stringify(await titles()) === JSON.stringify(anaAll) &&
      (await win.titles()).includes("Not synced yet") &&
      !(await ben.titles()).includes("Not synced yet"),
    (await titles()).join(","),
  );
  await shot("36-sync-account-a-back");

  // A delete confirmation never outlives the panel: closing it and adding offline work in
  // between can't leave a stale "everything is synced" promise on screen.
  await wd.click(s, ".panel .panel-link:not(.sync-now-link)");
  await waitFor("delete warning shown", () => visible(".panel .btn.danger"));
  await wd.keys(s, wd.KEY.Escape);
  await waitFor("panel closed", async () => !(await visible('[data-slot="popover-content"]')));
  serviceDown();
  await addTask("Offline before delete");
  await openAccount();
  check(
    "reopening the panel after an offline edit shows no stale delete confirmation",
    !(await visible(".panel .btn.danger")),
  );
  await wd.click(s, ".panel .panel-link:not(.sync-now-link)");
  await waitFor("unsynced delete warning", async () =>
    (await wd.text(s, ".panel")).includes("1 change from this computer hasn't synced"),
  );
  check("the delete warning counts the new unsynced change", true);
  await shot("37a-sync-delete-warns-unsynced");
  await wd.click(s, ".panel .btn.quiet");
  serviceUp();
  await syncedNow();
  anaAll.push("Offline before delete");
  anaAll.sort();

  // Deleting this computer's copy, then signing in again, restores A from the service.
  const effort = async () =>
    JSON.stringify(
      (await snap()).tasks.map((t) => [t.title, t.pomodoros, t.focusMs, t.partialMs]).sort(),
    );
  const effortBefore = await effort();
  await wd.click(s, ".panel .panel-link:not(.sync-now-link)");
  await waitFor("delete warning", async () =>
    (await wd.text(s, ".panel")).includes("Everything here is synced"),
  );
  await shot("37-sync-delete-confirm");
  await wd.click(s, ".panel .btn.danger");
  await waitFor("deleted", async () => (await authState()).status === "signedOut");
  await wd.click(s, ".panel .btn.solid");
  await waitFor("ana restored", async () => (await authState()).status === "signedIn", 15000);
  await waitFor(
    "restored from sync",
    async () => JSON.stringify(await titles()) === JSON.stringify(anaAll),
    20000,
  );
  check("signing back in restores A's to-dos from the sync service", true);
  const effortAfter = await effort();
  check(
    "restored Pomodoros and focus minutes, extra focus included, match exactly",
    effortAfter === effortBefore,
    effortAfter,
  );
  await wd.keys(s, wd.KEY.Escape);
  await shot("38-sync-restored-today");
  serviceDown();
  clerk.stop();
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
