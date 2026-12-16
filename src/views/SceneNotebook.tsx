import { type FormEvent, useState } from "react";
import { api } from "../lib/api";
import type { Snapshot } from "../lib/types";
import { Disclosure } from "../ui";
import "./SceneNotebook.css";

interface SceneNotebookProps {
  snapshot: Snapshot;
  run: (command: () => Promise<Snapshot>) => Promise<boolean>;
  onTaskAdded: (before: Snapshot, after: Snapshot) => void;
}

/** The taped Today notebook on Scene: open count, on-demand open-task list, and quick add. */
export function SceneNotebook({ snapshot, run, onTaskAdded }: SceneNotebookProps) {
  const [open, setOpen] = useState(false);
  const [jot, setJot] = useState("");
  const s = snapshot;
  const openTasks = s.tasks.filter((t) => t.doneAt === null);
  const activeId = s.phase === "focus" ? s.taskId : null;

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
          // biome-ignore lint/a11y/noNoninteractiveTabindex: the bounded task list is a scroll region and needs a keyboard focus stop
          <ul className="scene-notebook-list" aria-label="Open tasks in Today" tabIndex={0}>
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
                    <span className="scene-notebook-row-meta">Focusing</span>
                  ) : t.estimate !== null ? (
                    <span className="scene-notebook-row-meta">
                      {t.pomodoros} / {t.estimate} 🍅
                    </span>
                  ) : null}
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
