import { useRef, useState } from "react";
import type { ScanRoot } from "@/bindings";
import { toCommandError } from "@/lib/command-error";
import { pickRoot } from "./scan";

/** Lets the user choose a folder. Closing the dialog does nothing. */
export function usePickRoot(onPick: (root: ScanRoot) => void) {
  const [error, setError] = useState<string | null>(null);
  const open = useRef(false);

  function pick() {
    if (open.current) return;
    open.current = true;
    setError(null);
    pickRoot()
      .then(
        (root) => {
          if (root) onPick(root);
        },
        (reason: unknown) => {
          setError(toCommandError(reason).message);
        },
      )
      .finally(() => {
        open.current = false;
      });
  }

  return { pick, error };
}
