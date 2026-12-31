import { ArrowUpRight, ArrowDown, ArrowUp, ChevronRight, Link2 } from "lucide-react";
import {
  useCallback,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  type KeyboardEvent,
  type Ref,
} from "react";
import type { Change, Item, Sort, SortKey } from "@/bindings";
import { Name } from "@/components/name";
import { formatBytes, formatCount, formatDate, formatShare } from "@/lib/format";
import { changeNote, changeText } from "./change";
import { EntryIcon, reasonWithoutSize } from "./entry";
import type { Location } from "./location";
import { itemAt, type Listing, type useListing } from "./use-listing";
import {
  offsetToShow,
  ROW_HEIGHT,
  rowsInView,
  rowsPerPage,
  scrollHeight,
  toOffset,
  toScrollTop,
  type Frame,
} from "./virtual";

/** Used where nothing has a height yet, as in a test without layout. */
const ASSUMED_HEIGHT = 600;

/** The narrow list has name, size and the button to open. Files and date join as it widens. */
// WebKitGTK lays the scroll bar over the right 21 pixels of the list, and it takes the clicks there.
const PLAIN = {
  row:
    "grid grid-cols-[minmax(0,1fr)_9rem_1.5rem] items-center gap-x-3 pr-5.5 pl-3 " +
    "@[30rem]:grid-cols-[minmax(0,1fr)_9rem_4.5rem_1.5rem] " +
    "@[35rem]:grid-cols-[minmax(0,1fr)_9rem_4.5rem_6.5rem_1.5rem]",
  files: "hidden text-right tabular-nums @[30rem]:block",
  filesHeader: "hidden justify-end @[30rem]:flex",
  modified: "hidden text-right tabular-nums @[35rem]:block",
  modifiedHeader: "hidden justify-end @[35rem]:flex",
  share: "w-10 shrink-0 text-right text-muted-foreground",
  reason: "@[30rem]:col-span-2 @[35rem]:col-span-3",
};

/**
 * While comparing, the change matters more than files and date, which join later. The narrowest list
 * also leaves out the share, so that names stay readable.
 */
const COMPARING: typeof PLAIN = {
  row:
    "grid grid-cols-[minmax(0,1fr)_4.75rem_5.75rem_1.5rem] items-center gap-x-2 pr-5.5 pl-3 " +
    "@[26rem]:grid-cols-[minmax(0,1fr)_8rem_6.5rem_1.5rem] @[26rem]:gap-x-3 " +
    "@[34rem]:grid-cols-[minmax(0,1fr)_8.5rem_6.5rem_4.5rem_1.5rem] " +
    "@[41rem]:grid-cols-[minmax(0,1fr)_9rem_6.5rem_4.5rem_6.5rem_1.5rem]",
  files: "hidden text-right tabular-nums @[34rem]:block",
  filesHeader: "hidden justify-end @[34rem]:flex",
  modified: "hidden text-right tabular-nums @[41rem]:block",
  modifiedHeader: "hidden justify-end @[41rem]:flex",
  share: "hidden w-10 shrink-0 text-right text-muted-foreground @[26rem]:block",
  reason: "col-span-2 @[34rem]:col-span-3 @[41rem]:col-span-4",
};

/** `moment` is when the earlier scan was made, `null` without one. */
function headers(moment: string | null): { key: SortKey; label: string; className: string }[] {
  const columns = moment === null ? PLAIN : COMPARING;
  const change = { key: "change", label: "Change", className: "flex justify-end" } as const;
  return [
    { key: "name", label: "Name", className: "min-w-0" },
    { key: "size", label: "Size", className: "flex justify-end" },
    ...(moment === null ? [] : [change]),
    { key: "files", label: "Files", className: columns.filesHeader },
    // Next to "Change", the word "Changed" would be taken for the same thing.
    {
      key: "modified",
      label: moment === null ? "Changed" : "Modified",
      className: columns.modifiedHeader,
    },
  ];
}

export type MountLinks = ReadonlyMap<number, { label: string; open: () => void }>;

