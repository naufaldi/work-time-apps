import { type FormEvent, type ReactNode, useCallback, useRef, useState } from "react";
import { api } from "../lib/api";
import { clock, completionLine, effort, hhmm, type Live } from "../lib/format";
import { freshNote, freshOffer, titleLength, todoCount } from "../lib/tasks";
import type { Snapshot, TaskView } from "../lib/types";
import {
  Disclosure,
  DoneCheckbox,
  EffortSelect,
  LedgerItem,
  LedgerNav,
  PauseIcon,
  PencilIcon,
  PlayIcon,
  StopIcon,
  showActionToast,
  showToast,
} from "../ui";
import "./Completion.css";
import "./StartFresh.css";
import { TaskEditSheet } from "./TaskEdit";

interface TodayProps {
  snapshot: Snapshot;
  live: Live;
  hidden: boolean;
  run: (command: () => Promise<Snapshot>) => Promise<boolean>;
  openScene: () => void;
  newTaskId: string | null;
  onTaskAdded: (before: Snapshot, after: Snapshot) => void;
  upNext?: ReactNode;
}

function Pips({ done, est }: { done: number; est: number | null }) {
  const n = Math.min(12, Math.max(done, est ?? 0));
  if (n === 0) return null;
  return (
    <span className="pips" aria-hidden="true">
      {Array.from({ length: n }, (_, i) => (
        // biome-ignore lint/suspicious/noArrayIndexKey: pips are positional and never reorder
        <i key={i} className={i < done ? "on" : ""} />
      ))}
    </span>
  );
}

function Sentence({ snapshot, live }: { snapshot: Snapshot; live: Live }) {
  const subject = snapshot.taskTitle ?? "untitled focus";
  switch (snapshot.phase) {
    case "focus":
      return snapshot.paused ? (
        <>
          <span className="soft">Paused on</span> <span className="mark">{subject}</span>{" "}
          <span className="soft">with</span>{" "}
          <span className="mark clock">{clock(live.remainingMs)}</span>{" "}
          <span className="soft">left.</span>
        </>
      ) : (
        <>
          <span className="soft">You’re on</span> <span className="mark">{subject}</span>{" "}
          <span className="sent-tail">
            <span className="soft">with</span>{" "}
            <span className="mark clock">{clock(live.remainingMs)}</span>{" "}
            <span className="soft">to go.</span>
          </span>
        </>
      );
    case "focusOver":
      return (
        <>
          <span className="soft">Focus done on</span> <span className="mark">{subject}</span>
          <span className="soft">.</span>{" "}
          <span className="done-summary">{completionLine(snapshot)}.</span>
        </>
      );
    case "break":
      return (
        <>
          <span className="soft">On a break. Back in</span>{" "}
          <span className="mark clock">{clock(live.remainingMs)}</span>
          <span className="soft">.</span>
        </>
      );
    case "breakOver":
      return (
        <>
          <span className="soft">Break’s over.</span> Pick a to-do and press{" "}
          <span className="mark">play</span>.
        </>
      );
    case "gapPending":
      return (
        <>
          <span className="soft">You were away.</span> Keep or discard that time?
        </>
      );
    default:
      return (
        <>
          <span className="soft">Nothing running.</span> Pick a to-do and press{" "}
          <span className="mark">play</span>.
        </>
      );
  }
}

function subline(s: Snapshot): string {
  const open = s.tasks.filter((t) => t.doneAt === null).length;
  const parts = [
    `${open} open`,
    `${s.today.pomodoros} ${s.today.pomodoros === 1 ? "Pomodoro" : "Pomodoros"} today`,
  ];
  if (s.phase === "focus" && s.deadlineMs !== null) parts.unshift(`ends ${hhmm(s.deadlineMs)}`);
  parts.push("adding a to-do never stops the timer");
  return parts.join(" · ");
}

