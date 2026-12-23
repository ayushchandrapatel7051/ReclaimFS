import { useEffect, useRef, useState, type ReactNode } from "react";
import type { CleanedItem } from "@/bindings";
import { Name } from "@/components/name";
import { Button } from "@/components/ui/button";
import { formatCount } from "@/lib/format";
import { placeWords, sizeAndDate } from "./history-words";

/** How many items are added at a time, so that a long list stays quick. */
export const PART = 100;

interface PartsProps {
  label: string;
  items: CleanedItem[];
  children: (item: CleanedItem) => ReactNode;
}

/** A list that shows its items in parts. */
export function Parts({ label, items, children }: PartsProps) {
  const [limit, setLimit] = useState(PART);
  const list = useRef<HTMLUListElement>(null);
  const added = useRef<number>(null);
  // The button can be gone after the last part, so the focus goes to the first of the new items.
  useEffect(() => {
    if (added.current === null) return;
    const first = list.current?.children[added.current];
    if (first instanceof HTMLElement) first.focus();
    added.current = null;
  }, [limit]);
  const rest = items.length - limit;

  return (
    <>
      <ul ref={list} aria-label={label}>
        {items.slice(0, limit).map((item) => (
          // The margin keeps a focused item clear of the bar at the bottom.
          <li key={item.item} tabIndex={-1} className="flex scroll-mb-32 gap-3 border-t py-3">
            {children(item)}
          </li>
        ))}
      </ul>
      {rest > 0 && (
        <div className="border-t py-3">
          <p className="text-muted-foreground">
            {formatCount(limit)} of {formatCount(items.length)} are listed.
          </p>
          <Button
            variant="outline"
            size="sm"
            className="mt-2"
            onClick={() => {
              added.current = limit;
              setLimit(limit + PART);
            }}
          >
            Show {formatCount(Math.min(rest, PART))} more
          </Button>
        </div>
      )}
    </>
  );
}

/** What it was, where it was, how large, when, and where it is now. */
export function ItemText({ item, pathId }: { item: CleanedItem; pathId?: string }) {
  return (
    <div className="min-w-0 flex-1 wrap-anywhere">
      <p className="font-semibold">{item.what}</p>
      <p id={pathId} className="text-muted-foreground">
        <Name text={item.path} />
      </p>
      <p className="text-muted-foreground tabular-nums">{sizeAndDate(item)}</p>
      <p>{placeWords(item)}</p>
    </div>
  );
}
