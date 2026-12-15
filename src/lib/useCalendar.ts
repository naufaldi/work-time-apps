import { useCallback, useEffect, useRef, useState } from "react";
import { showToast } from "../ui";
import { api, errorMessage, subscribeCalendar } from "./api";
import type { CalendarView } from "./types";

/** Mirrors the Rust Calendar view for the active profile. `profileKey` changes on sign-in or
 * sign-out, so the view is re-read for the new profile. Regaining focus asks for a refresh.
 * The view is only handed out while it is the one read for the open account: a reply asked
 * for the previous account and delivered after the account changed is dropped, and a view
 * held from before the change is not drawn until the new account's view arrives. */
export function useCalendar(profileKey: string) {
  const [held, setHeld] = useState<{ key: string; view: CalendarView | null }>({
    key: profileKey,
    view: null,
  });
  const epoch = useRef(-1);
  const asked = useRef(profileKey);
  asked.current = profileKey;
  const setView = useCallback((v: CalendarView, forKey: string = asked.current) => {
    if (forKey !== asked.current) return;
    /** Views from Rust can arrive out of order (an event and a command reply); an older one
     * never replaces a newer one, so a previous profile's state can't come back. */
    if (v.epoch < epoch.current) return;
    epoch.current = v.epoch;
    setHeld({ key: forKey, view: v });
  }, []);

  useEffect(() => subscribeCalendar((v) => setView(v)), [setView]);

  useEffect(() => {
    void profileKey;
    api.calendarState().then(
      (v) => setView(v, profileKey),
      () => undefined,
    );
  }, [profileKey, setView]);

  useEffect(() => {
    const onFocus = () => {
      const forKey = asked.current;
      api.calendarRefresh().then(
        (v) => setView(v, forKey),
        () => undefined,
      );
    };
    window.addEventListener("focus", onFocus);
    return () => window.removeEventListener("focus", onFocus);
  }, [setView]);

  const runCalendar = useCallback(
    async (command: () => Promise<CalendarView>) => {
      const forKey = asked.current;
      try {
        setView(await command(), forKey);
      } catch (e) {
        showToast(errorMessage(e));
      }
    },
    [setView],
  );

  return { calendar: held.key === profileKey ? held.view : null, runCalendar };
}