export function Today({
  snapshot,
  live,
  hidden,
  run,
  openScene,
  newTaskId,
  onTaskAdded,
  upNext,
}: TodayProps) {
  const [title, setTitle] = useState("");
  const [estimate, setEstimate] = useState(2);
  const [error, setError] = useState<string | null>(null);
  const [editing, setEditing] = useState<string | null>(null);
  const section = useRef<HTMLElement | null>(null);
  const s = snapshot;
  const opener = useRef<HTMLElement | null>(null);
  const closeEdit = useCallback(() => setEditing(null), []);
  const openEdit = useCallback((taskId: string) => {
    opener.current = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    setEditing(taskId);
  }, []);
  const phaseTarget = useCallback(
    () =>
      section.current?.querySelector<HTMLElement>("[data-phase-target]") ??
      section.current?.querySelector<HTMLElement>(".qa input") ??
      null,
    [],
  );
  const editFinalFocus = useCallback(() => {
    const el = opener.current;
    return el?.isConnected ? el : phaseTarget();
  }, [phaseTarget]);
  const running = s.phase === "focus";
  const canStart = s.phase !== "break" && s.phase !== "gapPending";
  const open = s.tasks.filter((t) => t.doneAt === null);
  const done = s.tasks.filter((t) => t.doneAt !== null);
  const offer = freshOffer(s);

  const startFresh = async () => {
    if (!offer) return;
    let after: Snapshot | null = null;
    const ok = await run(async () => {
      after = await api.archiveTasks(offer.ids);
      return after;
    });
    if (!ok || !after) return;
    const archivedNow = new Set((after as Snapshot).archived.map((t) => t.id));
    const moved = offer.ids.filter((id) => archivedNow.has(id));
    if (moved.length === 0) return;
    showActionToast(`Archived ${todoCount(moved.length)} · History kept`, {
      label: "Undo",
      onAction: () => run(() => api.restoreTasks(moved)),
    });
  };

  const restore = async (task: TaskView) => {
    if (await run(() => api.restoreTasks([task.id]))) showToast(`${task.title} is back in Today`);
  };

  const add = async (e: FormEvent) => {
    e.preventDefault();
    const trimmed = title.trim();
    if (!trimmed) {
      setError("Give the to-do a title.");
      return;
    }
    if (titleLength(trimmed) > 120) {
      setError("Keep the title under 120 characters.");
      return;
    }
    setError(null);
    const before = s;
    let after: Snapshot | null = null;
    const ok = await run(async () => {
      after = await api.createTask(trimmed, estimate);
      return after;
    });
    if (ok && after) {
      setTitle("");
      onTaskAdded(before, after);
    }
  };

  const startOn = async (task: TaskView) => {
    if (await run(() => api.startFocus(task.id))) openScene();
  };

  const activeControls = (
    <>
      <span className={s.paused ? "rclock paused" : "rclock"}>{clock(live.remainingMs)}</span>
      <button
        type="button"
        className="ib"
        data-phase-target
        aria-label={s.paused ? "Resume focus" : "Pause focus"}
        onClick={() => run(s.paused ? api.resume : api.pause)}
      >
        {s.paused ? <PlayIcon /> : <PauseIcon />}
      </button>
      <button
        type="button"
        className="ib"
        aria-label="Finish now, count as partial"
        onClick={() => run(api.finish)}
      >
        <StopIcon />
      </button>
      <button type="button" className="go" onClick={openScene}>
        <span>
          <PlayIcon />
        </span>
        Scene
      </button>
    </>
  );

  const row = (t: TaskView) => {
    const active = running && s.taskId === t.id;
    const isDone = t.doneAt !== null;
    const cls = ["row", active && "is-active", isDone && "is-done", newTaskId === t.id && "is-new"]
      .filter(Boolean)
      .join(" ");
    return (
      <li key={t.id} className={cls} data-task-id={t.id}>
        <DoneCheckbox
          title={t.title}
          checked={isDone}
          onCheckedChange={(next) => run(() => api.setTaskDone(t.id, next))}
        />
        <div style={{ minWidth: 0 }}>
          <LedgerItem value={t.id} className="rt" title={t.title} aria-label={`Edit ${t.title}`}>
            <span className="rt-text">{t.title}</span>
            <PencilIcon />
          </LedgerItem>
          <div className="rm">
            <Pips done={t.pomodoros} est={t.estimate} />
            {t.estimate !== null ? (
              <span className="est">
                {t.pomodoros} / {t.estimate} 🍅
              </span>
            ) : null}
            <span className="effort-text">{effort(t)}</span>
            {active ? <span>{s.paused ? "paused" : "focusing now"}</span> : null}
          </div>
          {active ? (
            <div className="fuse">
              <span style={{ transform: `scaleX(${live.progress})` }} />
            </div>
          ) : null}
        </div>
        <div className="rr">
          {active ? (
            activeControls
          ) : isDone ? null : (
            <button
              type="button"
              className="play"
              aria-label={`Start focus on ${t.title}`}
              disabled={!canStart}
              onClick={() => startOn(t)}
            >
              <span>
                <PlayIcon />
              </span>
            </button>
          )}
        </div>
      </li>
    );
  };

  return (
    <section
      ref={section}
      className="view today"
      aria-label="Today"
      data-hidden={hidden || undefined}
      inert={hidden}
    >
      <div className="ledger">
        <h1 className="sent">
          <Sentence snapshot={s} live={live} />
        </h1>
        <p className="sub">{subline(s)}</p>
        {upNext}

        {s.phase === "focusOver" ? (
          <div className="cycle-card" data-name="outside-cycle">
            <p>
              <b>Outside the cycle</b> · not counted
              {s.badge ? " · break waiting" : ""}
            </p>
            <div className="acts">
              <button
                type="button"
                className="ghost-btn"
                onClick={() => run(() => api.startFocus(null))}
              >
                Start next focus
              </button>
              <button
                type="button"
                className="go"
                data-phase-target
                onClick={() => run(api.startBreak)}
              >
                <span>
                  <PlayIcon />
                </span>
                Start 5-minute break
              </button>
            </div>
          </div>
        ) : null}
        {s.phase === "break" && s.breakDeadlineMs !== null ? (
          <div className="cycle-card" data-name="break">
            <h2 className="break-head" tabIndex={-1} data-phase-target>
              Break · {clock(live.remainingMs)} left
            </h2>
            <p>Until {hhmm(s.breakDeadlineMs)} · always the full 5 minutes</p>
          </div>
        ) : null}

        {s.phase === "breakOver" ? (
          <div className="cycle-card" data-name="break-over">
            <p>
              <b>Break’s over.</b> Start the next focus when you’re ready.
            </p>
            <div className="acts">
              <button
                type="button"
                className="go"
                data-phase-target
                onClick={() => run(() => api.startFocus(null))}
              >
                <span>
                  <PlayIcon />
                </span>
                Start focus
              </button>
            </div>
          </div>
        ) : null}

        {offer ? (
          <div className="cycle-card fresh-card" data-name="start-fresh">
            <p>
              <b>{todoCount(offer.ids.length)} from before today</b>
              {offer.done > 0 ? ` · ${offer.open} open, ${offer.done} done` : ""}
              <span className="fresh-note">{freshNote(offer.ids.length)}</span>
            </p>
            <div className="acts">
              <button
                type="button"
                className="ghost-btn"
                aria-label={`Start fresh: archive ${todoCount(offer.ids.length)} from before today`}
                onClick={startFresh}
              >
                Start fresh
              </button>
            </div>
          </div>
        ) : null}

        <form className="qa" autoComplete="off" onSubmit={add}>
          <input
            value={title}
            onChange={(e) => {
              setTitle(e.target.value);
              if (error) setError(null);
            }}
            placeholder="Add a to-do — doesn’t touch the timer"
            aria-label="New to-do"
            aria-invalid={error ? true : undefined}
            maxLength={200}
          />
          <EffortSelect value={estimate} onValueChange={setEstimate} />
          <button type="submit" className="add">
            Add
          </button>
        </form>
        {error ? (
          <p className="qa-error" role="alert">
            {error}
          </p>
        ) : null}

        <LedgerNav onOpen={openEdit}>
          <ul className="list" aria-label="To-dos">
            {running && s.taskId === null ? (
              <li className="row is-active untitled" data-task-id="untitled">
                <span className="check ghost" aria-hidden="true" />
                <div style={{ minWidth: 0 }}>
                  <div className="rt">Untitled focus</div>
                  <div className="rm">
                    Press play on a to-do to give this run its name — time carries over
                  </div>
                  <div className="fuse">
                    <span style={{ transform: `scaleX(${live.progress})` }} />
                  </div>
                </div>
                <div className="rr">{activeControls}</div>
              </li>
            ) : null}
            {open.map(row)}
            {open.length === 0 && !(running && s.taskId === null) ? (
              <li className="empty">No to-dos yet. Add one above, or just focus.</li>
            ) : null}
          </ul>
          {done.length > 0 ? (
            <>
              <h2 className="row-heading">Done today and earlier</h2>
              <ul className="list" aria-label="Done">
                {done.map(row)}
              </ul>
            </>
          ) : null}
        </LedgerNav>

        {s.archived.length > 0 ? (
          <Disclosure
            className="archived"
            triggerClassName="archived-head"
            panelClassName="archived-panel"
            trigger={
              <>
                <span className="archived-title">Archived</span>
                <span className="archived-count">{s.archived.length}</span>
                <i className="archived-chevron" aria-hidden="true" />
              </>
            }
            triggerLabel={`Archived to-dos, ${s.archived.length}`}
          >
            <ul className="archived-list" aria-label="Archived to-dos">
              {s.archived.map((t) => (
                <li key={t.id} className="archived-row" data-task-id={t.id}>
                  <div style={{ minWidth: 0 }}>
                    <span className="archived-row-title" title={t.title}>
                      {t.title}
                    </span>
                    <span className="archived-row-meta">
                      {t.doneAt !== null ? "done · " : ""}
                      {effort(t)}
                    </span>
                  </div>
                  <button
                    type="button"
                    className="ghost-btn"
                    aria-label={`Restore ${t.title}`}
                    onClick={() => restore(t)}
                  >
                    Restore
                  </button>
                </li>
              ))}
            </ul>
          </Disclosure>
        ) : null}

        {s.phase === "idle" || s.phase === "breakOver" || s.phase === "focusOver" ? (
          <div className="just">
            <span>No task in mind?</span>
            <button
              type="button"
              data-phase-target={s.phase === "breakOver" ? undefined : true}
              onClick={async () => {
                if (await run(() => api.startFocus(null))) openScene();
              }}
            >
              Just focus, name it later
            </button>
          </div>
        ) : null}
      </div>
      <TaskEditSheet
        snapshot={s}
        taskId={editing}
        onClose={closeEdit}
        run={run}
        finalFocus={editFinalFocus}
      />
    </section>
  );
}
