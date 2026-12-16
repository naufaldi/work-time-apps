import { useEffect, useRef, useState } from "react";
import { api } from "../lib/api";
import type { Snapshot, WaterKind, WaterSettings } from "../lib/types";
import {
  INTERVAL_CHOICES,
  nextReminderLabel,
  TARGET_CHOICES,
  TIMED_CHOICES,
  waterChip,
  waterSummary,
} from "../lib/water";
import {
  ChevronDownIcon,
  ChoiceSelect,
  DropIcon,
  Panel,
  SettingSwitch,
  showActionToast,
  showToast,
} from "../ui";
import "./Water.css";

interface WaterProps {
  snapshot: Snapshot;
  run: (command: () => Promise<Snapshot>) => Promise<boolean>;
}

/** Split header control and settings panel: one click logs a drink, the chevron opens settings. */
export function WaterPanel({ snapshot, run }: WaterProps) {
  const w = snapshot.water;
  const [busy, setBusy] = useState(false);
  const chip = waterChip(w);
  const [bumped, setBumped] = useState<string | null>(null);
  const lastChip = useRef(chip);
  useEffect(() => {
    if (lastChip.current !== chip) {
      lastChip.current = chip;
      setBumped(chip);
    }
  }, [chip]);

  const current: WaterSettings = {
    enabled: w.enabled,
    intervalMin: w.intervalMin,
    target: w.target,
    timedMin: w.timedMin,
  };
  const save = (next: Partial<WaterSettings>) =>
    run(() => api.waterSettings({ ...current, ...next }));

  const undo = async (drinkId: string) => {
    const undone: { snapshot: Snapshot | null } = { snapshot: null };
    const ok = await run(async () => {
      const next = await api.undoDrink(drinkId);
      undone.snapshot = next;
      return next;
    });
    const after = undone.snapshot as Snapshot | null;
    if (ok && after) showToast(`Drink undone · ${waterSummary(after.water)}`);
  };

  const drink = async () => {
    if (busy) return;
    setBusy(true);
    const logged: { snapshot: Snapshot | null } = { snapshot: null };
    const ok = await run(async () => {
      const next = await api.logDrink();
      logged.snapshot = next;
      return next;
    });
    setBusy(false);
    const after = logged.snapshot as Snapshot | null;
    const drinkId = after?.water.lastDrinkId;
    if (!ok || !after || !drinkId) return;
    showActionToast(`Drink logged · ${waterSummary(after.water)}`, {
      label: "Undo",
      onAction: () => undo(drinkId),
    });
  };

  const next = nextReminderLabel(w, snapshot.nowMs);

  return (
    <fieldset className="water-split" aria-label="Water">
      <button
        type="button"
        className="water-log-one"
        title="Log a drink"
        aria-label={`Log a drink: ${waterSummary(w)}`}
        disabled={busy}
        onClick={drink}
      >
        <span className="water-drop" aria-hidden="true">
          <DropIcon />
        </span>
        <span
          key={chip}
          className="water-count"
          data-feedback={bumped === chip ? "true" : undefined}
        >
          {chip}
        </span>
      </button>
      <Panel
        triggerClassName="water-trigger"
        triggerLabel={`Water settings: ${waterSummary(w)}`}
        trigger={<ChevronDownIcon />}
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
            label="Timed reminders"
            value={w.timedMin === null ? "none" : String(w.timedMin)}
            choices={TIMED_CHOICES}
            onValueChange={(v) => save({ timedMin: v === "none" ? null : Number(v) })}
          />
          {next ? (
            <p className="water-next" role="status">
              {next}
            </p>
          ) : null}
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
    </fieldset>
  );
}

/** The quiet "Water?" card: at break start or when a timed reminder is due. Never takes focus
 * and never touches the timer. */
export function WaterNudge({ snapshot, run }: WaterProps) {
  const nudge = snapshot.water.nudge;
  const [busy, setBusy] = useState(false);
  const answer = async (id: string, kind: WaterKind) => {
    if (busy) return;
    setBusy(true);
    await run(() => api.answerNudge(id, kind));
    setBusy(false);
  };
  return <div aria-live="polite">{nudge ? card(nudge) : null}</div>;

  function card(n: NonNullable<typeof nudge>) {
    return (
      <section
        className="water-nudge"
        aria-labelledby="water-nudge-title"
        data-nudge-id={n.id}
        data-source={n.timed ? "timed" : "break"}
      >
        <span className="water-drop big" aria-hidden="true">
          <DropIcon />
        </span>
        <div>
          <h2 id="water-nudge-title">Water?</h2>
          <p>
            {n.timed
              ? "A drink now, if you feel like it."
              : "A drink at this break, if you feel like it."}
          </p>
        </div>
        <div className="water-acts">
          <button
            type="button"
            className="btn quiet"
            disabled={busy}
            onClick={() => answer(n.id, "skip")}
          >
            Skip
          </button>
          <button
            type="button"
            className="btn solid"
            disabled={busy}
            onClick={() => answer(n.id, "drank")}
          >
            Drank
          </button>
        </div>
      </section>
    );
  }
}
