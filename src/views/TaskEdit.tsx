import { type FormEvent, useEffect, useRef, useState } from "react";
import { api } from "../lib/api";
import { effort } from "../lib/format";
import { inPlay, keptEffort, titleLength } from "../lib/tasks";
import type { Snapshot } from "../lib/types";
import { Sheet, SheetClose, showToast } from "../ui";

interface TaskEditSheetProps {
  snapshot: Snapshot;
  taskId: string | null;
  onClose: () => void;
  run: (command: () => Promise<Snapshot>) => Promise<boolean>;
  /** Where focus goes on close (US-124): the opening title, or the phase's target. */
  finalFocus: () => HTMLElement | null;
}

/** Rename or delete one to-do. Never touches the timer (US-128). */
export function TaskEditSheet({ snapshot, taskId, onClose, run, finalFocus }: TaskEditSheetProps) {
  const task = taskId ? (snapshot.tasks.find((t) => t.id === taskId) ?? null) : null;
  const [title, setTitle] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [confirming, setConfirming] = useState(false);
  const [busy, setBusy] = useState(false);
  const deleteButton = useRef<HTMLButtonElement | null>(null);
  const backFromConfirm = useRef(false);
  const openId = task?.id ?? null;
  const tasks = useRef(snapshot.tasks);
  tasks.current = snapshot.tasks;
  /** The saved title the draft started from; a draft still equal to it is untouched. */
  const base = useRef("");
  const draft = useRef("");
  draft.current = title;
  const deleting = useRef(false);
  const savedTitle = task?.title ?? null;

  useEffect(() => {
    if (!openId) return;
    const t = tasks.current.find((x) => x.id === openId)?.title ?? "";
    base.current = t;
    setTitle(t);
    setError(null);
    setConfirming(false);
    deleting.current = false;
  }, [openId]);

  // A rename synced from another computer replaces an untouched draft, so Save can't undo it.
  useEffect(() => {
    if (savedTitle === null || savedTitle === base.current) return;
    if (draft.current === base.current) setTitle(savedTitle);
    base.current = savedTitle;
  }, [savedTitle]);

  useEffect(() => {
    if (!confirming && backFromConfirm.current) {
      backFromConfirm.current = false;
      deleteButton.current?.focus();
    }
  }, [confirming]);

  useEffect(() => {
    if (taskId && !task) {
      if (!deleting.current) showToast("That to-do was deleted on another computer.");
      onClose();
    }
  }, [taskId, task, onClose]);

  const save = async (e: FormEvent) => {
    e.preventDefault();
    if (!task || busy) return;
    const trimmed = title.trim();
    if (!trimmed) {
      setError("Give the to-do a title.");
      return;
    }
    if (titleLength(trimmed) > 120) {
      setError("Keep the title under 120 characters.");
      return;
    }
    if (trimmed === base.current) {
      onClose();
      return;
    }
    setBusy(true);
    const ok = await run(() => api.renameTask(task.id, trimmed));
    setBusy(false);
    if (ok) onClose();
  };

  const remove = async () => {
    if (!task || busy) return;
    setBusy(true);
    deleting.current = true;
    const ok = await run(() => api.deleteTask(task.id));
    if (!ok) deleting.current = false;
    setBusy(false);
    if (ok) onClose();
  };

  const locked = task ? inPlay(snapshot, task.id) : false;

  return (
    <Sheet
      open={task !== null}
      onOpenChange={(next) => {
        if (!next) onClose();
      }}
      title="Edit to-do"
      description={task ? effort(task) : undefined}
      finalFocus={finalFocus}
    >
      {confirming && task ? (
        <div className="task-delete" data-name="delete-confirm">
          <p className="task-delete-q">
            Delete <b>{task.title}</b>? {keptEffort(task)}
          </p>
          <div className="row-acts">
            <button
              type="button"
              className="btn quiet"
              // biome-ignore lint/a11y/noAutofocus: focus moves to the safe choice when the question appears
              autoFocus
              onClick={() => {
                backFromConfirm.current = true;
                setConfirming(false);
              }}
            >
              Keep it
            </button>
            <button type="button" className="btn solid danger" disabled={busy} onClick={remove}>
              Delete to-do
            </button>
          </div>
        </div>
      ) : (
        <form onSubmit={save} noValidate autoComplete="off">
          <label className="task-field">
            <span>Title</span>
            <input
              value={title}
              onChange={(e) => {
                setTitle(e.target.value);
                if (error) setError(null);
              }}
              aria-invalid={error ? true : undefined}
              aria-describedby={error ? "task-edit-error" : undefined}
              maxLength={480}
            />
          </label>
          <p id="task-edit-error" className="extra-error" role="alert">
            {error}
          </p>
          {locked ? (
            <p className="task-note">
              This to-do is in the current focus. Finish it or switch to-dos to delete it.
            </p>
          ) : null}
          <div className="row-acts task-acts">
            <button
              type="button"
              ref={deleteButton}
              className="btn quiet task-del"
              disabled={locked || busy}
              onClick={() => setConfirming(true)}
            >
              Delete
            </button>
            <span className="sp" />
            <SheetClose className="btn quiet">Cancel</SheetClose>
            <button type="submit" className="btn solid" disabled={busy}>
              Save
            </button>
          </div>
        </form>
      )}
    </Sheet>
  );
}
