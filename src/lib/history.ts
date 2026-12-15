import type { HistoryWeek } from "./types";

/**
 * The week to draw: only data the engine read from the profile that is open now. A reply read
 * from another profile (a switch landed between request and reply) is never shown.
 */
export function shownWeek(loaded: HistoryWeek | null, openProfile: string): HistoryWeek | null {
  return loaded && loaded.profile === openProfile ? loaded : null;
}
