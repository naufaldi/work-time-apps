import { useState } from "react";
import { api } from "../lib/api";
import type { AuthView, Snapshot } from "../lib/types";
import { Panel } from "../ui";

interface AccountProps {
  auth: AuthView | null;
  snapshot: Snapshot;
  runAuth: (command: () => Promise<AuthView>) => Promise<void>;
}

function switchBlocker(s: Snapshot): string | null {
  switch (s.phase) {
    case "focus":
      return "Finish or stop the focus first, then switch accounts.";
    case "break":
      return "Wait for the break to end, then switch accounts.";
    case "gapPending":
      return "Answer the keep or discard question first.";
    default:
      return null;
  }
}

function chip(a: AuthView): { text: string; tone: string } {
  switch (a.status) {
    case "signedIn":
      return { text: a.account?.email ?? a.account?.name ?? "Signed in", tone: "on" };
    case "pending":
      return { text: "Waiting for browser…", tone: "wait" };
    case "needsSignIn":
      return { text: "Needs sign-in", tone: "warn" };
    case "preview":
      return { text: "Browser preview", tone: "off" };
    default:
      return { text: "Sign in", tone: "off" };
  }
}

/** Account chip and panel. Sign-in happens on Clerk's hosted page in the system browser. */
export function Account({ auth, snapshot, runAuth }: AccountProps) {
  const [confirming, setConfirming] = useState(false);
  if (!auth) return null;
  const c = chip(auth);
  const blocker = switchBlocker(snapshot);
  const unavailable = auth.status === "unconfigured" || auth.status === "preview";
  const who = auth.account?.email ?? auth.account?.name ?? "your account";

  const deleteConfirm = (
    <>
      <p className="panel-warn" role="alert">
        Sync isn't available yet, so this is the only copy of {who}'s to-dos and focus history.
        Deleting removes it from this computer and signs you out.
      </p>
      <div className="row-acts">
        <button type="button" className="btn quiet" onClick={() => setConfirming(false)}>
          Keep it
        </button>
        <button
          type="button"
          className="btn solid danger"
          onClick={() => {
            setConfirming(false);
            void runAuth(() => api.authSignOut(true));
          }}
        >
          Delete and sign out
        </button>
      </div>
    </>
  );
  const signOutButton = (
    <button
      type="button"
      className="btn quiet sign-out"
      disabled={blocker !== null}
      onClick={() => runAuth(() => api.authSignOut(false))}
    >
      Sign out
    </button>
  );
  const deleteLink = (
    <button
      type="button"
      className="panel-link"
      disabled={blocker !== null}
      onClick={() => setConfirming(true)}
    >
      Delete this computer's copy…
    </button>
  );
  const deleting = confirming && !blocker;

  const body = (() => {
    switch (auth.status) {
      case "signedIn":
        return (
          <>
            <p className="panel-note">
              Signed in as <b>{who}</b>. This account has its own to-dos and history on this
              computer. Signing out keeps them here, apart from other accounts. Sync between
              computers arrives with the sync service.
            </p>
            {blocker ? <p className="panel-warn">{blocker}</p> : null}
            {deleting ? (
              deleteConfirm
            ) : (
              <>
                <div className="row-acts">{signOutButton}</div>
                {deleteLink}
              </>
            )}
          </>
        );
      case "pending":
        return (
          <>
            <p className="panel-note">
              {auth.mode === "register" ? "Create your account" : "Sign in"} in the browser window
              that just opened. The timer keeps running here.
            </p>
            <div className="row-acts">
              <button type="button" className="btn quiet" onClick={() => runAuth(api.authCancel)}>
                Cancel
              </button>
            </div>
          </>
        );
      default:
        return (
          <>
            <p className="panel-note">
              {auth.status === "needsSignIn"
                ? `Your sign-in for ${who} ended. Your work on this computer is still here.`
                : "Optional. Without an account, everything stays on this computer."}
            </p>
            {blocker && !unavailable ? <p className="panel-warn">{blocker}</p> : null}
            {auth.status === "needsSignIn" && deleting ? (
              deleteConfirm
            ) : (
              <>
                <div className="row-acts">
                  {auth.status === "needsSignIn" ? (
                    signOutButton
                  ) : (
                    <button
                      type="button"
                      className="btn quiet"
                      disabled={unavailable || blocker !== null}
                      onClick={() => runAuth(() => api.authStart("register"))}
                    >
                      Register
                    </button>
                  )}
                  <button
                    type="button"
                    className="btn solid"
                    disabled={unavailable || blocker !== null}
                    onClick={() => runAuth(() => api.authStart("signIn"))}
                  >
                    {auth.status === "needsSignIn" ? "Sign in again" : "Sign in"}
                  </button>
                </div>
                {auth.status === "needsSignIn" ? deleteLink : null}
              </>
            )}
          </>
        );
    }
  })();

  return (
    <Panel
      triggerLabel={`Account: ${c.text}`}
      trigger={
        <>
          <span className={`acct-dot ${c.tone}`} aria-hidden="true" />
          <span className="acct-text">{c.text}</span>
        </>
      }
      title={auth.status === "signedIn" ? "Account" : "Sign in or register"}
      description={
        auth.status === "preview" || auth.status === "signedIn"
          ? undefined
          : "Clerk's sign-in page opens in your browser. Work Time never asks for your password."
      }
    >
      {auth.message && auth.status !== "signedIn" && auth.status !== "pending" ? (
        <p
          className={
            auth.status === "unconfigured" || auth.status === "preview" ? "panel-warn" : "panel-msg"
          }
          role="status"
        >
          {auth.message}
        </p>
      ) : null}
      {body}
    </Panel>
  );
}
