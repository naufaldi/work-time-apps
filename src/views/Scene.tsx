import { type FormEvent, useState } from "react";
import { api } from "../lib/api";
import { clock, hhmm, type Live, since } from "../lib/format";
import type { Snapshot } from "../lib/types";
import { PauseIcon, PlayIcon } from "../ui";

interface SceneProps {
  snapshot: Snapshot;
  live: Live;
  hidden: boolean;
  run: (command: () => Promise<Snapshot>) => Promise<boolean>;
  primary: () => void;
  backToToday: () => void;
  onTaskAdded: (before: Snapshot, after: Snapshot) => void;
}

const SKY = {
  idle: { top: "#FFCF3F", bot: "#FFF1BF", a: "#F2A93B", b: "#E8862F" },
  focus: { top: "#FF6E47", bot: "#FFC38A", a: "#E2502F", b: "#B83A22" },
  break: { top: "#7FD3C4", bot: "#E3F6EF", a: "#3FAE9B", b: "#23806F" },
};

export function primaryLabel(s: Snapshot): { text: string; pause: boolean; disabled: boolean } {
  switch (s.phase) {
    case "focus":
      return s.paused
        ? { text: "Resume", pause: false, disabled: false }
        : { text: "Pause", pause: true, disabled: false };
    case "focusOver":
      return { text: "Start break", pause: false, disabled: false };
    case "break":
      return { text: "On break", pause: false, disabled: true };
    case "gapPending":
      return { text: "Answer first", pause: false, disabled: true };
    default:
      return { text: "Start focus", pause: false, disabled: false };
  }
}

function kind(s: Snapshot): string {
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
      return "Outside the cycle · not counted until you add it";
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
  primary,
  backToToday,
  onTaskAdded,
}: SceneProps) {
  const [jot, setJot] = useState("");
  const s = snapshot;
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
  const time =
    s.phase === "focusOver"
      ? since(live.sinceMs)
      : s.phase === "idle" || s.phase === "breakOver"
        ? "25:00"
        : clock(live.remainingMs);
  const p = primaryLabel(s);
  const taskText =
    s.phase === "idle" || s.phase === "breakOver"
      ? "Pick a to-do in Today, or just focus"
      : s.phase === "break"
        ? "Stand up, look far away"
        : (s.taskTitle ?? "Untitled focus — name it from Today");
  const untitled = s.taskTitle === null && (s.phase === "focus" || s.phase === "focusOver");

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
        <path
          className="hill"
          d="M0 520 C 180 440 360 470 520 520 S 860 600 1200 470 L1200 700 L0 700Z"
          fill={palette.a}
          opacity=".55"
        />
        <path
          className="hill"
          d="M0 590 C 220 520 420 560 640 600 S 980 640 1200 560 L1200 700 L0 700Z"
          fill={palette.a}
        />
        <path
          className="hill"
          d="M0 650 C 260 610 520 640 760 660 S 1060 670 1200 640 L1200 700 L0 700Z"
          fill={palette.b}
        />
      </svg>
      <div className="center">
        <div className="label">
          <b>{kind(s)}</b>
          <span className={untitled ? "t untitled" : "t"} title={taskText}>
            {taskText}
          </span>
        </div>
        <div className="time" role="timer" aria-label={`${kind(s)} ${time}`}>
          {time}
          {s.badge ? <span className="badge">+5 · break waiting</span> : null}
        </div>
        <p className="ssub">{subtitle(s)}</p>
        <div className="acts">
          <button
            type="button"
            className="pill"
            onClick={primary}
            disabled={p.disabled}
            aria-keyshortcuts="Space"
          >
            <span className="dot">{p.pause ? <PauseIcon /> : <PlayIcon />}</span>
            <span>{p.text}</span>{" "}
            <span aria-hidden="true">
              <kbd>Space</kbd>
            </span>
          </button>
          <button type="button" className="round" onClick={backToToday}>
            ← Today
          </button>
        </div>
      </div>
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
