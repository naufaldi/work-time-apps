import { type FormEvent, useEffect, useRef, useState } from "react";
import { api, errorMessage } from "../lib/api";
import { clock } from "../lib/format";
import type { GapEdit, Snapshot } from "../lib/types";
import { ConfirmDialog, Sheet, SheetClose } from "../ui";

interface Run {
  run: (command: () => Promise<Snapshot>) => Promise<boolean>;
}

export function GapPrompt({ snapshot, run }: { snapshot: Snapshot } & Run) {
  const open = snapshot.phase === "gapPending";
  const awayMin = Math.max(1, Math.round((snapshot.awayMs ?? 0) / 60_000));
  return (
    <ConfirmDialog
      open={open}
      dismissible={false}
      title={`Away ${awayMin} min: keep or discard?`}
      description={`Keep counts the time away as focus. Discard picks the countdown back up at ${clock(snapshot.remainingMs ?? 0)}. The clock waits for your answer.`}
      actions={[
        { value: "discard", label: "Discard the time" },
        { value: "keep", label: "Keep it as focus", solid: true },
      ]}
      onAnswer={(value) => {
        if (value === "keep" || value === "discard") run(() => api.resolveGap(value));
      }}
    />
  );
}

export function QuitConfirm({ open, onClose }: { open: boolean; onClose: () => void }) {
  return (
    <ConfirmDialog
      open={open}
      title="Quit and end this focus?"
      description="Quit ends this focus as partial: the minutes so far count, with no Pomodoro. If 0:00 has already passed, it counts as completed."
      actions={[
        { value: "cancel", label: "Keep focusing" },
        { value: "confirm", label: "Quit", solid: true },
      ]}
      onAnswer={(value) => {
        onClose();
        if (value === "confirm") api.confirmQuit();
      }}
    />
  );
}

/** Opens once per gap right after Start break. The break is already running. */
export function ExtraFocusSheet({ snapshot, run }: { snapshot: Snapshot } & Run) {
  const [openFor, setOpenFor] = useState<GapEdit | null>(null);
  const seen = useRef(new Set<string>());
  const [value, setValue] = useState("0");
  const [error, setError] = useState<string | null>(null);
  const edit = snapshot.phase === "break" ? snapshot.gapEdit : null;

  useEffect(() => {
    if (edit && edit.maxMinutes > 0 && !seen.current.has(edit.gapId)) {
      seen.current.add(edit.gapId);
      setValue(String(edit.extraMin));
      setError(null);
      setOpenFor(edit);
    }
  }, [edit]);

  const save = async (e: FormEvent) => {
    e.preventDefault();
    if (!openFor) return;
    const n = Number(value);
    if (!Number.isInteger(n) || n < 0) {
      setError("Enter whole minutes, 0 or more.");
      return;
    }
    if (n > openFor.maxMinutes) {
      setError(`Up to ${openFor.maxMinutes} min, the time since focus ended.`);
      return;
    }
    try {
      await run(() => api.setExtraFocus(openFor.gapId, n));
      setOpenFor(null);
    } catch (err) {
      setError(errorMessage(err));
    }
  };

  const subject = openFor?.taskTitle ?? "Untitled";
  return (
    <Sheet
      open={openFor !== null}
      onOpenChange={(next) => {
        if (!next) setOpenFor(null);
      }}
      title={
        <>
          Add extra focus to <em>{subject}</em>?
        </>
      }
      description={`You kept going for ${openFor?.maxMinutes ?? 0} min after 25:00. Add any of it as focus time; it never adds a Pomodoro. Your break is already running.`}
    >
      <form onSubmit={save} noValidate>
        <label className="extra-field">
          <input
            type="number"
            inputMode="numeric"
            min={0}
            max={openFor?.maxMinutes ?? 0}
            step={1}
            value={value}
            onChange={(e) => {
              setValue(e.target.value);
              setError(null);
            }}
            aria-label="Extra focus minutes"
            aria-invalid={error ? true : undefined}
          />
          <span>of {openFor?.maxMinutes ?? 0} min</span>
        </label>
        <p className="extra-error" role="alert">
          {error}
        </p>
        <div className="row-acts">
          <SheetClose className="btn quiet">Skip</SheetClose>
          <button type="submit" className="btn solid">
            Add minutes
          </button>
        </div>
      </form>
    </Sheet>
  );
}
