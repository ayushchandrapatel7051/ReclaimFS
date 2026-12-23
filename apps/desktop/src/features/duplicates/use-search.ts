import { useEffect, useRef, useState } from "react";
import type { DuplicateEvent, SearchProgress } from "@/bindings";
import { toCommandError, type UiError } from "@/lib/command-error";
import { cancelDuplicates, findDuplicates } from "./duplicates";

export type SearchState =
  | { status: "idle" }
  | { status: "running"; progress: SearchProgress | null }
  | { status: "failed"; error: UiError };

/** How a search ended. */
export type SearchEnd = Exclude<DuplicateEvent["type"], "progress">;

/**
 * Looks for duplicates when asked to, and stops when the caller is unmounted. `onFinished` reads the
 * result, and the search counts as running until that is done. `settle` carries out the change of
 * state at the end of a search, so that the caller can keep the focus.
 */
export function useSearch(
  scanId: number,
  onFinished: () => Promise<void>,
  settle: (end: SearchEnd, change: () => void) => void,
) {
  const [state, setState] = useState<SearchState>({ status: "idle" });
  const [cancelling, setCancelling] = useState(false);
  /** The search that runs. Events of any other are ignored. */
  const running = useRef<object>(null);

  useEffect(
    () => () => {
      if (!running.current) return;
      running.current = null;
      // Nothing is left to tell the user.
      void cancelDuplicates(scanId).catch(() => undefined);
    },
    [scanId],
  );

  function start(minBytes: number) {
    const search = {};
    running.current = search;
    setState({ status: "running", progress: null });
    setCancelling(false);

    function end(how: SearchEnd, next: SearchState) {
      running.current = null;
      settle(how, () => {
        setState(next);
      });
    }
    function failed(error: UiError) {
      end("failed", { status: "failed", error });
    }

    findDuplicates(scanId, minBytes, (event) => {
      if (running.current !== search) return;
      if (event.type === "progress") setState({ status: "running", progress: event });
      else if (event.type === "cancelled") end("cancelled", { status: "idle" });
      else if (event.type === "failed") failed(event.error);
      else {
        void onFinished().then(() => {
          if (running.current === search) end("finished", { status: "idle" });
        });
      }
    }).catch((error: unknown) => {
      if (running.current === search) failed(toCommandError(error));
    });
  }

  function cancel() {
    if (cancelling) return;
    setCancelling(true);
    // The search says when it has stopped. If the request fails, the button works again.
    void cancelDuplicates(scanId).catch(() => {
      setCancelling(false);
    });
  }

  return { state, cancelling, start, cancel };
}
