import { useEffect, useRef, useState } from "react";
import { api } from "../lib/api";
import { dial, live as liveOf } from "../lib/format";
import { miniDetail, miniPrimary, miniTask } from "../lib/mini";
import type { MiniView } from "../lib/types";
import { useSnapshotClock } from "../lib/useTimer";
import { CupIcon, PauseIcon, PlayIcon, SettingSwitch, showToast, Toasts } from "../ui";
import "./Completion.css";
import { kind } from "./Scene";

const DOUBLE_CLICK_MS = 500;

/** US-122: the compact window. Same snapshot and clock as Today and Scene, one action. */
export function Mini() {
  const { snapshot, now, run } = useSnapshotClock();
  const [view, setView] = useState<MiniView | null>(null);
  const lastPress = useRef(-Infinity);

  useEffect(() => {
    api.miniState().then(setView, () => undefined);
  }, []);

  if (!snapshot) return <main className="mini-win" aria-busy="true" />;

  const live = liveOf(snapshot, now);
  const primary = miniPrimary(snapshot);
  const task = miniTask(snapshot);
  const detail = miniDetail(snapshot);
  const untitled = snapshot.taskTitle === null && task === "Untitled";
  const icon =
    primary.action === "pause" ? (
      <PauseIcon />
    ) : primary.action === "startBreak" || snapshot.phase === "break" ? (
      <CupIcon />
    ) : (
      <PlayIcon />
    );

  // The button relabels as soon as the snapshot arrives, so the second click of a double click
  // would otherwise undo the first (Pause → Resume). One gesture is one action.
  const press = () => {
    const action = primary.action;
    const t = performance.now();
    if (!action || t - lastPress.current < DOUBLE_CLICK_MS) return;
    lastPress.current = t;
    run(() => api.miniPrimary(action));
  };

  const setOnTop = async (alwaysOnTop: boolean) => {
    try {
      setView(await api.miniSetOnTop(alwaysOnTop));
    } catch {
      showToast("Couldn't change Always on top. Try again.");
    }
  };

  return (
    <main className="mini-win" data-phase={snapshot.phase} aria-label="Work Time mini window">
      <div className="mini-top">
        <span className="mini-kind">
          <span className="mini-dot" aria-hidden="true" />
          {kind(snapshot)}
          {snapshot.badge ? <b className="mini-badge"> · break waiting</b> : null}
        </span>
        <SettingSwitch
          label="On top"
          checked={view?.alwaysOnTop ?? false}
          disabled={view === null}
          onCheckedChange={setOnTop}
        />
      </div>
      <div className="mini-clock">
        <span className="mini-time">{dial(snapshot, live)}</span>
      </div>
      <p className={untitled ? "mini-task untitled" : "mini-task"} title={task}>
        {task}
      </p>
      {detail ? <p className="mini-done">{detail}</p> : null}
      <div className="mini-acts">
        <button
          type="button"
          className="pill mini-pill"
          disabled={primary.action === null}
          onClick={press}
        >
          <span className="dot">{icon}</span>
          {primary.text}
        </button>
        <button type="button" className="btn quiet mini-show" onClick={() => api.miniShowMain()}>
          Open app
        </button>
      </div>
      <Toasts />
    </main>
  );
}
