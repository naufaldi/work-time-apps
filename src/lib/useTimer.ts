import { useCallback, useEffect, useRef, useState } from "react";
import { showToast } from "../ui";
import { api, errorMessage, subscribe } from "./api";
import type { AuthView, Snapshot } from "./types";

/** Mirrors the Rust snapshot and a display clock aligned to the engine's clock. */
export function useTimer(onConfirmQuit: () => void) {
  const [snapshot, setSnapshot] = useState<Snapshot | null>(null);
  const [auth, setAuth] = useState<AuthView | null>(null);
  const offset = useRef(0);
  const [now, setNow] = useState(() => Date.now());
  const quitRef = useRef(onConfirmQuit);
  quitRef.current = onConfirmQuit;

  const accept = useCallback((s: Snapshot) => {
    offset.current = s.nowMs - Date.now();
    setSnapshot(s);
    setNow(s.nowMs);
  }, []);

  useEffect(() => {
    const unsubscribe = subscribe({
      onSnapshot: accept,
      onConfirmQuit: () => quitRef.current(),
      onAuth: setAuth,
    });
    api.getSnapshot().then(accept, (e) => showToast(errorMessage(e)));
    api.authState().then(setAuth, () => undefined);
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

  const runAuth = useCallback(async (command: () => Promise<AuthView>) => {
    try {
      setAuth(await command());
    } catch (e) {
      showToast(errorMessage(e));
    }
  }, []);

  return { snapshot, auth, now, run, runAuth };
}
