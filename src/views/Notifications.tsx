import { useCallback, useEffect, useState } from "react";
import { api, errorMessage } from "../lib/api";
import { type NotifyAction, notifyStatus } from "../lib/notify";
import type { NotifyView } from "../lib/types";
import { BellIcon, Panel, SettingSwitch, showToast } from "../ui";

const SENT = [
  "Focus starts, and focus ends with the break due",
  "A quiet reminder 5 minutes after focus ends",
  "Break starts and break ends",
  "Water reminders, as set in Water",
];

const ACTION_LABEL: Record<NotifyAction, string> = {
  request: "Allow notifications",
  settings: "Open notification settings",
  test: "Send a test",
};

/** Header bell: the per-computer notification switch, what it sends, and what the OS allows. */
export function Notifications() {
  const [view, setView] = useState<NotifyView | null>(null);
  const [busy, setBusy] = useState(false);

  const refresh = useCallback(() => {
    api.notifyState().then(setView, () => undefined);
  }, []);

  useEffect(() => {
    refresh();
    window.addEventListener("focus", refresh);
    return () => window.removeEventListener("focus", refresh);
  }, [refresh]);

  const act = async (work: () => Promise<NotifyView>) => {
    setBusy(true);
    try {
      setView(await work());
    } catch (e) {
      showToast(errorMessage(e));
    } finally {
      setBusy(false);
    }
  };

  const onAction = (a: NotifyAction) => {
    if (a === "request") return act(api.notifyRequest);
    if (a === "settings")
      return act(async () => {
        await api.notifyOpenSettings();
        return api.notifyState();
      });
    return act(async () => {
      await api.notifyTest();
      showToast("Test sent. If nothing appeared, check notification settings.");
      return api.notifyState();
    });
  };

  const status = view ? notifyStatus(view) : null;
  const blocked = status?.tone === "warn";
  return (
    <Panel
      triggerClassName="mini-open notify-open"
      triggerLabel={blocked ? "Notifications: blocked" : "Notifications"}
      onOpenChange={(open) => {
        if (open) refresh();
      }}
      trigger={
        <>
          <BellIcon />
          {blocked ? <span className="notify-dot" aria-hidden="true" /> : null}
        </>
      }
      title="Notifications"
      description="Desktop alerts from Work Time, even with the window closed. Saved on this computer."
    >
      {view && status ? (
        <>
          <div className="settings notify-settings">
            <SettingSwitch
              label="Desktop notifications"
              checked={view.enabled}
              disabled={busy || view.platform === "preview"}
              onCheckedChange={(on) => act(() => api.notifySet(on))}
            />
          </div>
          <p
            className={status.tone === "warn" ? "panel-warn" : "panel-msg"}
            role="status"
            data-tone={status.tone}
          >
            {status.line}
          </p>
          {status.actions.length > 0 ? (
            <div className="row-acts notify-acts">
              {status.actions.map((a, i) => (
                <button
                  key={a}
                  type="button"
                  className={i === 0 ? "btn solid" : "btn quiet"}
                  disabled={busy}
                  onClick={() => onAction(a)}
                >
                  {ACTION_LABEL[a]}
                </button>
              ))}
            </div>
          ) : null}
          <ul className="notify-list" aria-label="What Work Time sends">
            {SENT.map((s) => (
              <li key={s}>{s}</li>
            ))}
          </ul>
        </>
      ) : null}
    </Panel>
  );
}
