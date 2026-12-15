import type { SyncView } from "./types";

export interface SyncLabel {
  text: string;
  tone: "on" | "wait" | "warn" | "off";
}

/** The quiet sync state shown with the account: Synced · Syncing · Offline, N pending · Needs sign-in. */
export function syncLabel(sync: SyncView | null): SyncLabel | null {
  if (!sync) return null;
  const pending = sync.pending > 0 ? ` · ${sync.pending} pending` : "";
  switch (sync.state) {
    case "synced":
      return sync.pending > 0
        ? { text: `Syncing${pending}`, tone: "wait" }
        : { text: "Synced", tone: "on" };
    case "syncing":
      return { text: sync.pending > 0 ? `Syncing${pending}` : "Syncing…", tone: "wait" };
    case "offline":
      return { text: `Offline${pending}`, tone: "warn" };
    case "needsSignIn":
      return { text: "Needs sign-in", tone: "warn" };
    case "error":
      return { text: `Sync paused${pending}`, tone: "warn" };
    case "unconfigured":
      return { text: "Sync isn't set up", tone: "off" };
    case "deleted":
      return { text: "Account deleted", tone: "warn" };
    default:
      return null;
  }
}

export function changes(n: number): string {
  return n === 1 ? "1 change" : `${n} changes`;
}

export function mergeSummary(offer: { tasks: number; sessions: number; drinks: number }): string {
  const parts: string[] = [];
  if (offer.tasks > 0) parts.push(offer.tasks === 1 ? "1 to-do" : `${offer.tasks} to-dos`);
  if (offer.sessions > 0)
    parts.push(offer.sessions === 1 ? "1 finished focus" : `${offer.sessions} finished focuses`);
  if (offer.drinks > 0)
    parts.push(offer.drinks === 1 ? "1 water log" : `${offer.drinks} water logs`);
  if (parts.length < 3) return parts.join(" and ");
  return `${parts.slice(0, -1).join(", ")} and ${parts.at(-1)}`;
}

/** What deleting this computer's copy costs, from a freshly read sync state. */
export function deleteWarning(sync: SyncView | null, who: string): string {
  if (!sync || sync.state === "off" || sync.state === "unconfigured" || sync.state === "preview") {
    return `Sync isn't set up, so this is the only copy of ${who}'s to-dos and focus history. Deleting removes it from this computer and signs you out.`;
  }
  if (sync.state === "deleted") {
    return `${who}'s account was deleted, so nothing here can sync. Deleting removes this computer's copy and signs you out. Export JSON first if you want to keep it.`;
  }
  if (sync.pending > 0) {
    return `${changes(sync.pending)} from this computer ${sync.pending === 1 ? "hasn't" : "haven't"} synced yet and will be lost. Everything already synced stays in ${who}'s account.`;
  }
  return `Everything here is synced to ${who}'s account and comes back when you sign in. Deleting removes this computer's copy and signs you out.`;
}

/** What deleting the whole account removes, from a freshly read sync state. */
export function accountDeleteWarning(pending: number | null, who: string): string {
  const base = `Deletes ${who}'s to-dos, focus history, breaks and water logs from Work Time's sync service and this computer, then signs you out. Other computers stop syncing. This can't be undone; your Clerk sign-in stays.`;
  if (pending === null || pending === 0) return base;
  return `${base} ${changes(pending)} on this computer ${pending === 1 ? "hasn't" : "haven't"} synced and will be lost. Export JSON first to keep a copy.`;
}
