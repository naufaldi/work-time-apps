/**
 * Real-flow check for History (US-119): drives the built Tauri app (e2e-clock feature) through
 * tauri-driver with the clock placed at Monday 14 December 2026, 13:58 local time.
 * Usage: TZ=Asia/Jakarta bun e2e/history.ts <app binary> <data dir> <screens dir> [--before]
 * --before records the same data on a build without History and captures Today only.
 */
import { mkdirSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { Subprocess } from "bun";
import type { AuthView, HistoryWeek, Snapshot } from "../src/lib/types";
import { startFakeClerk } from "./fake-clerk";
import * as wd from "./webdriver";

const args = process.argv.slice(2);
const before = args.includes("--before");
const [app, dataDir, screensDir] = args.filter((a) => a !== "--before");
if (!app || !dataDir || !screensDir)
  throw new Error("usage: history.ts <app> <data dir> <screens dir> [--before]");
rmSync(dataDir, { recursive: true, force: true });
mkdirSync(dataDir, { recursive: true });
mkdirSync(screensDir, { recursive: true });

const MIN = 60_000;
const PORT = 4444;
/** Local wall time on 2026-12-<d> in the process time zone. */
const at = (d: number, h: number, m: number, sec = 0) => new Date(2026, 11, d, h, m, sec).getTime();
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

/** Launches with the engine clock a little before `target`, then advances to it exactly. */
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
const summary = async () => ({
  pomodoros: await textOf('.hist-summary [data-metric="pomodoros"] dd'),
  tasks: await textOf('.hist-summary [data-metric="tasks"] dd'),
  water: await textOf('.hist-summary [data-metric="water"] dd'),
});
const summaryText = (x: { pomodoros: string; tasks: string; water: string }) =>
  `${x.pomodoros}/${x.tasks}/${x.water}`;
const attr = (css: string, name: string) =>
  wd.exec<string | null>(
    s,
    "const el = document.querySelector(arguments[0]); return el ? el.getAttribute(arguments[1]) : null;",
    [css, name],
  );

async function taskId(title: string) {
  const t = (await snap()).tasks.find((x) => x.title === title);
  if (!t) throw new Error(`no task ${title}`);
  return t.id;
}

async function showToday() {
  await wd.click(s, '[data-name="today"]');
  await waitFor("today visible", () => visible(".today:not([data-hidden])"));
}

async function showHistory() {
  await wd.click(s, '[data-name="history"]');
  await waitFor("history visible", () => visible(".history:not([data-hidden])"));
}

const day = (d: string) => `.wk-day[data-day="${d}"]`;

async function selectDay(d: string) {
  await wd.click(s, day(d));
  await waitFor(
    `${d} loaded`,
    async () =>
      (await textOf(".hist-date")) !== "" &&
      (await attr(day(d), "aria-selected")) === "true" &&
      (await count(".hist-grid")) === 1 &&
      (await count(".hist-summary")) === 1 &&
      (await historyFor(d)) !== null,
  );
}

/** The engine's own answer for a day, to compare with what the screen shows. */
async function historyFor(d: string) {
  const w = await invoke<HistoryWeek & { error?: unknown }>("history_query", { args: { day: d } });
  return w.error ? null : w;
}

const stripText = async () =>
  wd.exec<string[]>(
    s,
    "return [...document.querySelectorAll('.wk-day')].map((b) => b.querySelector('.wk-total').textContent)",
  );

try {
  // Monday 14 December, 13:58: an untitled focus runs its full 25 minutes.
  await launchAt(at(14, 13, 58));
  await wd.click(s, ".just button");
  await waitFor("focus", async () => (await snap()).phase === "focus");
  check("untitled focus starts at 13:58", new Date((await snap()).nowMs).getMinutes() === 58);
  await advance(25 * MIN + 2_000);
  await waitFor("focus over", async () => (await snap()).phase === "focusOver");
  check("25:00 credits one Pomodoro on Monday", (await snap()).today.pomodoros === 1);

  // Tuesday stays empty. Wednesday 10:00: the app is reopened, still outside the cycle.
  await kill();
  await launchAt(at(16, 10, 0));
  await showToday();
  await wd.type(s, ".qa input", "Write spec");
  await wd.click(s, ".qa .add");
  await waitFor("task", async () => (await snap()).tasks.length === 1);
  const spec = await taskId("Write spec");
  await wd.click(s, `li.row[data-task-id="${spec}"] .play`);
  await waitFor("focus on Write spec", async () => (await snap()).taskId === spec);
  await advance(25 * MIN + 2_000);
  await waitFor("focus over", async () => (await snap()).phase === "focusOver");
  await showToday();
  await wd.click(s, ".cycle-card .go");
  await waitFor("break", async () => (await snap()).phase === "break");
  await wd.keys(s, wd.KEY.Escape);
  await advance(5 * MIN + 1_000);
  await waitFor("break over", async () => (await snap()).phase === "breakOver");
  await advance(MIN);
  await showToday();
  await wd.click(s, `li.row[data-task-id="${spec}"] .play`);
  await waitFor("second focus", async () => (await snap()).phase === "focus");
  await advance(18 * MIN);
  await showToday();
  await wd.click(s, `li.row[data-task-id="${spec}"] [aria-label^="Finish now"]`);
  await waitFor("partial", async () => (await snap()).phase === "idle");
  const st = await snap();
  check(
    "Wednesday Today counter: 1 Pomodoro, 43 focus minutes, 18 partial",
    st.today.pomodoros === 1 &&
      Math.floor(st.today.focusMs / MIN) === 43 &&
      Math.floor(st.today.partialMs / MIN) === 18,
    JSON.stringify(st.today),
  );
  await sleep(2600);
  await shot("today-after-data");

  if (!before) {
    // Real controls record Wednesday's completed task and two logged drinks for the summary.
    await showToday();
    await wd.click(s, `li.row[data-task-id="${spec}"] .check`);
    await waitFor(
      "Write spec done",
      async () => (await snap()).tasks.find((t) => t.id === spec)?.doneAt !== null,
    );
    for (const n of [1, 2]) {
      await wd.click(s, ".water-log-one");
      await waitFor(`${n} drink(s) logged`, async () => (await snap()).water.drinksToday === n);
      await sleep(150);
    }

    // History opens on today (Wednesday) with the week strip.
    const t0 = performance.now();
    await showHistory();
    await waitFor(
      "wednesday loaded",
      async () => (await count(".hist-grid")) === 1 && (await count(".hist-summary")) === 1,
    );
    check(
      "History opens on today within 1 s",
      performance.now() - t0 < 1000,
      `${Math.round(performance.now() - t0)} ms`,
    );
    check(
      "the strip runs Mon–Sun with each day's focus",
      JSON.stringify(await stripText()) ===
        JSON.stringify(["25m", "0m", "43m", "0m", "0m", "0m", "0m"]),
      (await stripText()).join(","),
    );
    check("today is selected", (await attr(day("2026-12-16"), "aria-selected")) === "true");
    check(
      "Wednesday totals: 43min focus, 5min break, 1 Pomodoro, 18min partial",
      (await textOf(".tot-focus dd")) === "43min" &&
        (await textOf(".tot-break dd")) === "5min" &&
        (await textOf(".tot-pomodoros dd")) === "1" &&
        (await textOf(".tot-partial dd")) === "18min",
      [".tot-focus dd", ".tot-break dd", ".tot-pomodoros dd", ".tot-partial dd"]
        .map((c) => c)
        .join(" "),
    );
    const wedSummary = await summary();
    check(
      "Wednesday Daily summary: 1 Pomodoro, 1 task completed, 2 drinks logged",
      (await textOf(".hist-summary-title")) === "Daily summary" &&
        (
          await wd.exec<string[]>(
            s,
            "return [...document.querySelectorAll('.hist-summary dt')].map((e) => e.textContent)",
          )
        ).join("|") === "Pomodoros|Tasks completed|Drinks logged" &&
        wedSummary.pomodoros === "1" &&
        wedSummary.tasks === "1" &&
        wedSummary.water === "2",
      summaryText(wedSummary),
    );
    const engineWed = await historyFor("2026-12-16");
    check(
      "the engine's Wednesday summary matches the screen",
      engineWed?.selected.pomodoros === 1 &&
        engineWed?.selected.tasksCompleted === 1 &&
        engineWed?.selected.drinksLogged === 2,
      `${engineWed?.selected.pomodoros}/${engineWed?.selected.tasksCompleted}/${engineWed?.selected.drinksLogged}`,
    );
    check(
      "Wednesday timeline: completed focus, break, partial focus",
      (await count(".tl-entry")) === 3 &&
        (await count('.tl-entry[data-outcome="partial"]')) === 1 &&
        (await count('.tl-entry[data-kind="break"]')) === 1,
      await count(".tl-entry"),
    );
    check(
      "the partial entry adds 18min but no Pomodoro",
      ((await attr('.tl-entry[data-outcome="partial"]', "aria-label")) ?? "").includes(
        "18min · This device · partial",
      ),
      await attr('.tl-entry[data-outcome="partial"]', "aria-label"),
    );
    await shot("history-wednesday");

    // Monday: the 13:58 focus is one 25-minute General entry.
    await selectDay("2026-12-14");
    const mon = (await attr(".tl-entry", "aria-label")) ?? "";
    check(
      "13:58 → 14:23 appears once as 25min",
      (await count(".tl-entry")) === 1,
      await count(".tl-entry"),
    );
    check(
      "entry reads 13:58 → 14:23 · General · 25min with its device",
      mon.includes("13:58 → 14:23 · General · 25min · This device"),
      mon,
    );
    check(
      "Monday totals: Total focus 25min, Total break 0min",
      (await textOf(".tot-focus dd")) === "25min" && (await textOf(".tot-break dd")) === "0min",
    );
    const monSummary = await summary();
    check(
      "Monday Daily summary: 1 Pomodoro, 0 tasks, 0 drinks (not today's live counts)",
      monSummary.pomodoros === "1" && monSummary.tasks === "0" && monSummary.water === "0",
      summaryText(monSummary),
    );
    check(
      "category table: General 100% 25min, Break — 0min",
      (await textOf('.cat-row[data-cat="General"] .cat-share')) === "100%" &&
        (await textOf('.cat-row[data-cat="General"] .cat-time')) === "25min" &&
        (await textOf('.cat-row[data-kind="break"] .cat-share')) === "—" &&
        (await textOf('.cat-row[data-kind="break"] .cat-time')) === "0min",
    );
    const engineMon = await historyFor("2026-12-14");
    check(
      "the screen matches the engine's totals",
      Math.floor((engineMon?.selected.focusMs ?? 0) / MIN) === 25 &&
        engineMon !== null &&
        engineMon.selected.entries.length === 1,
    );
    await shot("history-monday");

    // Arrow key moves to Tuesday, an empty day.
    await wd.keys(s, "\uE014");
    await waitFor(
      "tuesday selected",
      async () => (await attr(day("2026-12-15"), "aria-selected")) === "true",
    );
    await waitFor("tuesday loaded", async () => (await textOf(".tot-focus dd")) === "0min");
    const page = (await textOf(".history")) ?? "";
    const tueSummary = await summary();
    check(
      "an empty day shows zeros and no misleading ratio",
      (await textOf(".tot-break dd")) === "0min" &&
        (await textOf(".tot-pomodoros dd")) === "0" &&
        (await textOf('.cat-row[data-kind="break"] .cat-share')) === "—" &&
        (await count(".tl-entry")) === 0 &&
        (await visible(".tl-empty")) &&
        tueSummary.pomodoros === "0" &&
        tueSummary.tasks === "0" &&
        tueSummary.water === "0" &&
        !/NaN|∞|Infinity|undefined/.test(page),
      summaryText(tueSummary),
    );
    await shot("history-empty-tuesday");

    const weekLayout = () =>
      wd.exec<number[]>(
        s,
        `return [...document.querySelectorAll(".wk-nav button, .wk-day")]
        .flatMap(button => {
          const { x, y, width, height } = button.getBoundingClientRect();
          return [x, y, width, height];
        })`,
      );
    const currentLayout = await weekLayout();
    const selectedBeforeReply = await wd.execAsync<string>(
      s,
      `const done = arguments[arguments.length - 1];
       const previous = document.querySelector(".wk-prev");
       previous.click();
       queueMicrotask(() => {
         previous.click();
         queueMicrotask(() => done(document.querySelector('.wk-day[aria-selected="true"]')?.dataset.day));
       });`,
    );
    check(
      "two quick Previous clicks select two weeks back immediately",
      selectedBeforeReply === "2026-11-30",
      selectedBeforeReply,
    );
    await waitFor("earlier week loaded", async () => (await count(".hist-grid")) === 1);
    check(
      "week buttons stay in place across months",
      JSON.stringify(currentLayout) === JSON.stringify(await weekLayout()),
    );
    await wd.click(s, ".wk-today");
    await waitFor("Wednesday restored", async () => (await textOf(".tot-focus dd")) === "43min");
    check(
      "Today restores the selected day and its focus",
      (await attr(day("2026-12-16"), "aria-selected")) === "true",
    );

    await wd.keys(s, wd.KEY.Escape);
    await waitFor("today after escape", () => visible(".today:not([data-hidden])"));
    check("Escape returns from History to Today", true);

    // Selected profile only: signing in opens the account's own, empty history.
    const clerk = startFakeClerk();
    extraEnv = {
      WORK_TIME_CLERK_ISSUER: clerk.issuer,
      WORK_TIME_CLERK_CLIENT_ID: "client_e2e",
      WORK_TIME_E2E_FAKE_BROWSER: "1",
    };
    await kill();
    await launchAt(at(16, 11, 0));
    await showHistory();
    await waitFor("local history", async () => (await stripText())[0] === "25m");
    const open = () => visible('[data-slot="popover-content"]');
    await waitFor("account panel", async () => {
      if (!(await open())) await wd.click(s, ".acct-trigger").catch(() => undefined);
      await sleep(300);
      return open();
    });
    await wd.click(s, ".panel .btn.solid");
    await waitFor("signed in", async () => (await authState()).status === "signedIn", 15000);
    await wd.keys(s, wd.KEY.Escape);
    await waitFor(
      "account history loaded",
      async () => (await count(".hist-grid")) === 1 && (await stripText())[0] === "0m",
    );
    check(
      "a signed-in account sees only its own empty history",
      JSON.stringify(await stripText()) ===
        JSON.stringify(["0m", "0m", "0m", "0m", "0m", "0m", "0m"]) &&
        (await count(".tl-entry")) === 0,
      (await stripText()).join(","),
    );
    const accountSummary = await summary();
    check(
      "the account's empty history summary is zeros",
      accountSummary.pomodoros === "0" &&
        accountSummary.tasks === "0" &&
        accountSummary.water === "0",
      summaryText(accountSummary),
    );
    const accountSnap = await snap();
    const accountWeek = await historyFor("2026-12-14");
    check(
      "History replies name the profile they were read from, matching the open profile",
      accountSnap.profile !== "local" && accountWeek?.profile === accountSnap.profile,
      `${accountSnap.profile} / ${accountWeek?.profile}`,
    );
    await shot("history-other-profile");
    await waitFor("account panel", async () => {
      if (!(await open())) await wd.click(s, ".acct-trigger").catch(() => undefined);
      await sleep(300);
      return open();
    });
    await wd.click(s, ".panel .sign-out");
    await waitFor("signed out", async () => (await authState()).status === "signedOut");
    await wd.keys(s, wd.KEY.Escape).catch(() => undefined);
    await waitFor(
      "local history again",
      async () => (await stripText())[0] === "25m" && (await stripText())[2] === "43m",
    );
    check("signing out shows this computer's history again", true);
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
