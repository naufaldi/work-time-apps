import { type FormEvent, useEffect, useRef, useState } from "react";
import { api } from "../lib/api";
import type { Snapshot, TaskView } from "../lib/types";
import { Disclosure, PlayIcon } from "../ui";
import "./SceneNotebook.css";

interface SceneNotebookProps {
  snapshot: Snapshot;
  run: (command: () => Promise<Snapshot>) => Promise<boolean>;
  onTaskAdded: (before: Snapshot, after: Snapshot) => void;
  /** Category a focus started here is tagged with when it begins a new session (P15). */
  nextCategory: string;
}

/** The taped Today notebook on Scene: open count, on-demand open-task list with a play per
 * to-do, and quick add. */
export function SceneNotebook({ snapshot, run, onTaskAdded, nextCategory }: SceneNotebookProps) {
  const [open, setOpen] = useState(false);
  const [jot, setJot] = useState("");
  const list = useRef<HTMLUListElement>(null);
  /** A focused play that started its to-do; it leaves once its row turns active. */
  const pressed = useRef<HTMLButtonElement | null>(null);
  const s = snapshot;
  const openTasks = s.tasks.filter((t) => t.doneAt === null);
  const activeId = s.phase === "focus" ? s.taskId : null;
  const canStart = s.phase !== "break" && s.phase !== "gapPending";

  const startOn = async (task: TaskView, button: HTMLButtonElement) => {
    const hadFocus = document.activeElement === button;
    // A running focus keeps its own session and tag; only a new session takes the chip's tag.
    const category = s.phase === "focus" ? null : nextCategory;
    const ok = await run(() => api.startFocus(task.id, category));
    if (ok && hadFocus) {
      pressed.current = button;
      returnFocus();
    }
  };

  // The focused play leaves with its row's new active state; keep focus in the list.
  const returnFocus = () => {
    const button = pressed.current;
    if (!button || button.isConnected) return;
    pressed.current = null;
    const at = document.activeElement;
    if (!at || at === document.body) list.current?.focus({ preventScroll: true });
  };
  useEffect(returnFocus);

  const addJot = async (e: FormEvent) => {
    e.preventDefault();
    const t = jot.trim();
    if (!t) return;
    const before = s;
    let after: Snapshot | null = null;
    const ok = await run(async () => {
      after = await api.createTask(t, null);
      return after;
    });
    if (ok && after) {
      setJot("");
      onTaskAdded(before, after);
    }
  };

  return (
    <section
      className={open ? "scene-notebook is-open" : "scene-notebook"}
      data-name="scene-notebook"
      data-open={open || undefined}
      aria-label="Today notebook"
    >
      <Disclosure
        open={open}
        onOpenChange={setOpen}
        className="scene-notebook-fold"
        triggerClassName="scene-notebook-head"
        panelClassName="scene-notebook-panel"
        triggerLabel={`Today, ${openTasks.length} open — ${open ? "hide list" : "show list"}`}
        trigger={
          <>
            <span className="scene-notebook-title">Today</span>
            <span className="scene-notebook-count">{openTasks.length} open</span>
            <span className="scene-notebook-toggle">
              <span className="scene-notebook-toggle-text">{open ? "Hide list" : "Show list"}</span>
              <i className="scene-notebook-chevron" aria-hidden="true" />
            </span>
          </>
        }
      >
        {openTasks.length === 0 ? (
          <p className="scene-notebook-empty">Nothing open in Today. Jot a to-do below.</p>
        ) : (
          <ul
            ref={list}
            className="scene-notebook-list"
            aria-label="Open tasks in Today"
            // biome-ignore lint/a11y/noNoninteractiveTabindex: the bounded task list is a scroll region, keeps a keyboard stop when every play is disabled, and takes focus back after a play
            tabIndex={0}
          >
            {openTasks.map((t) => {
              const active = t.id === activeId;
              return (
                <li
                  key={t.id}
                  className={active ? "scene-notebook-row is-active" : "scene-notebook-row"}
                  aria-current={active ? "true" : undefined}
                >
                  <span className="scene-notebook-dot" aria-hidden="true" />
                  <span className="scene-notebook-row-title">{t.title}</span>
                  {active ? (
                    <span className="scene-notebook-row-meta">
                      {s.paused ? "Paused" : "Focusing"}
                    </span>
                  ) : (
                    <>
                      {t.estimate !== null ? (
                        <span className="scene-notebook-row-meta">
                          {t.pomodoros} / {t.estimate} 🍅
                        </span>
                      ) : null}
                      <button
                        type="button"
                        className="play scene-notebook-play"
                        aria-label={`Start focus on ${t.title}`}
                        disabled={!canStart}
                        onClick={(e) => startOn(t, e.currentTarget)}
                      >
                        <span>
                          <PlayIcon />
                        </span>
                      </button>
                    </>
                  )}
                </li>
              );
            })}
          </ul>
        )}
      </Disclosure>
      <form className="slip" autoComplete="off" onSubmit={addJot}>
        <input
          value={jot}
          onChange={(e) => setJot(e.target.value)}
          placeholder="Jot a to-do — the timer keeps running"
          aria-label="New to-do from the scene"
          maxLength={120}
        />
        <button type="submit">Add to Today</button>
      </form>
    </section>
  );
}
