import { useEffect, useEffectEvent, useRef, useState } from "react";
import type { DiskReport, Progress, ScanEvent, ScanReport } from "@/bindings";
import { toCommandError, type UiError } from "@/lib/command-error";
import { cancelScan, startScan } from "./scan";

export type ScanState =
  | { status: "scanning"; progress: Progress | null }
  | { status: "cancelled" }
  | { status: "failed"; error: UiError };

function toState(event: Exclude<ScanEvent, { type: "finished" | "diskFinished" }>): ScanState {
  switch (event.type) {
    case "progress":
      return { status: "scanning", progress: event };
    case "cancelled":
      return { status: "cancelled" };
    case "failed":
      return { status: "failed", error: event.error };
  }
}

/**
 * Runs one scan for as long as the caller is mounted. To scan again, mount the caller again, so that
 * nothing of the old scan can reach the new one. A result is handed to `onFinished`.
 */
export function useScan(
  rootId: number,
  onFinished: (scanId: number, report: ScanReport) => void,
  onDiskFinished?: (report: DiskReport) => void,
) {
  const [state, setState] = useState<ScanState>({ status: "scanning", progress: null });
  const [cancelling, setCancelling] = useState(false);
  const stop = useRef<() => void>(() => undefined);
  const finish = useEffectEvent(onFinished);
  const finishDisk = useEffectEvent((report: DiskReport) => onDiskFinished?.(report));

  useEffect(() => {
    let scanId: number | null = null;
    let stopped = false;
    let ended = false;
    let left = false;

    function send() {
      if (scanId === null || ended) return;
      // Cancelling a scan that has ended is no error, so there is nothing to tell the user. Should it
      // fail anyway, the button works again.
      void cancelScan(scanId).catch(() => {
        setCancelling(false);
      });
    }
    stop.current = () => {
      stopped = true;
      send();
    };

    // StrictMode runs this effect, its cleanup and the effect again in one go. Starting a moment later
    // lets the first run see that it has been left, so only one scan starts.
    queueMicrotask(() => {
      if (left) return;
      startScan(rootId, (event) => {
        if (event.type !== "progress") ended = true;
        if (left) return;
        if (event.type === "finished") finish(event.scanId, event.report);
        else if (event.type === "diskFinished") finishDisk(event.report);
        else setState(toState(event));
      }).then(
        (id) => {
          scanId = id;
          // The user asked to cancel, or left, before the id was known.
          if (stopped) send();
        },
        (error: unknown) => {
          if (!left) setState({ status: "failed", error: toCommandError(error) });
        },
      );
    });

    return () => {
      left = true;
      stopped = true;
      send();
    };
  }, [rootId]);

  function cancel() {
    if (cancelling) return;
    setCancelling(true);
    stop.current();
  }

  return { state, cancelling, cancel };
}
