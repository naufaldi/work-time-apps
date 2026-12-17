import { useEffect, useRef, useState } from "react";
import { api } from "../lib/api";
import type { DrinkInput, Serving, Snapshot, WaterKind, WaterView } from "../lib/types";
import {
  clockToMinutes,
  drinkTime,
  formatMl,
  INTERVAL_CHOICES,
  minutesToClock,
  nextReminderLabel,
  nextReminderText,
  plural,
  type ReminderMode,
  reminderMode,
  settingsForMode,
  TIMED_CHOICES,
  waterChip,
  waterProgress,
  waterSummary,
} from "../lib/water";
import {
  AmountSlider,
  ChevronRightIcon,
  ChoiceSelect,
  CrossIcon,
  Disclosure,
  DropIcon,
  NumberField,
  type Option,
  OptionGroup,
  ProgressBar,
  RadioDot,
  RadioPick,
  SettingSwitch,
  showActionToast,
  showToast,
  TextField,
  TimeField,
} from "../ui";
import "./Water.css";

type Run = (command: () => Promise<Snapshot>) => Promise<boolean>;

interface WaterProps {
  snapshot: Snapshot;
  run: Run;
}

/** Runs a command and hands back the snapshot it returned, or null when it failed. */
async function runFor(run: Run, command: () => Promise<Snapshot>): Promise<Snapshot | null> {
  const out: { snapshot: Snapshot | null } = { snapshot: null };
  const ok = await run(async () => {
    out.snapshot = await command();
    return out.snapshot;
  });
  return ok ? out.snapshot : null;
}

function drinkLabel(name: string | null, ml: number | null): string {
  if (name) return name;
  return ml === null ? "Drink" : formatMl(ml);
}

/** Logs a drink and offers Undo on the drink it logged; shared by the header and the tab. */
function useLogDrink(run: Run) {
  const [busy, setBusy] = useState(false);
  const undo = async (drinkId: string) => {
    const after = await runFor(run, () => api.undoDrink(drinkId));
    if (after) showToast(`Drink undone · ${waterSummary(after.water)}`);
  };
  const log = async (drink: DrinkInput = {}) => {
    if (busy) return;
    setBusy(true);
    const after = await runFor(run, () => api.logDrink(drink));
    setBusy(false);
    const id = after?.water.lastDrinkId;
    if (!after || !id) return;
    const d = after.water.drinks.find((x) => x.id === id);
    const what = d
      ? `${drinkLabel(d.name, d.ml)}${d.name && d.ml ? ` · ${formatMl(d.ml)}` : ""}`
      : "Drink";
    showActionToast(`${what} logged · ${waterSummary(after.water)}`, {
      label: "Undo",
      onAction: () => undo(id),
    });
  };
  return { busy, log };
}

function defaultServing(w: WaterView): Serving | undefined {
  return w.servings.find((s) => s.id === w.defaultServingId) ?? w.servings[0];
}

interface SplitProps extends WaterProps {
  /** Opens the Water tab. */
  openWater: () => void;
  waterOpen: boolean;
}

/** Split header control: one click logs the usual serving; the arrow opens the Water tab. */
export function WaterSplit({ snapshot, run, openWater, waterOpen }: SplitProps) {
  const w = snapshot.water;
  const { busy, log } = useLogDrink(run);
  const usual = defaultServing(w);
  const usualText = usual ? `${usual.name}, ${formatMl(usual.ml)}` : "a drink";

  return (
    <fieldset className="water-split" aria-label="Water">
      <button
        type="button"
        className="water-log-one"
        title={`Log ${usualText}`}
        aria-label={`Log ${usualText}. ${waterSummary(w)}`}
        aria-disabled={busy}
        onClick={() => log()}
      >
        <span className="water-drop" aria-hidden="true">
          <DropIcon />
        </span>
        <span className="water-count" data-filled={w.drinksToday > 0 || undefined}>
          {waterChip(w)}
        </span>
      </button>
      <button
        type="button"
        className="water-open"
        aria-label="Open the Water tab"
        title="Water tab"
        data-current={waterOpen || undefined}
        onClick={openWater}
      >
        <ChevronRightIcon />
      </button>
    </fieldset>
  );
}

