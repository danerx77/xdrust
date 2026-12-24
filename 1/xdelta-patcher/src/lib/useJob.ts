import { useCallback, useEffect, useRef, useState } from "react";
import { bridge, BridgeError } from "./bridge";
import type { LogEvent, ProgressEvent } from "./types";

/**
 * Stan jednego zadania (analiza / budowanie / stosowanie): postęp, log, flaga "w toku".
 * Zdarzenia z backendu są zapisywane tylko wtedy, gdy to zadanie jest aktywne.
 */
export function useJob(onBusy?: (busy: boolean) => void) {
  const [running, setRunning] = useState(false);
  const [progress, setProgress] = useState<ProgressEvent | null>(null);
  const [logs, setLogs] = useState<LogEvent[]>([]);
  const active = useRef(false);
  const busyCb = useRef(onBusy);
  busyCb.current = onBusy;

  useEffect(() => {
    const offP = bridge.onProgress((p) => {
      if (active.current) setProgress(p);
    });
    const offL = bridge.onLog((l) => {
      if (active.current) setLogs((prev) => (prev.length > 1500 ? [...prev.slice(-1000), l] : [...prev, l]));
    });
    return () => {
      offP();
      offL();
    };
  }, []);

  const exec = useCallback(async <T,>(fn: () => Promise<T>, opts: { keepLogs?: boolean } = {}): Promise<T | null> => {
    active.current = true;
    setRunning(true);
    busyCb.current?.(true);
    setProgress(null);
    if (!opts.keepLogs) setLogs([]);
    try {
      return await fn();
    } catch (e) {
      const err = e as BridgeError;
      setLogs((prev) => [
        ...prev,
        { level: err.cancelled ? "warn" : "error", message: err.message, time: Date.now() },
      ]);
      return null;
    } finally {
      active.current = false;
      setRunning(false);
      busyCb.current?.(false);
    }
  }, []);

  const addLog = useCallback((level: LogEvent["level"], message: string) => {
    setLogs((prev) => [...prev, { level, message, time: Date.now() }]);
  }, []);

  /** Czyści postęp i dziennik (np. przy „Wyczyść wszystko”). */
  const reset = useCallback(() => {
    setProgress(null);
    setLogs([]);
  }, []);

  return { running, progress, logs, exec, addLog, clearLogs: () => setLogs([]), reset };
}
