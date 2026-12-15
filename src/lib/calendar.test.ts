import { expect, test } from "bun:test";
import {
  meetingHint,
  meetingLine,
  meetingTag,
  nextMeeting,
  stripStatus,
  upcoming,
  viewForAccount,
} from "./calendar";
import type { CalendarView, Meeting } from "./types";

const at = (h: number, m = 0, dayOffset = 0) => new Date(2026, 11, 15 + dayOffset, h, m).getTime();
const meeting = (start: number, end: number, title = "Design review"): Meeting => ({
  id: title,
  title,
  startMs: start,
  endMs: end,
  color: null,
});
const view = (over: Partial<CalendarView>): CalendarView => ({
  status: "connected",
  epoch: 1,
  email: "ana.work@example.com",
  meetings: [],
  fetchedAtMs: at(9, 12),
  stale: false,
  message: null,
  ...over,
});

test("a meeting reads as its local start–end and title", () => {
  expect(meetingLine(meeting(at(14), at(14, 30)))).toBe("14:00–14:30 · Design review");
});

test("tomorrow's meetings are labelled, a running one says now", () => {
  const now = at(13);
  expect(meetingTag(meeting(at(14), at(14, 30)), now)).toBeNull();
  expect(meetingTag(meeting(at(9, 30, 1), at(10, 0, 1)), now)).toBe("Tomorrow");
  expect(meetingTag(meeting(at(12, 30), at(13, 30)), now)).toBe("now");
});

test("an ended meeting drops off without waiting for a refresh", () => {
  const v = view({ meetings: [meeting(at(13), at(13, 30), "Standup"), meeting(at(14), at(15))] });
  expect(upcoming(v, at(13, 31)).map((m) => m.title)).toEqual(["Design review"]);
});

test("Scene's hint is the meeting's local start time", () => {
  expect(meetingHint(meeting(at(14), at(14, 30)))).toBe("Meeting at 14:00");
});

test("Scene hints at the next meeting that hasn't ended", () => {
  const v = view({
    meetings: [
      meeting(at(9), at(9, 30), "Standup"),
      meeting(at(14), at(14, 30)),
      meeting(at(16), at(16, 30), "Retro"),
    ],
  });
  expect(nextMeeting(v, at(13))?.title).toBe("Design review");
  expect(nextMeeting(v, at(14, 10))?.title).toBe("Design review");
  expect(nextMeeting(v, at(14, 30))?.title).toBe("Retro");
  expect(nextMeeting(v, at(17))).toBeNull();
});

test("Scene shows no hint unless this account's Calendar is connected and current", () => {
  const meetings = [meeting(at(14), at(14, 30))];
  for (const status of ["unavailable", "signedOut", "notConnected", "pending"] as const) {
    expect(nextMeeting(view({ status, email: null, meetings }), at(13))).toBeNull();
  }
  expect(nextMeeting(view({ meetings, stale: true }), at(13))).toBeNull();
  expect(nextMeeting(view({ meetings }), at(13))?.title).toBe("Design review");
});

test("after the account changes, only a view from a later generation is drawn", () => {
  const ana = view({ epoch: 5, meetings: [meeting(at(14), at(14, 30))] });
  const seen = viewForAccount(
    { account: "signedIn:ana", view: ana, epoch: 5 },
    "signedIn:ana",
    ana,
  );
  expect(seen).toEqual({ account: "signedIn:ana", view: ana, epoch: 5 });
  expect(viewForAccount(seen, "signedIn:ana", ana)).toBe(seen);
  const out = viewForAccount(seen, "signedOut:", ana);
  expect(out).toEqual({ account: "signedOut:", view: null, epoch: 5 });
  // a late reply or event for the previous account, still from generation 5
  const late = view({ epoch: 5, meetings: [meeting(at(14), at(14, 30))] });
  expect(viewForAccount(out, "signedOut:", late)).toBe(out);
  const older = view({ epoch: 4, meetings: [meeting(at(14), at(14, 30))] });
  expect(viewForAccount(out, "signedOut:", older)).toBe(out);
  const signedOut = view({ status: "signedOut", email: null, epoch: 7 });
  expect(viewForAccount(out, "signedOut:", signedOut)).toEqual({
    account: "signedOut:",
    view: signedOut,
    epoch: 7,
  });
});

test("for one account a newer list replaces the drawn one, an older one never does", () => {
  const first = view({ epoch: 4, meetings: [meeting(at(14), at(14, 30))] });
  const seen = viewForAccount(
    { account: "signedIn:ana", view: first, epoch: 4 },
    "signedIn:ana",
    first,
  );
  const refreshed = view({ epoch: 4, meetings: [meeting(at(16), at(16, 30), "Retro")] });
  expect(viewForAccount(seen, "signedIn:ana", refreshed).view).toBe(refreshed);
  const older = view({ epoch: 3, meetings: [meeting(at(9), at(9, 30), "Standup")] });
  expect(viewForAccount(seen, "signedIn:ana", older)).toBe(seen);
  expect(viewForAccount(seen, "signedIn:ana", null)).toBe(seen);
});

test("offline shows the last list as of its fetch time, or not available", () => {
  expect(stripStatus(view({ stale: true }))).toBe("as of 09:12");
  expect(stripStatus(view({ stale: true, fetchedAtMs: null }))).toBe("Not available");
  expect(stripStatus(view({ fetchedAtMs: null }))).toBe("Loading meetings…");
  expect(stripStatus(view({ status: "notConnected", email: null }))).toBe("Not connected");
  expect(stripStatus(view({ status: "signedOut", email: null }))).toBe(
    "Sign in to connect Google Calendar",
  );
});