/** The quiet "Water?" card: at break start or when a timed reminder is due. Never takes focus
 * and never touches the timer. */
export function WaterNudge({ snapshot, run }: WaterProps) {
  const nudge = snapshot.water.nudge;
  const usual = defaultServing(snapshot.water);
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
            aria-label={usual ? `Drank ${usual.name}, ${formatMl(usual.ml)}` : "Drank"}
            onClick={() => answer(n.id, "drank")}
          >
            Drank
          </button>
        </div>
      </section>
    );
  }
}

const SLIDER_MIN = 10;
const SLIDER_MAX = 1000;
const SLIDER_STEP = 10;

const MODES: readonly Option<ReminderMode>[] = [
  {
    value: "breaks",
    label: "At breaks",
    description: "Only when a Pomodoro break starts. Never interrupts focus.",
  },
  { value: "clock", label: "On the clock", description: "Every few minutes, focus or not." },
  {
    value: "both",
    label: "Both",
    description: "Breaks, plus a clock reminder if a break doesn't come.",
  },
  { value: "off", label: "Off", description: "Log when you like. No reminders." },
];

type TargetKind = "none" | "drinks" | "ml";
const TARGET_KINDS: readonly Option<TargetKind>[] = [
  { value: "none", label: "No target" },
  { value: "drinks", label: "Drinks" },
  { value: "ml", label: "Amount" },
];

function newServingId(): string {
  return `s-${crypto.randomUUID().slice(0, 8)}`;
}

interface TabProps extends WaterProps {
  hidden: boolean;
}

/** The Water tab: Glass (amount first) with Rhythm reminders. Logging here never touches the
 * timer, and every write goes through Rust. */
