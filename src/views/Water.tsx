import { useState } from "react";
import { api } from "../lib/api";
import type { Snapshot, WaterKind, WaterSettings } from "../lib/types";
import { INTERVAL_CHOICES, TARGET_CHOICES, waterChip, waterSummary } from "../lib/water";
import { ChoiceSelect, DropIcon, Panel, SettingSwitch } from "../ui";

interface WaterProps {
  snapshot: Snapshot;
  run: (command: () => Promise<Snapshot>) => Promise<boolean>;
}

/** Header chip and panel: log a drink any time, and the optional reminder settings. */
export function WaterPanel({ snapshot, run }: WaterProps) {
  const w = snapshot.water;
  const [busy, setBusy] = useState(false);
  const current: WaterSettings = {
    enabled: w.enabled,
    intervalMin: w.intervalMin,
    target: w.target,
  };
  const save = (next: Partial<WaterSettings>) =>
    run(() => api.waterSettings({ ...current, ...next }));

  const drink = async () => {
    if (busy) return;
    setBusy(true);
    await run(api.logDrink);
    setBusy(false);
  };

  return (
    <Panel
      triggerClassName="water-trigger"
      triggerLabel={`Water: ${waterSummary(w)}`}
      trigger={
        <>
          <span className="water-drop">
            <DropIcon />
          </span>
          <span className="water-count">{waterChip(w)}</span>
        </>
      }
      title="Water"
      description={waterSummary(w)}
    >
      <button type="button" className="btn solid water-log" onClick={drink} disabled={busy}>
        Log a drink
      </button>
      <div className="settings">
        <SettingSwitch
          label="Reminders at breaks"
          checked={w.enabled}
          onCheckedChange={(enabled) => save({ enabled })}
        />
        <ChoiceSelect
          label="At most"
          value={String(w.intervalMin)}
          choices={INTERVAL_CHOICES}
          disabled={!w.enabled}
          onValueChange={(v) => save({ intervalMin: Number(v) })}
        />
        <ChoiceSelect
          label="Your target"
          value={w.target === null ? "none" : String(w.target)}
          choices={TARGET_CHOICES}
          onValueChange={(v) => save({ target: v === "none" ? null : Number(v) })}
        />
      </div>
      <p className="panel-note water-note">
        There's no one right amount. Needs change with heat, activity, illness and pregnancy, and
        food counts too. Thirst is a fair guide; if a clinician has advised you, follow that.
      </p>
    </Panel>
  );
}

/** The quiet "Water?" card at break start. Never takes focus and never touches the timer. */
export function WaterNudge({ snapshot, run }: WaterProps) {
  const nudge = snapshot.water.nudge;
  const [busy, setBusy] = useState(false);
  const answer = async (id: string, kind: WaterKind) => {
    if (busy) return;
    setBusy(true);
    await run(() => api.answerNudge(id, kind));
    setBusy(false);
  };
  return <div aria-live="polite">{nudge ? card(nudge.id) : null}</div>;

  function card(id: string) {
    return (
      <section className="water-nudge" aria-labelledby="water-nudge-title" data-nudge-id={id}>
        <span className="water-drop big" aria-hidden="true">
          <DropIcon />
        </span>
        <div>
          <h2 id="water-nudge-title">Water?</h2>
          <p>A drink at this break, if you feel like it.</p>
        </div>
        <div className="water-acts">
          <button
            type="button"
            className="btn quiet"
            disabled={busy}
            onClick={() => answer(id, "skip")}
          >
            Skip
          </button>
          <button
            type="button"
            className="btn solid"
            disabled={busy}
            onClick={() => answer(id, "drank")}
          >
            Drank
          </button>
        </div>
      </section>
    );
  }
}