interface FolderListProps {
  mounts?: MountLinks | undefined;
  listing: Listing;
  palette: ReadonlyMap<number, number>;
  /** Whether `listing` is the folder that is open. If not, it is about to be replaced. */
  current: boolean;
  /** Whether the next one is on its way. */
  busy: boolean;
  /** When the scan was made that `listing` is compared with. `null` if it is not compared. */
  comparedWith: string | null;
  sort: Sort;
  onSort: (sort: Sort) => void;
  load: ReturnType<typeof useListing>["load"];
  location: Location;
  onNavigate: (location: Location) => void;
  onUp?: (() => void) | undefined;
}

export function FolderList(props: FolderListProps) {
  const { listing, current, busy, sort, onSort, load, location, onNavigate, onUp } = props;
  const { comparedWith } = props;
  const columns = comparedWith === null ? PLAIN : COMPARING;
  const { total, directory, positions } = listing;
  const grid = useRef<HTMLDivElement>(null);
  const activeRow = useRef<HTMLDivElement>(null);

  const [height, setHeight] = useState(0);
  const frame: Frame = {
    total,
    viewport: Math.max(ROW_HEIGHT, (height || ASSUMED_HEIGHT) - ROW_HEIGHT),
  };
  // Belongs to one listing, so that another one starts at its top.
  const [scroll, setScroll] = useState({ key: listing.key, top: 0, offset: 0 });
  if (scroll.key !== listing.key) setScroll({ key: listing.key, top: 0, offset: 0 });
  const { top, offset } = scroll;

  /** The row that a key moved to before it was read. */
  const [pending, setPending] = useState<number | null>(null);
  /** The highlighted item, to be scrolled to once its row is known. */
  const [target, setTarget] = useState(location.selected);
  const [seen, setSeen] = useState(location);
  if (seen !== location) {
    setSeen(location);
    setTarget(location.selected);
    setPending(null);
  }

  const selected = location.selected?.child;
  const found = selected === undefined ? undefined : positions.get(selected);
  const active = Math.max(0, Math.min(pending ?? found ?? 0, total - 1));
  const [focused, setFocused] = useState(0);
  const { first, end } = rowsInView(offset, frame);

  useEffect(() => {
    if (current) load(first, end, target?.child ?? null, active, focused);
  });

  useLayoutEffect(() => {
    const element = grid.current;
    if (!element) return;
    const measure = () => {
      setHeight(element.clientHeight);
    };
    measure();
    // Missing where there is no layout.
    if (typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(measure);
    observer.observe(element);
    return () => {
      observer.disconnect();
    };
  }, []);

  const scrollTo = useCallback((next: number, within: Frame, key: string) => {
    const element = grid.current;
    if (!element) return;
    element.scrollTop = toScrollTop(next, within);
    setScroll({ key, top: element.scrollTop, offset: next });
  }, []);

  useLayoutEffect(() => {
    if (grid.current) grid.current.scrollTop = 0;
  }, [listing.key]);

  // Once for each highlighted item, so that reading more rows does not pull the list back to it.
  const shownTarget = useRef<object>(null);
  useLayoutEffect(() => {
    if (!current || !target || shownTarget.current === target) return;
    const row = positions.get(target.child);
    if (row === undefined) return;
    shownTarget.current = target;
    scrollTo(offsetToShow(row, offset, frame), frame, listing.key);
  });

  // A key that moved past the rows that were read highlights its row once it is there.
  useEffect(() => {
    const item = pending === null || !current ? undefined : itemAt(listing, pending);
    if (item && item.id !== selected) highlight(item);
  });

  /** Set when the list has to take the focus again after its rows were replaced. */
  const takeFocus = useRef(false);
  useLayoutEffect(() => {
    const element = grid.current;
    if (!current || !element) return;
    const row = activeRow.current ?? element;
    const inRows = element.contains(document.activeElement) && isRow(document.activeElement);
    if (takeFocus.current || (inRows && document.activeElement !== row)) {
      row.focus({ preventScroll: true });
      takeFocus.current = false;
    }
  });

  function highlight(item: Item) {
    onNavigate({ directory: directory.id, selected: { id: item.id, child: item.id } });
  }

  function open(item: Item) {
    if (item.mountId != null) {
      props.mounts?.get(item.mountId)?.open();
      return;
    }
    if (!canOpen(item)) return;
    takeFocus.current = true;
    onNavigate({ directory: item.id, selected: null });
  }

  function moveTo(index: number) {
    const row = Math.max(0, Math.min(index, total - 1));
    scrollTo(offsetToShow(row, offset, frame), frame, listing.key);
    takeFocus.current = true;
    const item = itemAt(listing, row);
    setPending(item ? null : row);
    setTarget(null);
    if (item) highlight(item);
  }

  function onKeyDown(event: KeyboardEvent) {
    // The buttons in the header and in the rows keep their own keys.
    const at = event.target;
    if ((at !== grid.current && !isRow(at)) || event.altKey || event.ctrlKey || event.metaKey) {
      return;
    }
    const step = rowsPerPage(frame.viewport);
    const moves: Partial<Record<string, number>> = {
      ArrowUp: active - 1,
      ArrowDown: active + 1,
      PageUp: active - step,
      PageDown: active + step,
      Home: 0,
      End: total - 1,
    };
    const to = moves[event.key];
    if (to === undefined && event.key !== "Enter" && event.key !== "Backspace") return;
    event.preventDefault();
    if (!current) return;
    if (to !== undefined) {
      if (total > 0) moveTo(to);
    } else if (event.key === "Enter") {
      const item = itemAt(listing, active);
      if (item) open(item);
    } else if (onUp) {
      takeFocus.current = true;
      onUp();
    }
  }

  function sortBy(key: SortKey) {
    setTarget(null);
    setPending(null);
    onSort({ key, descending: key === sort.key ? !sort.descending : key !== "name" });
  }

  const rows = new Set<number>();
  for (let index = first; index < end; index += 1) rows.add(index);
  // The tab stop and the focused row stay in the document when they are scrolled out of view.
  for (const index of [active, focused]) if (index < total) rows.add(index);

  return (
    <div className="@container flex min-h-0 flex-1 flex-col">
      <div
        ref={grid}
        role="grid"
        aria-label={`Contents of ${directory.name}`}
        aria-rowcount={total + 1}
        aria-busy={busy}
        tabIndex={total === 0 ? 0 : -1}
        onKeyDown={onKeyDown}
        onScroll={(event) => {
          const next = event.currentTarget.scrollTop;
          // A position that was set here is more precise than the one read back from the scroll bar.
          if (Math.abs(next - top) < 1) return;
          setScroll({ key: listing.key, top: next, offset: toOffset(next, frame) });
        }}
        className={`relative min-h-0 overflow-x-hidden overflow-y-auto text-sm transition-opacity delay-150 focus-visible:outline-2 focus-visible:-outline-offset-2 aria-busy:opacity-60 ${total === 0 ? "flex-none" : "flex-1"}`}
      >
        <div role="rowgroup" className="sticky top-0 z-10 border-b bg-popover">
          <div role="row" aria-rowindex={1} className={`${columns.row} h-9`}>
            {headers(comparedWith).map(({ key, label, className }) => (
              <div
                key={key}
                role="columnheader"
                aria-sort={key !== sort.key ? "none" : sort.descending ? "descending" : "ascending"}
                className={className}
              >
                <button
                  type="button"
                  onClick={() => {
                    sortBy(key);
                  }}
                  className="-mx-1 flex cursor-pointer items-center gap-1 rounded-sm px-1 text-muted-foreground hover:text-foreground focus-visible:outline-2 in-aria-[sort=ascending]:font-semibold in-aria-[sort=ascending]:text-foreground in-aria-[sort=descending]:font-semibold in-aria-[sort=descending]:text-foreground"
                >
                  {label}
                  {key === sort.key &&
                    (sort.descending ? (
                      <ArrowDown aria-hidden className="size-3.5" />
                    ) : (
                      <ArrowUp aria-hidden className="size-3.5" />
                    ))}
                </button>
              </div>
            ))}
            <div role="columnheader">
              <span className="sr-only">Open</span>
            </div>
          </div>
        </div>
        <div role="rowgroup" className="relative" style={{ height: scrollHeight(total) }}>
          {[...rows]
            .sort((a, b) => a - b)
            .map((index) => {
              const item = itemAt(listing, index);
              return (
                <Row
                  key={index}
                  rowRef={index === active ? activeRow : undefined}
                  item={item}
                  mountLabel={
                    item?.mountId != null ? props.mounts?.get(item.mountId)?.label : undefined
                  }
                  hue={item && props.palette.get(item.id)}
                  index={index}
                  top={top - offset + index * ROW_HEIGHT}
                  whole={directory.allocatedBytes}
                  comparedWith={comparedWith}
                  tabStop={index === active}
                  selected={item !== undefined && item.id === selected}
                  onFocus={() => {
                    setFocused(index);
                  }}
                  onHighlight={() => {
                    if (current && item) highlight(item);
                  }}
                  onOpen={() => {
                    if (current && item) open(item);
                  }}
                />
              );
            })}
        </div>
      </div>
      {current && total === 0 && (
        <p className="px-3 py-3">
          {directory.complete ? "This folder is empty." : "Nothing in this folder could be listed."}
        </p>
      )}
    </div>
  );
}

function isRow(element: EventTarget | null): boolean {
  return element instanceof Element && element.closest("[data-row]") !== null;
}

/** A mount point or an excluded folder has nothing in it that was measured. */
function canOpen(item: Item): boolean {
  return item.kind === "directory" && item.boundary === null;
}

interface RowProps {
  mountLabel: string | undefined;
  hue: number | undefined;
  rowRef: Ref<HTMLDivElement> | undefined;
  /** Missing while its page is read. */
  item: Item | undefined;
  index: number;
  top: number;
  /** The size of the open folder. */
  whole: number;
  comparedWith: string | null;
  tabStop: boolean;
  selected: boolean;
  onFocus: () => void;
  onHighlight: () => void;
  onOpen: () => void;
}

function Row(props: RowProps) {
  const { rowRef, item, index, top, whole, comparedWith, tabStop, selected } = props;
  const columns = comparedWith === null ? PLAIN : COMPARING;
  return (
    <div
      ref={rowRef}
      data-row
      role="row"
      aria-rowindex={index + 2}
      aria-selected={selected}
      tabIndex={tabStop ? 0 : -1}
      onFocus={props.onFocus}
      onClick={(event) => {
        event.currentTarget.focus({ preventScroll: true });
        props.onHighlight();
      }}
      onDoubleClick={props.onOpen}
      style={{ top }}
      className={`${columns.row} absolute inset-x-0 h-9 cursor-default select-none hover:bg-muted focus-visible:outline-2 focus-visible:-outline-offset-2 aria-selected:bg-primary/15 aria-selected:shadow-[inset_3px_0_0_var(--primary)] forced-colors:aria-selected:bg-[Highlight] forced-colors:aria-selected:text-[HighlightText] forced-colors:aria-selected:forced-color-adjust-none`}
    >
      {item ? (
        <Cells
          hue={props.hue}
          item={item}
          mountLabel={props.mountLabel}
          whole={whole}
          comparedWith={comparedWith}
          onOpen={props.onOpen}
        />
      ) : (
        <div role="gridcell" className="col-span-full">
          <span className="sr-only">Loading</span>
          <span aria-hidden className="block h-2 w-2/5 rounded-full bg-muted" />
        </div>
      )}
    </div>
  );
}

interface CellsProps {
  mountLabel: string | undefined;
  hue: number | undefined;
  item: Item;
  whole: number;
  comparedWith: string | null;
  onOpen: () => void;
}

function Cells({ hue, item, whole, comparedWith, onOpen, mountLabel }: CellsProps) {
  const columns = comparedWith === null ? PLAIN : COMPARING;
  const reason = reasonWithoutSize(item);
  const color =
    hue !== undefined && comparedWith === null ? `var(--chart-${String(hue + 1)})` : undefined;
  const atLeast = !item.complete && (
    <>
      <span aria-hidden>≥ </span>
      <span className="sr-only">at least </span>
    </>
  );

  return (
    <>
      <div role="gridcell" className="flex min-w-0 items-center gap-2">
        <EntryIcon kind={item.kind} color={color} />
        <span title={item.name} className="truncate font-semibold">
          <Name text={item.name} />
        </span>
        {item.hardLinked && !item.countedElsewhere && (
          <span
            title="This file has more than one name. Its space is free only when all are removed."
            className="shrink-0 text-xs text-muted-foreground"
          >
            {/* The words would leave too little of the name in a narrow list. */}
            <Link2 aria-hidden className="size-3.5 @[26rem]:hidden" />
            <span className="sr-only @[26rem]:not-sr-only">hard link</span>
          </span>
        )}
      </div>
      {reason === null ? (
        <>
          <div role="gridcell" className="tabular-nums">
            <div className="flex items-baseline justify-end gap-2">
              <span className="whitespace-nowrap">
                {atLeast}
                {formatBytes(item.allocatedBytes)}
              </span>
              <span className={columns.share}>{formatShare(item.allocatedBytes, whole)}</span>
            </div>
            <div
              aria-hidden
              className="mt-0.5 h-1 overflow-hidden rounded-full bg-foreground/10 forced-colors:border"
            >
              <div
                style={{
                  backgroundColor: color,
                  width: `${String(whole > 0 ? (item.allocatedBytes / whole) * 100 : 0)}%`,
                }}
                className="h-full rounded-full bg-used forced-color-adjust-none"
              />
            </div>
          </div>
          {comparedWith !== null && <ChangeCell change={item.change} moment={comparedWith} />}
          <div role="gridcell" className={columns.files}>
            {item.kind === "directory" && (
              <>
                {atLeast}
                {formatCount(item.fileCount)}
              </>
            )}
          </div>
          <div role="gridcell" className={`${columns.modified} text-muted-foreground`}>
            {formatDate(item.modified)}
          </div>
        </>
      ) : mountLabel ? (
        <div role="gridcell" className={`flex justify-end ${columns.reason}`}>
          <button
            type="button"
            tabIndex={-1}
            className="flex min-w-0 items-center gap-1 text-xs font-semibold text-primary hover:underline"
            title={reason}
            aria-label={`${mountLabel} ${item.name}`}
            onClick={(event) => {
              event.stopPropagation();
              onOpen();
            }}
            onDoubleClick={(event) => {
              event.stopPropagation();
            }}
          >
            <span className="truncate">{mountLabel}</span>
            <ArrowUpRight className="size-4 shrink-0" aria-hidden />
          </button>
        </div>
      ) : (
        // The reason takes the place of all the figures.
        <div
          role="gridcell"
          title={reason}
          className={`line-clamp-2 text-right text-xs/4 wrap-anywhere text-muted-foreground ${columns.reason}`}
        >
          {reason}
        </div>
      )}
      <div role="gridcell">
        {canOpen(item) && (
          <button
            type="button"
            tabIndex={-1}
            aria-label={`Open ${item.name}`}
            title="Open folder"
            onClick={(event) => {
              event.stopPropagation();
              onOpen();
            }}
            onDoubleClick={(event) => {
              event.stopPropagation();
            }}
            className="flex size-6 cursor-pointer items-center justify-center rounded-md text-muted-foreground hover:bg-primary/15 hover:text-foreground"
          >
            <ChevronRight aria-hidden className="size-4" />
          </button>
        )}
      </div>
    </>
  );
}

/** A sign tells growth from loss, so that it does not take colour to see it. */
function ChangeCell({ change, moment }: { change: Change | null; moment: string }) {
  const text = changeText(change);
  const note = changeNote(change, moment);
  const about = change?.type === "known" && !change.exact;
  const quiet = text === null || (change?.type === "known" && change.bytes === 0);
  return (
    <div
      role="gridcell"
      title={note}
      className={`text-right whitespace-nowrap tabular-nums ${quiet ? "text-muted-foreground" : ""}`}
    >
      {about && (
        <>
          <span aria-hidden>≈ </span>
          <span className="sr-only">about </span>
        </>
      )}
      {text ?? (
        <>
          <span aria-hidden>—</span>
          <span className="sr-only">{note.toLowerCase()}</span>
        </>
      )}
      {/* A title is not read out. */}
      {(about || change?.type === "new") && <span className="sr-only">. {note}</span>}
    </div>
  );
}
