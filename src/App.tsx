import { useCallback, useState } from "react";
import { api, isPreview } from "./lib/api";
import { clock, live as liveOf, since } from "./lib/format";
import type { Snapshot } from "./lib/types";
import { useTimer } from "./lib/useTimer";
import { type Surface, showToast, Toasts, useShortcut, ViewSwitch } from "./ui";
import { Account } from "./views/Account";
import { ExtraFocusSheet, GapPrompt, QuitConfirm } from "./views/Overlays";
import { Scene } from "./views/Scene";
import { Today } from "./views/Today";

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
  const { snapshot, auth, now, run, runAuth } = useTimer(() => setQuitOpen(true));

  const primary = useCallback(() => {
    if (!snapshot) return;
    switch (snapshot.phase) {
      case "idle":
      case "breakOver":
        run(() => api.startFocus(null));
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
  }, [snapshot, run]);

  useShortcut("t", () => setSurface("today"), {
    description: "Show Today",
    when: () => surface === "scene",
  });
  useShortcut("escape", () => setSurface("today"), {
    description: "Back to Today",
    when: () => surface === "scene",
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
  const mini =
    snapshot.phase === "focus" || snapshot.phase === "break"
      ? clock(live.remainingMs)
      : snapshot.phase === "focusOver"
        ? since(live.sinceMs)
        : "";
  const isScene = surface === "scene";

  return (
    <div className={isScene ? "app is-scene" : "app"} data-phase={snapshot.phase}>
      <Today
        snapshot={snapshot}
        live={live}
        hidden={isScene}
        run={run}
        openScene={() => setSurface("scene")}
        newTaskId={newTaskId}
        onTaskAdded={onTaskAdded}
      />
      <Scene
        snapshot={snapshot}
        live={live}
        hidden={!isScene}
        run={run}
        primary={primary}
        backToToday={() => setSurface("today")}
        onTaskAdded={onTaskAdded}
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
          {snapshot.today.pomodoros === 0 ? "No Pomodoros yet today" : null}
        </span>
        <Account auth={auth} snapshot={snapshot} runAuth={runAuth} />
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
      <GapPrompt snapshot={snapshot} run={run} />
      <ExtraFocusSheet snapshot={snapshot} run={run} />
      <QuitConfirm open={quitOpen} onClose={() => setQuitOpen(false)} />
      <Toasts />
    </div>
  );
}
