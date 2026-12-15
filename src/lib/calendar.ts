import { hhmm } from "./format";
import type { CalendarView, Meeting } from "./types";

/** "14:00–14:30 · Design review" in local time. */
export function meetingLine(m: Meeting): string {
  return `${hhmm(m.startMs)}–${hhmm(m.endMs)} · ${m.title}`;
}

function dayIndex(ms: number): number {
  const d = new Date(ms);
  return Math.round(new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime() / 86_400_000);
}

/** "now" while it runs, "Tomorrow" for tomorrow's meetings, otherwise nothing. */
export function meetingTag(m: Meeting, now: number): "now" | "Tomorrow" | null {
  if (m.startMs <= now && now < m.endMs) return "now";
  return dayIndex(m.startMs) > dayIndex(now) ? "Tomorrow" : null;
}

/** Meetings still worth showing at `now` (the list can outlive a meeting between refreshes). */
export function upcoming(view: CalendarView, now: number): Meeting[] {
  return view.meetings.filter((m) => m.endMs > now);
}

/** Scene's quiet hint for the next meeting (US-133): "Meeting at 14:00" in local time. */
export function meetingHint(m: Meeting): string {
  return `Meeting at ${hhmm(m.startMs)}`;
}

/** The one meeting Scene hints at: the first of the list that has not ended (the list is
 * sorted by start, as Up next relies on). Only while this account's Calendar is connected
 * and the list is current: an offline list stays in Today's strip, marked, and is not hinted
 * on Scene. */
export function nextMeeting(view: CalendarView, now: number): Meeting | null {
  if (view.status !== "connected" || view.stale) return null;
  return upcoming(view, now)[0] ?? null;
}

/** What is known about the Calendar view for one account: the view that may be drawn, and
 * the newest generation seen. */
export interface AccountView {
  account: string;
  view: CalendarView | null;
  epoch: number;
}

/**
 * Decides which Calendar view may be drawn for `account`. Rust bumps the generation on every
 * profile change, so once the account changes only a view from a later generation belongs to
 * the new account. That closes the view held from before the change, a late reply to a
 * command asked for the previous account, and a late event from before it, none of which can
 * be told apart by identity alone.
 */
export function viewForAccount(
  seen: AccountView,
  account: string,
  view: CalendarView | null,
): AccountView {
  if (seen.account !== account) return { account, view: null, epoch: seen.epoch };
  if (!view || view === seen.view) return seen;
  if (view.epoch > seen.epoch) return { account, view, epoch: view.epoch };
  // Same generation: a newer list for the same account replaces the one drawn.
  if (view.epoch === seen.epoch && seen.view) return { account, view, epoch: seen.epoch };
  return seen;
}

/** The short status beside "Up next". */
export function stripStatus(view: CalendarView): string {
  switch (view.status) {
    case "unavailable":
      return "Calendar isn’t set up in this build";
    case "signedOut":
      return "Sign in to connect Google Calendar";
    case "notConnected":
      return "Not connected";
    case "pending":
      return "Waiting for Google in your browser…";
    default:
      if (view.fetchedAtMs === null) return view.stale ? "Not available" : "Loading meetings…";
      return view.stale ? `as of ${hhmm(view.fetchedAtMs)}` : "Google Calendar · read-only";
  }
}
