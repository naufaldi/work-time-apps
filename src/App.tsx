import { useCallback, useState } from "react";
import { api, errorMessage, isPreview } from "./lib/api";
import { nextMeeting, viewForAccount } from "./lib/calendar";
import { DEFAULT_CATEGORY } from "./lib/edits";
import { live as liveOf, navClock } from "./lib/format";
import type { Snapshot } from "./lib/types";
import { useCalendar } from "./lib/useCalendar";
import { useTimer } from "./lib/useTimer";
import { MiniIcon, type Surface, showToast, Toasts, useShortcut, ViewSwitch } from "./ui";
import { Account } from "./views/Account";
import { UpNext } from "./views/Calendar";
import { History } from "./views/History";
import { ExtraFocusSheet, GapPrompt, QuitConfirm } from "./views/Overlays";
import { Scene } from "./views/Scene";
import { Today } from "./views/Today";
import { WaterNudge, WaterSplit, WaterTab } from "./views/Water";

function typingOrPressing(): boolean {
  const el = document.activeElement;
  return (
    el instanceof HTMLInputElement ||
    el instanceof HTMLButtonElement ||
    el instanceof HTMLTextAreaElement
  );
}

export function App() {
  const [surface, setSurface] = useState<Surface>("today");
  const [quitOpen, setQuitOpen] = useState(false);
  const [newTaskId, setNewTaskId] = useState<string | null>(null);
  const { snapshot, auth, sync, now, run, edit, runAuth, runSync } = useTimer(() =>
    setQuitOpen(true),
  );
  /** Category the next focus started from Scene is tagged with (P15); never required. */
  const [nextCategory, setNextCategory] = useState(DEFAULT_CATEGORY);
  const calendarAccount = `${auth?.status}:${auth?.account?.id ?? ""}`;
  const { calendar, runCalendar } = useCalendar(calendarAccount);
  // Scene must never draw meetings read for another account: once the account changes, only
  // a view from a later Calendar generation is drawn.
  const [seen, setSeen] = useState(() => ({
    account: calendarAccount,
    view: calendar,
    epoch: calendar?.epoch ?? -1,
  }));
  const tagged = viewForAccount(seen, calendarAccount, calendar);
  if (tagged !== seen) setSeen(tagged);

  const primary = useCallback(() => {
    if (!snapshot) return;
    switch (snapshot.phase) {
      case "idle":
      case "breakOver":
        run(() => api.startFocus(null, nextCategory));
        break;
      case "focus":
        run(snapshot.paused ? api.resume : api.pause);
        break;
      case "focusOver":
        run(api.startBreak);
        break;
      default:
        break;
    }
  }, [snapshot, run, nextCategory]);

  useShortcut("t", () => setSurface("today"), {
    description: "Show Today",
    when: () => surface === "scene",
  });
  useShortcut("escape", () => setSurface("today"), {
    description: "Back to Today",
    when: () => surface === "scene" || surface === "history" || surface === "water",
  });
  useShortcut("space", primary, {
    description: "Start, pause or resume",
    when: () => surface === "scene" && !typingOrPressing(),
  });

  const onTaskAdded = useCallback((before: Snapshot, after: Snapshot) => {
    const known = new Set(before.tasks.map((t) => t.id));
    setNewTaskId(after.tasks.find((t) => !known.has(t.id))?.id ?? null);
    showToast("Added to Today · timer untouched");
  }, []);

  if (!snapshot) return <div className="app" />;

  const live = liveOf(snapshot, now);
  const mini = navClock(snapshot, live);
  const isScene = surface === "scene";
  const meeting = tagged.view ? nextMeeting(tagged.view, now) : null;
  const revision = [
    snapshot.phase,
    snapshot.sessionId,
    snapshot.today.focusMs,
    snapshot.today.pomodoros,
    snapshot.gapEdit?.extraMin,
    sync?.lastSyncedAt,
    snapshot.water.drinksToday,
    snapshot.water.lastDrinkId,
  ].join("|");

  return (
    <div className={isScene ? "app is-scene" : "app"} data-phase={snapshot.phase}>
      <Today
        key={`today:${snapshot.profile}`}
        snapshot={snapshot}
        live={live}
        hidden={surface !== "today"}
        run={run}
        openScene={() => setSurface("scene")}
        newTaskId={newTaskId}
        onTaskAdded={onTaskAdded}
        upNext={calendar ? <UpNext view={calendar} now={now} run={runCalendar} /> : null}
      />
      <Scene
        key={`scene:${snapshot.profile}`}
        snapshot={snapshot}
        live={live}
        hidden={!isScene}
        run={run}
        edit={edit}
        primary={primary}
        backToToday={() => setSurface("today")}
        onTaskAdded={onTaskAdded}
        meeting={meeting}
        nextCategory={nextCategory}
        onNextCategoryChange={setNextCategory}
      />
      <History
        hidden={surface !== "history"}
        nowMs={now}
        profile={snapshot.profile}
        revision={revision}
        tasks={snapshot.tasks}
        categories={snapshot.categories}
        edit={edit}
      />
      <WaterTab
        key={`water:${snapshot.profile}`}
        snapshot={snapshot}
        run={run}
        hidden={surface !== "water"}
      />
      <header className="bar">
        <span className="brand">
          <i aria-hidden="true" />
          Work Time
        </span>
        <ViewSwitch
          value={surface}
          onValueChange={setSurface}
          sceneExtra={<span className="mini">{mini}</span>}
        />
        <div className="sp" />
        <span className="daycount">
          <span className="sr-only">{`${snapshot.today.pomodoros} Pomodoros today`}</span>
          <span className="pips" aria-hidden="true">
            {Array.from({ length: Math.min(12, snapshot.today.pomodoros) }, (_, i) => (
              // biome-ignore lint/suspicious/noArrayIndexKey: pips are positional
              <i key={i} className="on" />
            ))}
          </span>
          {snapshot.today.pomodoros > 1 ? (
            <span className="daycount-n" aria-hidden="true">
              {snapshot.today.pomodoros}
            </span>
          ) : null}
          {snapshot.today.pomodoros === 0 ? (
            <span className="daycount-none">No Pomodoros yet today</span>
          ) : null}
        </span>
        {isPreview ? null : (
          <button
            type="button"
            className="mini-open"
            aria-label="Mini window"
            title="Mini window"
            onClick={() => api.miniOpen().catch((e) => showToast(errorMessage(e)))}
          >
            <MiniIcon />
            <span className="mini-open-label">Mini window</span>
          </button>
        )}
        <WaterSplit
          snapshot={snapshot}
          run={run}
          waterOpen={surface === "water"}
          openWater={() => setSurface("water")}
        />
        <Account auth={auth} sync={sync} snapshot={snapshot} runAuth={runAuth} runSync={runSync} />
      </header>
      {isPreview ? (
        <aside className="preview-bar" aria-label="Browser preview">
          <span>
            <b>Browser preview.</b> Same timer engine, no tray, notifications or sign-in.
          </span>
          <button type="button" onClick={() => run(() => api.previewAdvance(60_000))}>
            +1 min
          </button>
          <button type="button" onClick={() => run(() => api.previewAdvance(5 * 60_000))}>
            +5 min
          </button>
        </aside>
      ) : null}
      <WaterNudge snapshot={snapshot} run={run} />
      <GapPrompt snapshot={snapshot} run={run} />
      <ExtraFocusSheet snapshot={snapshot} run={run} />
      <QuitConfirm open={quitOpen} onClose={() => setQuitOpen(false)} />
      <Toasts />
    </div>
  );
}
