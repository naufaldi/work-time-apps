import { api } from "../lib/api";
import { meetingLine, meetingTag, stripStatus, upcoming } from "../lib/calendar";
import type { CalendarView } from "../lib/types";
import { Panel } from "../ui";

interface UpNextProps {
  view: CalendarView;
  now: number;
  run: (command: () => Promise<CalendarView>) => Promise<void>;
}

const SHOWN = 4;

function CalendarPanel({ view, run }: Omit<UpNextProps, "now">) {
  const body = (() => {
    switch (view.status) {
      case "pending":
        return (
          <>
            <p className="panel-note">
              Pick your Google account in the browser window that just opened. The timer keeps
              running here.
            </p>
            <div className="row-acts">
              <button type="button" className="btn quiet" onClick={() => run(api.calendarCancel)}>
                Cancel
              </button>
            </div>
          </>
        );
      case "connected":
        return (
          <>
            <p className="panel-note">
              Showing meetings from <b>{view.email ?? "your Google account"}</b>, read-only. Work
              Time checks every 5 minutes and when you come back to it, and never changes your
              calendar.
            </p>
            <div className="row-acts">
              <button
                type="button"
                className="btn quiet cal-disconnect"
                onClick={() => run(api.calendarDisconnect)}
              >
                Disconnect
              </button>
            </div>
          </>
        );
      case "signedOut":
        return (
          <p className="panel-note">
            Calendar belongs to your Work Time account. Sign in first, then connect the Google
            account whose meetings you want to see. Signed out, Work Time doesn’t contact Google.
          </p>
        );
      default:
        return (
          <>
            <p className="panel-note">
              Optional. Work Time lists your upcoming meetings in Today and never creates, edits or
              deletes events. Meetings never count as focus.
            </p>
            <div className="row-acts">
              <button
                type="button"
                className="btn solid cal-connect"
                disabled={view.status === "unavailable"}
                onClick={() => run(api.calendarConnect)}
              >
                Connect Google Calendar
              </button>
            </div>
          </>
        );
    }
  })();
  return (
    <Panel
      triggerClassName="cal-trigger"
      triggerLabel={
        view.status === "notConnected" ? "Connect Google Calendar" : "Google Calendar settings"
      }
      trigger={view.status === "notConnected" ? "Connect Calendar" : "Calendar"}
      title="Google Calendar"
      description="Read-only, and separate from your Work Time sign-in. Google asks you which account to use."
    >
      {view.status === "unavailable" && view.message ? null : (
        <p className="panel-note">{stripStatus(view)}</p>
      )}
      {view.message && view.status !== "pending" ? (
        <p className={view.status === "unavailable" ? "panel-warn" : "panel-msg"} role="status">
          {view.message}
        </p>
      ) : null}
      {body}
    </Panel>
  );
}

/** Today's "Up next" strip: upcoming meetings from Google Calendar, shown and never counted. */
export function UpNext({ view, now, run }: UpNextProps) {
  const meetings = view.status === "connected" ? upcoming(view, now) : [];
  const shown = meetings.slice(0, SHOWN);
  const more = meetings.length - shown.length;
  const note =
    view.status === "notConnected" || view.status === "connected" || view.status === "signedOut"
      ? view.message
      : null;
  const hasMeetings = shown.length > 0 && view.fetchedAtMs !== null;
  const showStatus = hasMeetings || view.stale || view.status === "pending";
  return (
    <section
      className={showStatus || note ? "upnext" : "upnext quiet"}
      aria-label="Calendar"
      data-status={view.status}
    >
      <div className="upnext-head">
        {hasMeetings ? <h2 className="upnext-label">Up next</h2> : null}
        <span
          className={
            !showStatus ? "sr-only" : view.stale ? "upnext-status is-stale" : "upnext-status"
          }
        >
          {stripStatus(view)}
        </span>
        <CalendarPanel view={view} run={run} />
      </div>
      {hasMeetings ? (
        <ol className="upnext-list" aria-label="Upcoming meetings">
          {shown.map((m) => {
            const tag = meetingTag(m, now);
            return (
              <li key={`${m.id}-${m.startMs}`} className="mtg" title={meetingLine(m)}>
                <i
                  className="mtg-dot"
                  aria-hidden="true"
                  style={m.color ? { background: m.color } : undefined}
                />
                <span className="mtg-line">{meetingLine(m)}</span>
                {tag ? (
                  <span className={`mtg-tag ${tag === "now" ? "is-now" : ""}`}>{tag}</span>
                ) : null}
              </li>
            );
          })}
          {more > 0 ? <li className="mtg-more">+{more} more later</li> : null}
        </ol>
      ) : null}
      {note ? (
        <p className="upnext-msg" role="status">
          {note}
        </p>
      ) : null}
    </section>
  );
}