export function WaterTab({ snapshot, run, hidden }: TabProps) {
  const w = snapshot.water;
  const now = snapshot.nowMs;
  const { busy, log } = useLogDrink(run);
  const usual = defaultServing(w);
  const [amount, setAmountRaw] = useState(usual?.ml ?? 250);
  /** The serving picked from the presets; any other change of amount forgets it. */
  const [picked, setPicked] = useState<string | null>(usual?.id ?? null);
  const setAmount = (next: number | ((a: number) => number)) => {
    setPicked(null);
    setAmountRaw(next);
  };
  const [servingsOpen, setServingsOpen] = useState(false);
  const logButton = useRef<HTMLButtonElement>(null);
  const [logAtBottom, setLogAtBottom] = useState(false);
  useEffect(() => {
    const button = logButton.current;
    const region = document.querySelector(".toasts");
    if (hidden || !button || !region) return;
    let observer: IntersectionObserver | undefined;
    const resize = new ResizeObserver(() => {
      const inset = 88 + Math.max(56, region.getBoundingClientRect().height);
      observer?.disconnect();
      observer = new IntersectionObserver(
        ([entry]) => {
          if (entry?.rootBounds)
            setLogAtBottom(entry.boundingClientRect.bottom > entry.rootBounds.bottom);
        },
        { rootMargin: `0px 0px -${inset}px`, threshold: 1 },
      );
      observer.observe(button);
    });
    resize.observe(region);
    return () => {
      resize.disconnect();
      observer?.disconnect();
    };
  }, [hidden]);
  const progress = waterProgress(w);
  const mode = reminderMode(w);

  const save = (next: Partial<ReturnType<typeof settingsForMode>>) =>
    run(() =>
      api.waterSettings({
        enabled: w.enabled,
        intervalMin: w.intervalMin,
        target: w.target,
        timedMin: w.timedMin,
        ...next,
      }),
    );
  const saveServings = (list: Serving[], def = w.defaultServingId) =>
    run(() => api.waterServings(list, def));

  const remove = async (id: string) => {
    const d = w.drinks.find((x) => x.id === id);
    const after = await runFor(run, () => api.removeDrink(id));
    if (!after || !d) return;
    showActionToast(
      `${drinkLabel(d.name, d.ml)} at ${drinkTime(d.at)} removed · ${waterSummary(after.water)}`,
      {
        label: "Undo",
        onAction: async () => {
          const back = await runFor(run, () => api.restoreDrink(id));
          if (back) showToast(`Back in · ${waterSummary(back.water)}`);
        },
      },
    );
  };

  const matching =
    w.servings.find((s) => s.id === picked && s.ml === amount) ??
    w.servings.find((s) => s.ml === amount);
  const saveAsServing = async () => {
    if (w.servings.length >= 12) {
      showToast("Keep at most 12 servings");
      return;
    }
    const ok = await saveServings([
      ...w.servings,
      { id: newServingId(), name: `${formatMl(amount)} serving`, ml: amount },
    ]);
    if (ok) {
      setServingsOpen(true);
      showToast("Saved · rename it under Your servings");
    }
  };
  const pickForHeader = async () => {
    if (matching) {
      if (await saveServings(w.servings, matching.id))
        showToast(`Header drop now logs ${matching.name}`);
      return;
    }
    if (w.servings.length >= 12) {
      showToast("Keep at most 12 servings");
      return;
    }
    const s = { id: newServingId(), name: `${formatMl(amount)} serving`, ml: amount };
    if (await saveServings([...w.servings, s], s.id)) showToast(`Header drop now logs ${s.name}`);
  };

  const targetKind: TargetKind = w.target !== null ? "drinks" : w.targetMl !== null ? "ml" : "none";
  const setTargetKind = (k: TargetKind) =>
    run(() => api.waterTarget(k === "drinks" ? 6 : null, k === "ml" ? 2000 : null));

  const stackScale = Math.max(w.targetMl !== null ? w.targetMl * 1.15 : 0, w.mlToday * 1.1, 1500);
  const known = [...w.drinks].reverse();
  const sub =
    w.target !== null
      ? `${w.drinksToday} of ${plural(w.target, "drink")} · your target`
      : w.targetMl !== null && progress
        ? `${progress.pct}% of your ${formatMl(w.targetMl)} target · ${plural(w.drinksToday, "drink")}`
        : `${plural(w.drinksToday, "drink")} today · no target`;
  const relative = nextReminderLabel(w, now);

  return (
    <section
      className="view water-view"
      data-log-at-bottom={logAtBottom || undefined}
      aria-label="Water"
      data-hidden={hidden || undefined}
      inert={hidden}
    >
      <div className="water-page">
        <div className="water-col">
          <div className="wcard water-hero">
            <div
              className="water-stack"
              role="img"
              aria-label={`${plural(w.drinksToday, "drink")}, ${formatMl(w.mlToday)} logged`}
            >
              {known.map((d) => (
                <span
                  key={d.id}
                  className={d.ml === null ? "seg-drink unknown" : "seg-drink"}
                  style={{ height: `${Math.max(4, ((d.ml ?? 0) / stackScale) * 100)}%` }}
                  title={`${drinkLabel(d.name, d.ml)} at ${drinkTime(d.at)}`}
                />
              ))}
              {w.targetMl !== null ? (
                <span
                  className="water-tline"
                  style={{ bottom: `${(w.targetMl / stackScale) * 100}%` }}
                >
                  <span>Your target</span>
                </span>
              ) : null}
              {w.drinksToday === 0 ? <span className="water-empty-tag">Empty</span> : null}
            </div>
            <div className="water-hero-text">
              <p className="eyebrow">Today</p>
              <div className="water-big">{formatMl(w.mlToday)}</div>
              <p className="water-sub">{sub}</p>
              {w.unknownToday > 0 ? (
                <p className="water-unknown">
                  {w.unknownToday === 1
                    ? "1 drink has no amount recorded, so it isn't in the total."
                    : `${w.unknownToday} drinks have no amount recorded, so they aren't in the total.`}
                </p>
              ) : null}
              {progress ? (
                <ProgressBar label="Progress to your target" value={progress.pct} />
              ) : null}
            </div>
          </div>

          <div className="wcard">
            <h2>How much?</h2>
            <div className="water-amount">
              <button
                type="button"
                className="water-step"
                aria-label="Less"
                disabled={amount <= SLIDER_MIN}
                onClick={() => setAmount((a) => Math.max(SLIDER_MIN, a - SLIDER_STEP))}
              >
                −
              </button>
              <output className="water-amount-val" aria-live="polite">
                {formatMl(amount)}
              </output>
              <button
                type="button"
                className="water-step"
                aria-label="More"
                disabled={amount >= SLIDER_MAX}
                onClick={() => setAmount((a) => Math.min(SLIDER_MAX, a + SLIDER_STEP))}
              >
                +
              </button>
            </div>
            <AmountSlider
              label="Amount"
              value={Math.min(SLIDER_MAX, Math.max(SLIDER_MIN, amount))}
              min={SLIDER_MIN}
              max={SLIDER_MAX}
              step={SLIDER_STEP}
              format={formatMl}
              onValueChange={setAmount}
            />
            <div className="water-presets">
              {w.servings.map((s) => (
                <button
                  key={s.id}
                  type="button"
                  className="btn quiet preset"
                  data-current={s.id === matching?.id || undefined}
                  onClick={() => {
                    setAmountRaw(s.ml);
                    setPicked(s.id);
                  }}
                >
                  <span className="preset-name">{s.name}</span> · {formatMl(s.ml)}
                </button>
              ))}
            </div>
            <div className="water-log-row">
              <button
                type="button"
                className="pill water-pill"
                ref={logButton}
                aria-disabled={busy}
                onClick={() => log(matching ? { servingId: matching.id } : { ml: amount })}
              >
                <span className="dot" aria-hidden="true">
                  <DropIcon />
                </span>
                Log {formatMl(amount)}
              </button>
              {matching ? null : (
                <button type="button" className="link" onClick={saveAsServing}>
                  Save as a serving
                </button>
              )}
            </div>
            <p className="hint">
              Header drop logs <b>{usual ? `${usual.name} · ${formatMl(usual.ml)}` : "a drink"}</b>.{" "}
              {matching?.id === w.defaultServingId ? null : (
                <button type="button" className="link" onClick={pickForHeader}>
                  Use this amount instead
                </button>
              )}
            </p>
          </div>

          <div className="wcard">
            <h2>Today</h2>
            {w.drinks.length === 0 ? (
              <p className="water-empty">
                Nothing logged yet today. One click on the drop in the header logs your{" "}
                {usual ? `${usual.name.toLowerCase()} (${formatMl(usual.ml)})` : "usual drink"}.
              </p>
            ) : (
              <ul className="water-drinks" aria-label="Drinks today">
                {w.drinks.map((d) => (
                  <li key={d.id}>
                    <span className="t">{drinkTime(d.at)}</span>
                    <span className="n" title={drinkLabel(d.name, d.ml)}>
                      {drinkLabel(d.name, d.ml)}
                    </span>
                    <span className={d.ml === null ? "a none" : "a"}>
                      {d.ml === null ? "No amount" : formatMl(d.ml)}
                    </span>
                    <button
                      type="button"
                      className="x"
                      aria-label={`Remove ${drinkLabel(d.name, d.ml)} at ${drinkTime(d.at)}`}
                      onClick={() => remove(d.id)}
                    >
                      <CrossIcon />
                    </button>
                  </li>
                ))}
              </ul>
            )}
          </div>
        </div>

        <div className="water-col">
          <div className="wcard">
            <h2>Target</h2>
            <OptionGroup
              label="Personal target"
              value={targetKind}
              options={TARGET_KINDS}
              onValueChange={setTargetKind}
            />
            {targetKind === "drinks" && w.target !== null ? (
              <div className="wfield">
                <NumberField
                  label="Drinks a day"
                  value={w.target}
                  min={1}
                  max={12}
                  unit="drinks"
                  onCommit={(v) => run(() => api.waterTarget(v, null))}
                />
              </div>
            ) : null}
            {targetKind === "ml" && w.targetMl !== null ? (
              <div className="wfield">
                <NumberField
                  label="Amount a day"
                  value={w.targetMl}
                  min={250}
                  max={10000}
                  step={50}
                  unit="ml"
                  onCommit={(v) => run(() => api.waterTarget(null, v))}
                />
              </div>
            ) : null}
            <p className="hint">
              {targetKind === "none"
                ? "Without a target, Water shows what you logged and nothing to fill."
                : "Yours to pick. Shows as progress; nothing nags you to hit it."}{" "}
              If a clinician has advised you, follow that.
            </p>
          </div>

          <div className="wcard">
            <h2>How should it remind you?</h2>
            <OptionGroup
              label="Reminder style"
              className="modes"
              value={mode}
              options={MODES}
              onValueChange={(m) => save(settingsForMode(w, m))}
            />
            <div className="settings water-settings">
              {w.enabled ? (
                <ChoiceSelect
                  label="At breaks, no more than every"
                  value={String(w.intervalMin)}
                  choices={INTERVAL_CHOICES}
                  onValueChange={(v) => save({ intervalMin: Number(v) })}
                />
              ) : null}
              {w.timedMin !== null ? (
                <ChoiceSelect
                  label="On the clock, every"
                  value={String(w.timedMin)}
                  choices={TIMED_CHOICES.filter((c) => c.value !== "none")}
                  onValueChange={(v) => save({ timedMin: Number(v) })}
                />
              ) : null}
              {mode !== "off" ? (
                <SettingSwitch
                  label="Only in work hours"
                  checked={w.hoursFrom !== null}
                  onCheckedChange={(on) =>
                    run(() => (on ? api.waterHours(9 * 60, 18 * 60) : api.waterHours(null, null)))
                  }
                />
              ) : null}
              {mode !== "off" && w.hoursFrom !== null && w.hoursTo !== null ? (
                <HoursRow
                  from={w.hoursFrom}
                  to={w.hoursTo}
                  onChange={(from, to) => run(() => api.waterHours(from, to))}
                />
              ) : null}
            </div>
            <p className="water-next" role="status">
              {nextReminderText(w, now)}
              {mode !== "off" && mode !== "breaks" && relative?.startsWith("Next reminder in")
                ? ` · ${relative.replace("Next reminder ", "")}`
                : ""}
              .
            </p>
            <p className="hint">
              A drink restarts the countdown. A missed reminder is dropped, never queued.
            </p>
          </div>

          <Disclosure
            className="wcard water-fold"
            triggerClassName="water-fold-trigger"
            open={servingsOpen}
            onOpenChange={setServingsOpen}
            trigger={<span>Your servings</span>}
          >
            <ServingsEditor w={w} save={saveServings} />
          </Disclosure>

          <Disclosure
            className="wcard water-fold guide"
            triggerClassName="water-fold-trigger"
            trigger={<span>Why there's no default amount</span>}
          >
            <Guide />
          </Disclosure>
        </div>
      </div>
    </section>
  );
}

function HoursRow({
  from,
  to,
  onChange,
}: {
  from: number;
  to: number;
  onChange: (from: number, to: number) => void;
}) {
  const set = (which: "from" | "to", v: string) => {
    const m = clockToMinutes(v);
    if (m === null) return;
    const f = which === "from" ? m : from;
    const t = which === "to" ? m : to;
    if (f >= t) {
      showToast("Work hours must end after they start");
      return;
    }
    onChange(f, t);
  };
  return (
    <div className="setting water-hours">
      <span>Between</span>
      <span className="water-hours-pair">
        <TimeField label="From" value={minutesToClock(from)} onCommit={(v) => set("from", v)} />
        <span aria-hidden="true">–</span>
        <TimeField label="To" value={minutesToClock(to)} onCommit={(v) => set("to", v)} />
      </span>
    </div>
  );
}

function ServingsEditor({
  w,
  save,
}: {
  w: WaterView;
  save: (list: Serving[], def?: string) => Promise<boolean>;
}) {
  const update = (id: string, patch: Partial<Serving>) =>
    save(w.servings.map((s) => (s.id === id ? { ...s, ...patch } : s)));
  const del = (id: string) => {
    const list = w.servings.filter((s) => s.id !== id);
    const def = w.defaultServingId === id ? (list[0]?.id ?? id) : w.defaultServingId;
    return save(list, def);
  };
  return (
    <div className="servings">
      <RadioPick
        label="The header drop logs"
        value={w.defaultServingId}
        onValueChange={(id) => save(w.servings, id)}
      >
        {w.servings.map((s) => (
          <div key={s.id} className="serv-row">
            <RadioDot value={s.id} label={`Header drop logs ${s.name}`} />
            <TextField
              label={`Name of ${s.name}`}
              value={s.name}
              maxLength={60}
              onCommit={(name) => update(s.id, { name })}
            />
            <NumberField
              label={`Amount of ${s.name}`}
              hiddenLabel
              className="compact"
              value={s.ml}
              min={10}
              max={3000}
              step={10}
              unit="ml"
              onCommit={(ml) => update(s.id, { ml })}
            />
            <button
              type="button"
              className="x"
              aria-label={`Delete serving ${s.name}`}
              disabled={w.servings.length < 2}
              onClick={() => del(s.id)}
            >
              <CrossIcon />
            </button>
          </div>
        ))}
      </RadioPick>
      <button
        type="button"
        className="link"
        disabled={w.servings.length >= 12}
        onClick={() => save([...w.servings, { id: newServingId(), name: "New serving", ml: 200 }])}
      >
        + Add a serving
      </button>
      <p className="hint">The selected one is what the header drop and a "Drank" answer log.</p>
    </div>
  );
}

function Guide() {
  return (
    <div className="guide-body">
      <p className="lede">
        Public health bodies don't give one number for everyone. Needs change with heat, activity,
        illness, pregnancy and breastfeeding, and they count different things. The figures below are
        population reference values, not a personal prescription.
      </p>
      <div className="gterms">
        <div className="gterm">
          <h3>Total water</h3>
          <p className="what">Every drink plus the water in food.</p>
          <p>
            EFSA adequate intake for adults: <b>2.0 L a day for women, 2.5 L for men</b>, at
            moderate temperature and activity.
          </p>
          <p>
            US National Academies: about <b>2.7 L for women, 3.7 L for men</b>, with roughly 80%
            from drinks and 20% from food.
          </p>
        </div>
        <div className="gterm">
          <h3>Fluids (all drinks)</h3>
          <p className="what">Water, milk, tea, coffee and other drinks.</p>
          <p>
            NHS (Eatwell Guide): aim for <b>6 to 8 cups or glasses of fluid</b> a day, and enough
            that pee is pale yellow. Water, lower-fat milk and lower-sugar drinks, tea and coffee
            included, all count.
          </p>
          <p>
            National Academies: about 2.2 L (women) and 3.0 L (men) of total beverages, drinking
            water included.
          </p>
        </div>
        <div className="gterm">
          <h3>Plain water</h3>
          <p className="what">Just water.</p>
          <p>
            None of these sources sets a separate daily plain-water number. CDC says intake
            recommendations vary by age, sex, pregnancy, activity and breastfeeding, and that plain
            water counts toward total water.
          </p>
          <p>
            The National Academies say most healthy people meet their needs by letting thirst guide
            them.
          </p>
        </div>
      </div>
      <p className="mine">
        This app logs what you drink. It has no default target, and any target you set is yours. If
        a clinician has given you a fluid limit or goal, follow that.
      </p>
      <ul className="src" aria-label="Sources">
        <li>NHS: Water, drinks and hydration (nhs.uk)</li>
        <li>CDC: About Water and Healthier Drinks (cdc.gov)</li>
        <li>EFSA: Dietary Reference Values for water, 2010 (efsa.europa.eu)</li>
        <li>National Academies: Dietary Reference Intakes, chapter 4 Water, 2005 (nap.edu)</li>
      </ul>
    </div>
  );
}
