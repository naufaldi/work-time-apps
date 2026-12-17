import { type FormEvent, useEffect, useState, useSyncExternalStore } from "react";
import { api } from "../lib/api";
import { meetingHint } from "../lib/calendar";
import { categoryError } from "../lib/edits";
import { completionLine, dial, hhmm, type Live } from "../lib/format";
import type { Meeting, Scenery, Snapshot } from "../lib/types";
import { PauseIcon, PlayIcon, PopoverPick, Sheet, SheetClose } from "../ui";
import "./Completion.css";
import "./Scene.css";
import { SceneNotebook } from "./SceneNotebook";
import { Landscapes, SCENERIES, SCENERY_NAMES, SceneryIcon, SceneryThumb } from "./Scenery";

interface SceneProps {
  snapshot: Snapshot;
  live: Live;
  hidden: boolean;
  run: (command: () => Promise<Snapshot>) => Promise<boolean>;
  /** Runs one edit command; resolves to the failure message, or null when it worked. */
  edit: (command: () => Promise<Snapshot>) => Promise<string | null>;
  primary: () => void;
  backToToday: () => void;
  onTaskAdded: (before: Snapshot, after: Snapshot) => void;
  /** The next meeting from this account's connected Calendar, or null. A quiet line, never
   * a control. */
  meeting: Meeting | null;
  /** Category the next focus started here is tagged with (P15). */
  nextCategory: string;
  onNextCategoryChange: (category: string) => void;
}

const SKY = {
  idle: { top: "#FFCF3F", bot: "#FFF1BF", a: "#F2A93B", b: "#E8862F" },
  focus: { top: "#FF6E47", bot: "#FFC38A", a: "#E2502F", b: "#B83A22" },
  break: { top: "#7FD3C4", bot: "#E3F6EF", a: "#3FAE9B", b: "#23806F" },
};

const NARROW = "(max-width: 720px)";
const narrowNow = () => window.matchMedia(NARROW).matches;
function onNarrowChange(notify: () => void) {
  const query = window.matchMedia(NARROW);
  query.addEventListener("change", notify);
  return () => query.removeEventListener("change", notify);
}

export function primaryLabel(s: Snapshot): { text: string; pause: boolean; disabled: boolean } {
  switch (s.phase) {
    case "focus":
      return s.paused
        ? { text: "Resume", pause: false, disabled: false }
        : { text: "Pause", pause: true, disabled: false };
    case "focusOver":
      return { text: "Start 5-minute break", pause: false, disabled: false };
    case "break":
      return { text: "On break", pause: false, disabled: true };
    case "gapPending":
      return { text: "Answer first", pause: false, disabled: true };
    default:
      return { text: "Start focus", pause: false, disabled: false };
  }
}

export function kind(s: Snapshot): string {
  switch (s.phase) {
    case "focus":
      return s.paused ? "Paused" : "Focus";
    case "focusOver":
      return "Focus done";
    case "break":
      return "Break";
    case "breakOver":
      return "Break over";
    case "gapPending":
      return "Away";
    default:
      return "Ready";
  }
}

function subtitle(s: Snapshot): string {
  const nth = `Pomodoro ${s.today.pomodoros + 1} of the day`;
  switch (s.phase) {
    case "focus":
      return s.paused || s.deadlineMs === null
        ? "Paused · the countdown is holding"
        : `ends ${hhmm(s.deadlineMs)} · ${nth}`;
    case "focusOver":
      return completionLine(s);
    case "break":
      return s.breakDeadlineMs !== null
        ? `back at ${hhmm(s.breakDeadlineMs)} · the full 5 minutes`
        : "";
    case "breakOver":
      return `Start the next focus when you’re ready · ${nth}`;
    case "gapPending":
      return "The countdown is frozen until you answer";
    default:
      return nth;
  }
}

