import { describe, expect, test } from "bun:test";
import { notifyStatus } from "./notify";
import type { NotifyView } from "./types";

function view(over: Partial<NotifyView>): NotifyView {
  return {
    enabled: true,
    platform: "macos",
    permission: "granted",
    canRequest: false,
    canOpenSettings: true,
    detail: null,
    ...over,
  };
}

describe("notification panel status (NAU-395)", () => {
  test("allowed on macOS offers a test notification", () => {
    expect(notifyStatus(view({}))).toEqual({
      tone: "ok",
      line: "macOS allows Work Time's notifications.",
      actions: ["test"],
    });
  });

  test("not asked yet on macOS offers the system prompt", () => {
    const s = notifyStatus(view({ permission: "notDetermined", canRequest: true }));
    expect(s.tone).toBe("warn");
    expect(s.line).toBe("macOS hasn't been asked yet. Allow notifications to see them.");
    expect(s.actions).toEqual(["request"]);
  });

  test("blocked by Windows points to settings and says the app still shows each moment", () => {
    const s = notifyStatus(
      view({
        platform: "windows",
        permission: "denied",
        detail: "Notifications for Work Time are off in Windows Settings.",
      }),
    );
    expect(s.tone).toBe("warn");
    expect(s.line).toBe(
      "Notifications for Work Time are off in Windows Settings. The tray badge, the dial and the cards in the app still show each moment.",
    );
    expect(s.actions).toEqual(["settings"]);
  });

  test("Windows never offers a permission prompt", () => {
    const s = notifyStatus(view({ platform: "windows", permission: "granted" }));
    expect(s.actions).not.toContain("request");
    expect(s.line).toBe("Windows allows Work Time's notifications.");
  });

  test("an unreadable state says why and claims nothing", () => {
    const s = notifyStatus(
      view({ permission: "unknown", detail: "This development build has no app identity." }),
    );
    expect(s.tone).toBe("quiet");
    expect(s.line).toBe("This development build has no app identity.");
    expect(s.actions).toEqual(["test", "settings"]);
  });

  test("turned off sends nothing and keeps the in-app signal", () => {
    const s = notifyStatus(view({ enabled: false, permission: "denied" }));
    expect(s.tone).toBe("quiet");
    expect(s.line).toBe(
      "Off. The tray badge, the dial and the cards in the app still show each moment.",
    );
    expect(s.actions).toEqual([]);
  });

  test("the browser preview says it can't notify", () => {
    const s = notifyStatus(view({ platform: "preview", enabled: false, permission: "unknown" }));
    expect(s.line).toBe(
      "The browser preview can't send desktop notifications. The desktop app can.",
    );
    expect(s.actions).toEqual([]);
  });
});
