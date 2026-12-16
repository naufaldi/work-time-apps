import { completionLine } from "./format";
import type { MiniAction, Snapshot } from "./types";

/** The mini window's one button. `action` is what the click asks Rust for; null is disabled. */
export function miniPrimary(s: Snapshot): { text: string; action: MiniAction | null } {
  switch (s.phase) {
    case "idle":
    case "breakOver":
      return { text: "Start focus", action: "startFocus" };
    case "focus":
      return s.paused ? { text: "Resume", action: "resume" } : { text: "Pause", action: "pause" };
    case "focusOver":
      return { text: "Start 5-minute break", action: "startBreak" };
    case "gapPending":
      return { text: "Answer in app", action: "showMain" };
    case "break":
      return { text: "On break", action: null };
  }
}

/** The static completion line under the clock once focus is done; null in every other phase. */
export function miniDetail(s: Snapshot): string | null {
  return s.phase === "focusOver" ? completionLine(s) : null;
}

/** The task line: the run's to-do, "Untitled" for an untitled run, or what the phase means. */
export function miniTask(s: Snapshot): string {
  switch (s.phase) {
    case "focus":
    case "focusOver":
    case "gapPending":
      return s.taskTitle ?? "Untitled";
    case "break":
      return "Stand up, look far away";
    case "breakOver":
      return "Break over · start when ready";
    default:
      return "No focus running";
  }
}