export function Scene({
  snapshot,
  live,
  hidden,
  run,
  edit,
  primary,
  backToToday,
  onTaskAdded,
  meeting,
  nextCategory,
  onNextCategoryChange,
}: SceneProps) {
  const [catOpen, setCatOpen] = useState(false);
  const [catDraft, setCatDraft] = useState("");
  const [catError, setCatError] = useState<string | null>(null);
  const [pickOpen, setPickOpen] = useState(false);
  /** The landscape just picked, shown at once while Rust saves it; cleared once it answers. */
  const [picked, setPicked] = useState<Scenery | null>(null);
  const s = snapshot;
  const scenery = picked ?? s.scenery;
  // Phones have room beside the button, above the task label; wider windows below it, left of
  // the timer. Either way the open choices never cover the countdown.
  const narrow = useSyncExternalStore(onNarrowChange, narrowNow);
  const palette =
    s.phase === "focus" || s.phase === "gapPending"
      ? SKY.focus
      : s.phase === "break"
        ? SKY.break
        : SKY.idle;
  const progress =
    s.phase === "idle" || s.phase === "breakOver" ? 0 : Math.min(1, Math.max(0, live.progress));
  const angle = Math.PI * (1 - progress);
  const sunX = 600 + Math.cos(angle) * 430;
  const sunY = 470 - Math.sin(angle) * 300;
  const time = dial(s, live);
  const p = primaryLabel(s);
  const taskText =
    s.phase === "idle" || s.phase === "breakOver"
      ? "Pick a to-do in Today, or just focus"
      : s.phase === "break"
        ? "Stand up, look far away"
        : (s.taskTitle ?? "Untitled focus — name it from Today");
  const untitled = s.taskTitle === null && (s.phase === "focus" || s.phase === "focusOver");
  // The session the timer is on can be tagged now; otherwise the chip sets the next focus's tag.
  const onSession =
    (s.phase === "focus" || s.phase === "gapPending" || s.phase === "focusOver") &&
    s.sessionId !== null;
  const catShown = onSession ? (s.sessionCategory ?? "General") : nextCategory;
  const catSuggestions = Array.from(new Set([catShown, ...s.categories]));

  useEffect(() => {
    if (hidden) {
      setCatOpen(false);
      setPickOpen(false);
    }
  }, [hidden]);

  const pickScenery = async (next: Scenery) => {
    setPicked(next);
    await run(() => api.setScenery(next));
    setPicked((current) => (current === next ? null : current));
  };

  const openCategory = () => {
    setCatDraft(catShown);
    setCatError(null);
    setCatOpen(true);
  };

  const saveCategory = async (e: FormEvent) => {
    e.preventDefault();
    const problem = categoryError(catDraft);
    if (problem) {
      setCatError(problem);
      return;
    }
    if (onSession && s.sessionId !== null) {
      const message = await edit(() => api.setSessionCategory(s.sessionId as string, catDraft));
      if (message) {
        setCatError(message);
        return;
      }
    } else {
      onNextCategoryChange(catDraft.trim());
    }
    setCatOpen(false);
  };

  return (
    <section
      className="view scene"
      aria-label="Focus scene"
      data-phase={s.phase}
      data-hidden={hidden || undefined}
      inert={hidden}
    >
      <svg
        className="sky"
        viewBox="0 0 1200 700"
        preserveAspectRatio="xMidYMax slice"
        aria-hidden="true"
      >
        <defs>
          <linearGradient id="sky" x1="0" y1="0" x2="0" y2="1">
            <stop offset="0" stopColor={palette.top} />
            <stop offset="1" stopColor={palette.bot} />
          </linearGradient>
          <radialGradient id="glow">
            <stop offset="0" stopColor="#fff" stopOpacity=".7" />
            <stop offset="1" stopColor="#fff" stopOpacity="0" />
          </radialGradient>
        </defs>
        <rect width="1200" height="700" fill="url(#sky)" />
        <path
          d="M170 470 A430 300 0 0 1 1030 470"
          fill="none"
          stroke="#fff"
          strokeOpacity=".35"
          strokeWidth="2"
          strokeDasharray="2 10"
          strokeLinecap="round"
        />
        <g className="sun" style={{ transform: `translate(${sunX}px, ${sunY}px)` }}>
          <circle r="150" fill="url(#glow)" />
          <circle r="64" fill="#FFF6D6" />
          <circle r="64" fill="none" stroke="#fff" strokeOpacity=".6" strokeWidth="3" />
        </g>
        <Landscapes shown={scenery} palette={palette} sunX={sunX} />
      </svg>
      <PopoverPick
        title="Scenery"
        className="scenery-pick"
        value={scenery}
        open={pickOpen}
        onOpenChange={setPickOpen}
        onValueChange={pickScenery}
        trigger={<SceneryIcon />}
        side={narrow ? "right" : "bottom"}
        options={SCENERIES.map((id) => ({
          value: id,
          label: SCENERY_NAMES[id],
          preview: <SceneryThumb scenery={id} palette={palette} />,
        }))}
      />
      <div className="center">
        <div className="label">
          <b>{kind(s)}</b>
          <span className={untitled ? "t untitled" : "t"} title={taskText}>
            {taskText}
          </span>
          {s.phase === "break" ? null : (
            <button
              type="button"
              className="cat-chip"
              onClick={openCategory}
              aria-label={
                onSession
                  ? `Category of this focus: ${catShown}`
                  : `Category for the next focus: ${catShown}`
              }
            >
              <i aria-hidden="true" />
              <span className="chip-text">{catShown}</span>
            </button>
          )}
        </div>
        <div className="time" role="timer" aria-label={`${kind(s)} ${time}`}>
          <span className="dial">
            <span className="digits" aria-hidden="true">
              <span>{time[0]}</span>
              <span>{time[1]}</span>
              <span>:</span>
              <span>{time[3]}</span>
              <span>{time[4]}</span>
            </span>
            {s.badge ? <span className="badge">break waiting</span> : null}
          </span>
        </div>
        <p className="ssub">{subtitle(s)}</p>
        {meeting ? (
          <p className="meeting">
            <i
              aria-hidden="true"
              style={meeting.color ? { background: meeting.color } : undefined}
            />
            {meetingHint(meeting)}
          </p>
        ) : null}
        <div className="acts">
          <button
            type="button"
            className="pill"
            onClick={primary}
            disabled={p.disabled}
            aria-keyshortcuts="Space"
          >
            <span className="dot">{p.pause ? <PauseIcon /> : <PlayIcon />}</span>
            <span className="primary-label">
              {s.phase === "focus" ? <span aria-hidden="true">Resume</span> : null}
              <span>{p.text}</span>
            </span>
            <span className="shortcut" aria-hidden="true">
              <kbd>Space</kbd>
            </span>
          </button>
          {s.phase === "focusOver" ? (
            <button
              type="button"
              className="round next-focus"
              onClick={() => run(() => api.startFocus(null, nextCategory))}
            >
              Start next focus
            </button>
          ) : null}
          <button type="button" className="round" onClick={backToToday}>
            ← Today
          </button>
        </div>
      </div>
      <Sheet
        open={catOpen}
        onOpenChange={setCatOpen}
        title={onSession ? "Category of this focus" : "Category for the next focus"}
        description={
          onSession
            ? "History totals focus by category. You can change it later, from here or from History."
            : "Applies to the next focus you start here. It is never required: a focus without a tag counts as General."
        }
      >
        <form onSubmit={saveCategory} noValidate>
          <label className="cat-field">
            <input
              value={catDraft}
              maxLength={40}
              onChange={(e) => {
                setCatDraft(e.target.value);
                setCatError(null);
              }}
              aria-label="Category"
              aria-invalid={catError ? true : undefined}
            />
            <span>up to 40 characters</span>
          </label>
          {catSuggestions.length > 0 ? (
            <fieldset className="edit-suggest">
              <legend>Categories already used</legend>
              <div className="edit-suggest-row">
                {catSuggestions.map((c) => (
                  <button
                    key={c}
                    type="button"
                    className="ghost-btn"
                    onClick={() => {
                      setCatDraft(c);
                      setCatError(null);
                    }}
                  >
                    {c}
                  </button>
                ))}
              </div>
            </fieldset>
          ) : null}
          <p className="extra-error" role="alert">
            {catError}
          </p>
          <div className="row-acts">
            <SheetClose className="btn quiet">Cancel</SheetClose>
            <button type="submit" className="btn solid">
              Save category
            </button>
          </div>
        </form>
      </Sheet>
      <SceneNotebook snapshot={s} run={run} onTaskAdded={onTaskAdded} nextCategory={nextCategory} />
    </section>
  );
}
