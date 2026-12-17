import type { NotifyView } from "./types";

export type NotifyAction = "request" | "settings" | "test";

export interface NotifyStatus {
  /** `ok` when alerts reach the system, `warn` when something blocks them, `quiet` otherwise. */
  tone: "ok" | "warn" | "quiet";
  line: string;
  actions: NotifyAction[];
}

const FALLBACK = "The tray badge, the dial and the cards in the app still show each moment.";

function osName(v: NotifyView): string {
  return v.platform === "macos" ? "macOS" : v.platform === "windows" ? "Windows" : "This system";
}

/** What the panel says and offers for one state. Never claims delivery the OS hasn't allowed. */
export function notifyStatus(v: NotifyView): NotifyStatus {
  if (v.platform === "preview") {
    return {
      tone: "quiet",
      line: "The browser preview can't send desktop notifications. The desktop app can.",
      actions: [],
    };
  }
  if (!v.enabled) {
    return { tone: "quiet", line: `Off. ${FALLBACK}`, actions: [] };
  }
  switch (v.permission) {
    case "granted":
      return {
        tone: "ok",
        line: `${osName(v)} allows Work Time's notifications.`,
        actions: ["test"],
      };
    case "notDetermined":
      return {
        tone: "warn",
        line: `${osName(v)} hasn't been asked yet. Allow notifications to see them.`,
        actions: v.canRequest ? ["request"] : [],
      };
    case "denied":
      return {
        tone: "warn",
        line: `${v.detail ?? `${osName(v)} is blocking Work Time's notifications.`} ${FALLBACK}`,
        actions: v.canOpenSettings ? ["settings"] : [],
      };
    default:
      return {
        tone: "quiet",
        line: v.detail ?? `${osName(v)} didn't say whether notifications are allowed.`,
        actions: v.canOpenSettings ? ["test", "settings"] : ["test"],
      };
  }
}
