import {
  type FormEvent,
  type ReactNode,
  useCallback,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import { api } from "../lib/api";
import { clock, completionLine, effort, hhmm, type Live, pastFocusReceipt } from "../lib/format";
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
  now: number;
  hidden: boolean;
  run: (command: () => Promise<Snapshot>) => Promise<boolean>;
  openScene: () => void;
  onTaskAdded: () => void;
  upNext?: ReactNode;
}

function Countdown({ ms }: { ms: number }) {
  const time = clock(ms);
  return (
    <span className="countdown" role="timer" aria-label={time}>
      <span aria-hidden="true">
        <span>{time[0]}</span>
        <span>{time[1]}</span>:<span>{time[3]}</span>
        <span>{time[4]}</span>
      </span>
    </span>
  );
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

export function Today({
  snapshot,
  live,
  now,
  hidden,
  run,
  openScene,
  onTaskAdded,
  upNext,
}: TodayProps) {
  const [title, setTitle] = useState("");
  const pointerAdd = useRef(false);
  const [newTaskId, setNewTaskId] = useState<string | null>(null);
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
  const activeTask = running ? s.tasks.find((t) => t.id === s.taskId) : null;
  const open = s.tasks.filter((t) => t !== activeTask && t.doneAt === null);
  const done = s.tasks.filter((t) => t !== activeTask && t.doneAt !== null);
  const receipt = s.phase === "focusOver" ? pastFocusReceipt(s.gapStartMs, now) : null;
  const complete = s.phase === "focusOver" && !receipt;
  const ready = canStart && !running && !complete;
  const offer = freshOffer(s);
  const lastControl = useRef<HTMLElement | null>(null);

  useLayoutEffect(() => {
    const previous = lastControl.current;
    if (!previous || previous.isConnected) return;
    lastControl.current = null;
    if (!hidden && document.activeElement === document.body) phaseTarget()?.focus();
  });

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
    const animate = pointerAdd.current;
    pointerAdd.current = false;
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
    let added: string | null = null;
    const ok = await run(async () => {
      const after = await api.createTask(trimmed, estimate);
      if (animate && !window.matchMedia("(prefers-reduced-motion: reduce)").matches) {
        const known = new Set(s.tasks.map((t) => t.id));
        added = after.tasks.find((t) => !known.has(t.id))?.id ?? null;
      }
      return after;
    });
    if (ok) {
      setTitle("");
      setNewTaskId(added);
      onTaskAdded();
    }
  };

  const startOn = async (task: TaskView) => {
    if (await run(() => api.startFocus(task.id))) openScene();
  };

  const activeControls = (
    <>
      <span className={s.paused ? "rclock paused" : "rclock"}>
        <Countdown ms={live.remainingMs} />
        <span className="sr-only"> left</span>
      </span>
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
      <li
        key={t.id}
        className={cls}
        data-task-id={t.id}
        onAnimationEnd={newTaskId === t.id ? () => setNewTaskId(null) : undefined}
      >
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
            {!active || t.focusMs > 0 ? <span className="effort-text">{effort(t)}</span> : null}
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
      onFocusCapture={(event) => {
        lastControl.current = event.target;
      }}
      data-hidden={hidden || undefined}
      inert={hidden}
    >
      <div className="ledger">
        <LedgerNav onOpen={openEdit}>
          {complete ? (
            <div className="cycle-card completion" data-name="outside-cycle">
              <h1 className="sent done-summary">{completionLine(s)}</h1>
              {s.taskTitle ? <strong>{s.taskTitle}</strong> : null}
              <p>Extra time isn’t counted{s.badge ? " · Break waiting" : ""}</p>
              <div className="acts">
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
                <button
                  type="button"
                  className="ghost-btn"
                  onClick={() => run(() => api.startFocus(null))}
                >
                  Start next focus
                </button>
              </div>
            </div>
          ) : running ? (
            <>
              <h1 className="sent">In focus</h1>
              <p className="sub">
                {s.deadlineMs !== null ? `ends ${hhmm(s.deadlineMs)}` : "Paused"}
              </p>
              <ul className="list live-task" aria-label="Current focus">
                {activeTask ? (
                  row(activeTask)
                ) : (
                  <li className="row is-active untitled" data-task-id="untitled">
                    <span className="check ghost" aria-hidden="true" />
                    <div style={{ minWidth: 0 }}>
                      <div className="rt">Focus without a task</div>
                      <div className="rm">Play a to-do to name this focus</div>
                      <div className="fuse">
                        <span style={{ transform: `scaleX(${live.progress})` }} />
                      </div>
                    </div>
                    <div className="rr">{activeControls}</div>
                  </li>
                )}
              </ul>
            </>
          ) : s.phase === "break" ? (
            <h1 className="sent" tabIndex={-1} data-phase-target>
              Break ·{" "}
              <span className="mark clock">
                <Countdown ms={live.remainingMs} />
              </span>{" "}
              left
            </h1>
          ) : s.phase === "gapPending" ? (
            <h1 className="sent">You were away. Keep or discard that time?</h1>
          ) : (
            <h1 className="sent">
              {open.length ? `${open.length} open today` : "What’s first today?"}
            </h1>
          )}
          {s.phase === "breakOver" ? <p className="sub">Break ended</p> : null}
          <form className="qa" autoComplete="off" onSubmit={add}>
            <input
              value={title}
              onChange={(e) => {
                setTitle(e.target.value);
                if (error) setError(null);
              }}
              placeholder="Add a to-do"
              aria-label="New to-do"
              aria-invalid={error ? true : undefined}
              maxLength={200}
            />
            <EffortSelect value={estimate} onValueChange={setEstimate} />
            <button
              type="submit"
              className="add"
              data-ready={!!title.trim() || undefined}
              onClick={(e) => {
                pointerAdd.current = e.detail > 0;
              }}
            >
              Add
            </button>
          </form>
          {error ? (
            <p className="qa-error" role="alert">
              {error}
            </p>
          ) : null}

          <div className="ledger-tools">
            {ready ? (
              <div className="just">
                <button
                  type="button"
                  data-phase-target
                  onClick={async () => {
                    if (await run(() => api.startFocus(null))) openScene();
                  }}
                >
                  Start focus without a task
                </button>
              </div>
            ) : null}
            {upNext}
          </div>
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

          {open.length > 0 ? (
            <ul className="list" aria-label="To-dos">
              {open.map(row)}
            </ul>
          ) : null}
          {done.length > 0 ? (
            <>
              <h2 className="row-heading">Done today and earlier</h2>
              <ul className="list" aria-label="Done">
                {done.map(row)}
              </ul>
            </>
          ) : null}
        </LedgerNav>

        {receipt ? (
          <div className="receipt" data-name="outside-cycle">
            <p>
              {receipt}
              {s.taskTitle ? ` · ${s.taskTitle}` : ""} · Extra time not counted
            </p>
            <button type="button" data-phase-target onClick={() => run(api.startBreak)}>
              Start 5-minute break
            </button>
          </div>
        ) : null}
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
