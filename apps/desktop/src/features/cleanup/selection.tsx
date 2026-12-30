import { createContext, useContext, useMemo, useState, type ReactNode } from "react";
import type { Choice } from "@/bindings";

/** What the user picked in a result, in any of its tabs. */
export interface Selection {
  readOnly: boolean;
  choices: readonly Choice[];
  has: (choice: Choice) => boolean;
  /** Picks these, or no longer. */
  set: (choices: readonly Choice[], picked: boolean) => void;
  clear: () => void;
}

const SelectionContext = createContext<Selection | null>(null);

const keyOf = ({ type, id }: Choice) => `${type} ${String(id)}`;

/** Holds the selection of one result. Give it the id of the scan as its key: ids of another mean nothing. */
export function SelectionProvider({
  children,
  readOnly = false,
}: {
  children: ReactNode;
  readOnly?: boolean;
}) {
  const [picked, setPicked] = useState<ReadonlyMap<string, Choice>>(new Map());
  const selection = useMemo<Selection>(
    () => ({
      readOnly,
      choices: [...picked.values()],
      has: (choice) => picked.has(keyOf(choice)),
      set: (choices, on) => {
        if (readOnly) return;
        setPicked((previous) => {
          // The same map if nothing changes, so that nothing is drawn again.
          if (choices.every((choice) => previous.has(keyOf(choice)) === on)) return previous;
          const next = new Map(previous);
          for (const choice of choices) {
            if (on) next.set(keyOf(choice), choice);
            else next.delete(keyOf(choice));
          }
          return next;
        });
      },
      clear: () => {
        setPicked(new Map());
      },
    }),
    [picked, readOnly],
  );
  return <SelectionContext value={selection}>{children}</SelectionContext>;
}

export function useSelection(): Selection {
  const selection = useContext(SelectionContext);
  if (!selection) throw new Error("useSelection needs a SelectionProvider around it");
  return selection;
}
