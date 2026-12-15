import { useCallback, useEffect, useRef, useState } from "react";
import { showToast } from "../ui";
import { api, errorMessage, subscribe } from "./api";
import type { AuthView, Snapshot, SyncView } from "./types";

/** Mirrors the Rust timer snapshot and a display clock aligned to the engine's clock. Every
 * window uses this one hook, so they all show the same deadline the same way. */
export function useSnapshotClock() {
  const [snapshot, setSnapshot] = useState<Snapshot | null>(null);
  const offset = useRef(0);
  const [now, setNow] = useState(() => Date.now());

  const accept = useCallback((s: Snapshot) => {
    offset.current = s.nowMs - Date.now();
    setSnapshot(s);
    setNow(s.nowMs);
  }, []);

  useEffect(() => {
    const unsubscribe = subscribe({ onSnapshot: accept });
    api.getSnapshot().then(accept, (e) => showToast(errorMessage(e)));
    return unsubscribe;
  }, [accept]);

  useEffect(() => {
    const id = window.setInterval(() => setNow(Date.now() + offset.current), 250);
    return () => window.clearInterval(id);
  }, []);

  const run = useCallback(
    async (command: () => Promise<Snapshot>): Promise<boolean> => {
      try {
        accept(await command());
        return true;
      } catch (e) {
        showToast(errorMessage(e));
        return false;
      }
    },
    [accept],
  );

  /** Like `run`, for a form that shows the failure in place: the message, or null on success. */
  const edit = useCallback(
    async (command: () => Promise<Snapshot>): Promise<string | null> => {
      try {
        accept(await command());
        return null;
      } catch (e) {
        return errorMessage(e);
      }
    },
    [accept],
  );

  return { snapshot, now, run, edit };
}

/** The main window: the timer plus account, sync and the quit question. */
export function useTimer(onConfirmQuit: () => void) {
  const { snapshot, now, run, edit } = useSnapshotClock();
  const [auth, setAuth] = useState<AuthView | null>(null);
  const [sync, setSync] = useState<SyncView | null>(null);
  const quitRef = useRef(onConfirmQuit);
  quitRef.current = onConfirmQuit;

  useEffect(() => {
    const unsubscribe = subscribe({
      onConfirmQuit: () => quitRef.current(),
      onAuth: setAuth,
      onSync: setSync,
    });
    api.authState().then(setAuth, () => undefined);
    api.syncState().then(setSync, () => undefined);
    return unsubscribe;
  }, []);

  const runAuth = useCallback(async (command: () => Promise<AuthView>) => {
    try {
      setAuth(await command());
    } catch (e) {
      showToast(errorMessage(e));
    }
  }, []);

  const runSync = useCallback(async (command: () => Promise<SyncView>) => {
    try {
      setSync(await command());
    } catch (e) {
      showToast(errorMessage(e));
    }
  }, []);

  return { snapshot, auth, sync, now, run, edit, runAuth, runSync };
}
