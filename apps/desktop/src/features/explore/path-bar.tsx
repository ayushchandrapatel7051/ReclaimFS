import { ChevronRight } from "lucide-react";
import { useLayoutEffect, useRef } from "react";
import type { Crumb, NodeId } from "@/bindings";
import { Name } from "@/components/name";
import { lastPart } from "@/lib/format";

interface PathBarProps {
  /** The scanned folder first. Its name is the whole path, which the page shows elsewhere. */
  crumbs: Crumb[];
  /** The open folder, shown as text. The others are buttons. */
  current: NodeId;
  onOpen: (index: number) => void;
}

/**
 * The folders from the scanned one to the open one. A long path scrolls, starting at its end, and no
 * name takes more than a part of the width, so the open folder and the one above stay in view. There
 * is no scroll bar, because WebKitGTK would lay it over the names. The mouse wheel does its work.
 */
export function PathBar({ crumbs, current, onOpen }: PathBarProps) {
  const scroller = useRef<HTMLOListElement>(null);
  const last = crumbs.at(-1)?.id;
  useLayoutEffect(() => {
    const element = scroller.current;
    if (element) element.scrollLeft = element.scrollWidth;
  }, [last]);

  return (
    <nav aria-label="Folder path" className="@container min-w-0 flex-1">
      <ol
        ref={scroller}
        onWheel={(event) => {
          event.currentTarget.scrollLeft += event.deltaY;
        }}
        className="flex [scrollbar-width:none] items-center overflow-x-auto p-1"
      >
        {crumbs.map((crumb, index) => (
          <li key={crumb.id} className="flex shrink-0 items-center">
            {index > 0 && (
              <ChevronRight aria-hidden className="size-4 shrink-0 text-muted-foreground" />
            )}
            {crumb.id === current ? (
              <span
                aria-current="location"
                title={crumb.name}
                className="max-w-[55cqw] truncate px-2 py-1 font-semibold"
              >
                <Name text={lastPart(crumb.name)} />
              </span>
            ) : (
              <button
                type="button"
                title={crumb.name}
                onClick={() => {
                  onOpen(index);
                }}
                className="max-w-[35cqw] cursor-pointer truncate rounded-sm px-2 py-1 text-primary hover:bg-accent focus-visible:outline-2 focus-visible:-outline-offset-2"
              >
                <Name text={lastPart(crumb.name)} />
              </button>
            )}
          </li>
        ))}
      </ol>
    </nav>
  );
}
