import { useCallback, useEffect, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { invoke } from "@tauri-apps/api/core";
import { saveData } from "../tauri";
import type { LauncherData } from "../types";

/** Serialize commits and keep an explicit exit barrier for the latest React state. */
export function usePersistence(
  data: LauncherData,
  ready: boolean,
  onError: (message: string) => void,
  operationPending: () => boolean = () => false,
) {
  const latest = useRef({ data, ready });
  latest.current = { data, ready };
  const committed = useRef("");
  const queue = useRef(Promise.resolve());
  const pending = useRef(0);
  const [saving, setSaving] = useState(false);
  const errorHandler = useRef(onError);
  errorHandler.current = onError;
  const pendingOperation = useRef(operationPending);
  pendingOperation.current = operationPending;

  const initialize = useCallback((value: LauncherData) => {
    committed.current = JSON.stringify(value);
  }, []);
  const commit = useCallback((value: LauncherData) => {
    const serialized = JSON.stringify(value);
    pending.current += 1;
    setSaving(true);
    const next = queue.current
      .catch(() => {})
      .then(async () => {
        if (committed.current === serialized) return;
        await saveData(value);
        committed.current = serialized;
      });
    queue.current = next;
    void next
      .finally(() => {
        pending.current -= 1;
        if (!pending.current) setSaving(false);
      })
      .catch(() => {});
    return next;
  }, []);

  const flush = useCallback(async () => {
    while (pendingOperation.current())
      await new Promise((resolve) => window.setTimeout(resolve, 20));
    // Allow state updates from the completed operation to reach the latest snapshot.
    await new Promise((resolve) => window.setTimeout(resolve, 0));
    while (latest.current.ready) {
      const snapshot = latest.current.data;
      await commit(snapshot);
      if (JSON.stringify(latest.current.data) === committed.current) return;
    }
  }, [commit]);

  useEffect(() => {
    if (!ready) return;
    void commit(data).catch((error) =>
      errorHandler.current(`保存失败：${String(error)}`),
    );
  }, [data, ready, commit]);

  useEffect(() => {
    if (!("__TAURI_INTERNALS__" in window)) return;
    let disposed = false;
    let cleanup: (() => void) | undefined;
    void listen<{ nonce: number }>("prepare-exit", async (event) => {
      try {
        await flush();
        await invoke("finish_exit", { nonce: event.payload.nonce });
      } catch (error) {
        errorHandler.current(`保存失败，已取消退出：${String(error)}`);
      }
    })
      .then((unlisten) => {
        if (disposed) unlisten();
        else cleanup = unlisten;
      })
      .catch((error) => errorHandler.current(`退出监听失败：${String(error)}`));
    return () => {
      disposed = true;
      cleanup?.();
    };
  }, [flush]);

  return { saving, initialize, commit, flush };
}
