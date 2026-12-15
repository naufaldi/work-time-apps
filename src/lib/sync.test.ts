import { describe, expect, test } from "bun:test";
import { accountDeleteWarning, changes, deleteWarning, mergeSummary, syncLabel } from "./sync";
import type { SyncView } from "./types";

const view = (state: SyncView["state"], pending = 0): SyncView => ({
  state,
  pending,
  lastSyncedAt: null,
  message: null,
  mergeOffer: null,
});

describe("sync status a person sees", () => {
  test("offline work shows how much is waiting", () => {
    expect(syncLabel(view("offline", 3))?.text).toBe("Offline · 3 pending");
    expect(syncLabel(view("syncing", 1))?.text).toBe("Syncing · 1 pending");
    expect(syncLabel(view("synced"))?.text).toBe("Synced");
    expect(syncLabel(view("synced", 1))?.text).toBe("Syncing · 1 pending");
    expect(syncLabel(view("needsSignIn"))?.text).toBe("Needs sign-in");
  });

  test("signed out shows nothing about sync", () => {
    expect(syncLabel(view("off"))).toBeNull();
    expect(syncLabel(null)).toBeNull();
  });

  test("counts read naturally", () => {
    expect(changes(1)).toBe("1 change");
    expect(changes(3)).toBe("3 changes");
    expect(mergeSummary({ tasks: 2, sessions: 1, drinks: 0 })).toBe(
      "2 to-dos and 1 finished focus",
    );
    expect(mergeSummary({ tasks: 0, sessions: 3, drinks: 0 })).toBe("3 finished focuses");
    expect(mergeSummary({ tasks: 0, sessions: 0, drinks: 1 })).toBe("1 water log");
    expect(mergeSummary({ tasks: 1, sessions: 2, drinks: 3 })).toBe(
      "1 to-do, 2 finished focuses and 3 water logs",
    );
  });

  test("deleting warns about unsynced changes even while sign-in is needed", () => {
    expect(deleteWarning(view("needsSignIn", 2), "ana")).toContain(
      "2 changes from this computer haven't synced",
    );
    expect(deleteWarning(view("unconfigured"), "ana")).toContain("only copy");
    expect(deleteWarning(view("synced"), "ana")).toContain("Everything here is synced");
  });
});

describe("account deletion a person sees", () => {
  test("a deleted account reads as deleted, never as synced", () => {
    expect(syncLabel(view("deleted", 2))).toEqual({ text: "Account deleted", tone: "warn" });
    expect(deleteWarning(view("deleted", 2), "ana")).toContain("account was deleted");
  });

  test("the confirmation says what goes and counts unsynced work", () => {
    const none = accountDeleteWarning(0, "ana@example.com");
    expect(none).toContain("sync service and this computer");
    expect(none).toContain("your Clerk sign-in stays");
    expect(none).not.toContain("will be lost");
    expect(accountDeleteWarning(1, "ana")).toContain("1 change on this computer hasn't synced");
    expect(accountDeleteWarning(3, "ana")).toContain("3 changes on this computer haven't synced");
  });

  // NAU-154 round 1 (H5): CSV is the History ledger and omits unworked to-dos and water, so
  // every warning before a deletion points at the JSON export.
  test("every warning before a deletion points at the JSON export", () => {
    expect(accountDeleteWarning(2, "ana")).toContain("Export JSON first");
    expect(accountDeleteWarning(2, "ana")).not.toContain("Export first");
    expect(deleteWarning(view("deleted", 2), "ana")).toContain("Export JSON first");
    expect(deleteWarning(view("deleted", 2), "ana")).not.toContain("Export it first");
  });
});
