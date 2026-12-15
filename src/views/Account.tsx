import { useState } from "react";
import { api, errorMessage } from "../lib/api";
import { accountDeleteWarning, changes, deleteWarning, mergeSummary, syncLabel } from "../lib/sync";
import type { AuthView, ExportFormat, Snapshot, SyncView } from "../lib/types";
import { Panel } from "../ui";

interface AccountProps {
  auth: AuthView | null;
  sync: SyncView | null;
  snapshot: Snapshot;
  runAuth: (command: () => Promise<AuthView>) => Promise<void>;
  runSync: (command: () => Promise<SyncView>) => Promise<void>;
}

/** Nothing is deleted when the unsynced count can't be read: there would be nothing to confirm. */
const CHECK_FAILED = "Couldn't check for unsynced changes. Nothing was deleted.";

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

function chip(a: AuthView, sync: SyncView | null): { text: string; tone: string } {
  switch (a.status) {
    case "signedIn": {
      const label = syncLabel(sync);
      const tone = label?.tone === "warn" || label?.tone === "wait" ? label.tone : "on";
      return { text: a.account?.email ?? a.account?.name ?? "Signed in", tone };
    }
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

/** US-121: saves the active profile's finished work to Downloads, signed in or out. */
function ExportData() {
  const [busy, setBusy] = useState<ExportFormat | null>(null);
  const [message, setMessage] = useState<{ text: string; ok: boolean } | null>(null);
  const save = async (format: ExportFormat) => {
    setBusy(format);
    try {
      const saved = await api.exportData(format);
      setMessage({ text: `Saved ${saved.fileName} in ${saved.folder}.`, ok: true });
    } catch (e) {
      setMessage({ text: errorMessage(e), ok: false });
    } finally {
      setBusy(null);
    }
  };
  return (
    <section className="data-export" aria-label="Export your data">
      <p className="data-title">Your data</p>
      <p className="data-note">
        JSON keeps everything: to-dos, focus history with its categories, to-do links and extra
        focus, breaks and water logs. CSV is the History ledger for spreadsheets. No sign-in details
        are included.
      </p>
      <div className="data-acts">
        <button
          type="button"
          className="btn quiet export-json"
          disabled={busy !== null}
          onClick={() => void save("json")}
        >
          {busy === "json" ? "Saving…" : "Export JSON"}
        </button>
        <button
          type="button"
          className="btn quiet export-csv"
          disabled={busy !== null}
          onClick={() => void save("csv")}
        >
          {busy === "csv" ? "Saving…" : "Export CSV"}
        </button>
      </div>
      {message ? (
        <p
          className={`export-msg ${message.ok ? "panel-msg" : "panel-warn"}`}
          role={message.ok ? "status" : "alert"}
        >
          {message.text}
        </p>
      ) : null}
    </section>
  );
}

/**
 * The panel's contents. They unmount when the panel closes, so a sign-out or delete
 * confirmation never outlives the panel it was asked in.
 */
function AccountBody({
  auth,
  sync,
  snapshot,
  runAuth,
  runSync,
}: AccountProps & { auth: AuthView }) {
  const [confirming, setConfirming] = useState(false);
  /** The unsynced count the person saw when they were asked to confirm deleting. */
  const [shownPending, setShownPending] = useState<number | null>(null);
  const [leaving, setLeaving] = useState(false);
  const [removing, setRemoving] = useState(false);
  const [typed, setTyped] = useState("");
  const [removeBusy, setRemoveBusy] = useState(false);
  const [removeError, setRemoveError] = useState<string | null>(null);
  const label = syncLabel(sync);
  const pending = sync?.pending ?? 0;
  const syncing = sync !== null && sync.state !== "off" && sync.state !== "unconfigured";
  const blocker = switchBlocker(snapshot);
  const unavailable = auth.status === "unconfigured" || auth.status === "preview";
  const who = auth.account?.email ?? auth.account?.name ?? "your account";
  const accountDeleted = sync?.state === "deleted";

  const deleteConfirm = (
    <>
      <p className="panel-warn" role="alert">
        {deleteWarning(sync, who)}
      </p>
      <div className="row-acts">
        <button type="button" className="btn quiet" onClick={() => setConfirming(false)}>
          Keep it
        </button>
        <button
          type="button"
          className="btn solid danger"
          onClick={async () => {
            const fresh = await api.syncState().catch(() => null);
            if (fresh) await runSync(async () => fresh);
            if (!fresh || fresh.pending !== shownPending) {
              setShownPending(fresh?.pending ?? null);
              return;
            }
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
      onClick={async () => {
        const fresh = await api.syncState().catch(() => sync);
        if (fresh) await runSync(async () => fresh);
        const configured =
          fresh !== null && fresh.state !== "off" && fresh.state !== "unconfigured";
        if (configured && fresh.pending > 0 && auth.status === "signedIn") setLeaving(true);
        else void runAuth(() => api.authSignOut(false));
      }}
    >
      Sign out
    </button>
  );
  const leaveConfirm = accountDeleted ? (
    <>
      <p className="panel-warn" role="alert">
        {changes(pending)} here never synced and won't: this account was deleted. They stay on this
        computer, apart from other accounts, until you delete this computer's copy.
      </p>
      <div className="row-acts">
        <button
          type="button"
          className="btn quiet sign-out-anyway"
          onClick={() => {
            setLeaving(false);
            void runAuth(() => api.authSignOut(false));
          }}
        >
          Sign out anyway
        </button>
      </div>
    </>
  ) : (
    <>
      <p className="panel-warn" role="alert">
        {changes(pending)} not yet synced. {pending === 1 ? "It stays" : "They stay"} on this
        computer and {pending === 1 ? "uploads" : "upload"} the next time you sign in as {who}.
      </p>
      <div className="row-acts">
        <button
          type="button"
          className="btn quiet sign-out-anyway"
          onClick={() => {
            setLeaving(false);
            void runAuth(() => api.authSignOut(false));
          }}
        >
          Sign out anyway
        </button>
        <button
          type="button"
          className="btn solid sync-now"
          onClick={() => {
            setLeaving(false);
            void runSync(api.syncNow);
          }}
        >
          Sync now
        </button>
      </div>
    </>
  );
  const offer = auth.status === "signedIn" && syncing ? sync?.mergeOffer : null;
  const mergePrompt = offer ? (
    <section className="merge" aria-label="Signed-out work on this computer">
      <p className="panel-msg">
        This computer has {mergeSummary(offer)} from before you signed in. Move{" "}
        {offer.tasks + offer.sessions + offer.drinks === 1 ? "it" : "them"} into {who}? Moved work
        syncs to your other computers.
      </p>
      <div className="row-acts">
        <button
          type="button"
          className="btn quiet merge-keep"
          onClick={() => void runSync(() => api.syncMergeLocal(false))}
        >
          Keep separate
        </button>
        <button
          type="button"
          className="btn solid merge-move"
          onClick={() => void runSync(() => api.syncMergeLocal(true))}
        >
          Move into account
        </button>
      </div>
    </section>
  ) : null;
  const syncLine =
    auth.status === "signedIn" && label ? (
      <p className="sync-line" role="status">
        <span className={`acct-dot ${label.tone}`} aria-hidden="true" />
        <span className="sync-text">{label.text}</span>
        {sync?.state !== "unconfigured" &&
        sync?.state !== "needsSignIn" &&
        sync?.state !== "deleted" ? (
          <button
            type="button"
            className="panel-link sync-now-link"
            onClick={() => void runSync(api.syncNow)}
          >
            Sync now
          </button>
        ) : null}
      </p>
    ) : null;
  const deleteLink = (
    <button
      type="button"
      className="panel-link"
      disabled={blocker !== null}
      onClick={async () => {
        const fresh = await api.syncState().catch(() => null);
        if (fresh) await runSync(async () => fresh);
        setShownPending(fresh?.pending ?? null);
        setConfirming(true);
      }}
    >
      Delete this computer's copy…
    </button>
  );
  const deleting = confirming && !blocker;
  const canRemoveAccount =
    auth.status === "signedIn" && syncing && !accountDeleted && sync?.state !== "needsSignIn";
  const removeLink = canRemoveAccount ? (
    <button
      type="button"
      className="panel-link delete-account-link"
      disabled={blocker !== null}
      onClick={async () => {
        // Fail closed: without a fresh count there is nothing to confirm against.
        const fresh = await api.syncState().catch(() => null);
        if (!fresh) {
          setRemoveError(CHECK_FAILED);
          return;
        }
        await runSync(async () => fresh);
        setShownPending(fresh.pending);
        setTyped("");
        setRemoveError(null);
        setRemoving(true);
      }}
    >
      Delete account…
    </button>
  ) : null;
  const confirmed = typed.trim().toLowerCase() === "delete";
  const removeConfirm = (
    <form
      className="delete-account-confirm"
      aria-label="Delete account"
      onSubmit={async (e) => {
        e.preventDefault();
        if (!confirmed || removeBusy) return;
        setRemoveError(null);
        // Fail closed: the count the person confirmed must still be readable, and unchanged.
        const fresh = await api.syncState().catch(() => null);
        if (!fresh) {
          setRemoveError(CHECK_FAILED);
          return;
        }
        await runSync(async () => fresh);
        if (fresh.pending !== shownPending) {
          setShownPending(fresh.pending);
          return;
        }
        setRemoveBusy(true);
        try {
          const view = await api.accountDelete(shownPending ?? fresh.pending);
          setRemoving(false);
          await runAuth(async () => view);
        } catch (err) {
          setRemoveError(errorMessage(err));
        } finally {
          setRemoveBusy(false);
        }
      }}
    >
      <p className="panel-warn" role="alert">
        {accountDeleteWarning(shownPending, who)}
      </p>
      <label className="confirm-field">
        <span>
          Type <b>delete</b> to confirm
        </span>
        <input
          className="delete-account-input"
          value={typed}
          onChange={(e) => setTyped(e.target.value)}
          autoComplete="off"
          spellCheck={false}
          disabled={removeBusy}
        />
      </label>
      {removeError ? (
        <p className="panel-warn delete-account-error" role="alert">
          {removeError}
        </p>
      ) : null}
      <div className="row-acts">
        <button
          type="button"
          className="btn quiet delete-account-keep"
          disabled={removeBusy}
          onClick={() => setRemoving(false)}
        >
          Keep account
        </button>
        <button
          type="submit"
          className="btn solid danger delete-account-go"
          disabled={!confirmed || removeBusy}
        >
          {removeBusy ? "Deleting…" : "Delete account"}
        </button>
      </div>
    </form>
  );

  const body = (() => {
    switch (auth.status) {
      case "signedIn":
        return (
          <>
            <p className="panel-note" hidden={removing && !blocker && canRemoveAccount}>
              Signed in as <b>{who}</b>. To-dos, finished focus and breaks with their categories,
              to-do links and extra focus, and water logs sync between your computers; a running
              timer and water reminders stay on the computer they run on. Signing out keeps this
              account's copy here, apart from other accounts.
            </p>
            {syncLine}
            {auth.message ? (
              <p className="panel-warn" role="alert">
                {auth.message}
              </p>
            ) : null}
            {sync?.message &&
            (sync.state === "offline" || sync.state === "error" || accountDeleted) ? (
              <p className={`sync-msg ${accountDeleted ? "panel-warn" : "panel-msg"}`}>
                {sync.message}
              </p>
            ) : null}
            {mergePrompt}
            {blocker ? <p className="panel-warn">{blocker}</p> : null}
            {leaving && !blocker ? (
              leaveConfirm
            ) : deleting ? (
              deleteConfirm
            ) : removing && !blocker && canRemoveAccount ? (
              removeConfirm
            ) : (
              <div className="row-acts">{signOutButton}</div>
            )}
            <ExportData />
            {!leaving && !deleting && !(removing && !blocker && canRemoveAccount) ? (
              <>
                {removeError ? (
                  <p className="panel-warn delete-account-error" role="alert">
                    {removeError}
                  </p>
                ) : null}
                <div className="danger-links">
                  {deleteLink}
                  {removeLink}
                </div>
              </>
            ) : null}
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
            {auth.status === "preview" ? null : <ExportData />}
          </>
        );
    }
  })();

  return (
    <>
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
    </>
  );
}

/** Account chip and panel. Sign-in happens on Clerk's hosted page in the system browser. */
export function Account(props: AccountProps) {
  const { auth, sync } = props;
  if (!auth) return null;
  const c = chip(auth, sync);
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
      <AccountBody {...props} auth={auth} />
    </Panel>
  );
}
