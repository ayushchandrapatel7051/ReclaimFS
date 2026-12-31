import { useCallback, useEffect, useRef, useState } from "react";
import type { Crumb, Item, NodeId, SnapshotId, Sort } from "@/bindings";
import { toCommandError, type UiError } from "@/lib/command-error";
import { findChild, getChildren } from "./directory";
import { PAGE_SIZE } from "./virtual";

/** What has been read of one folder in one order. */
export interface Listing {
  /** Tells the folder and the order. */
  key: string;
  /** The snapshot that the items are compared with. It is that of this listing, not the wanted one. */
  since: SnapshotId | null;
  directory: Item;
  ancestors: Crumb[];
  total: number;
  /** By page number, each `PAGE_SIZE` rows long except the last. */
  pages: ReadonlyMap<number, Item[]>;
  /** Rows in the cached pages, plus the last item looked up on the map. */
  positions: ReadonlyMap<NodeId, number>;
}

export function itemAt(listing: Listing, index: number): Item | undefined {
  return listing.pages.get(Math.floor(index / PAGE_SIZE))?.[index % PAGE_SIZE];
}

/** Rows that the user scrolls past quickly are not read: no new request starts while two run. */
const MAX_REQUESTS = 2;
/** Keep a few pages for scrolling back. Visible and keyboard rows always stay. */
const KEPT_PAGES = 6;

/** The requests for the listing that is wanted now. Answers for an earlier one are dropped. */
interface Requests {
  key: string;
  listing: Listing | null;
  pending: Set<number>;
  /** Pages in use now, even if an older request finishes out of order. */
  visible: Set<number>;
  /** The item whose row was asked for last. */
  sought: NodeId | null;
}

function rows(pages: ReadonlyMap<number, Item[]>) {
  const positions = new Map<NodeId, number>();
  for (const [page, items] of pages) {
    items.forEach((item, row) => positions.set(item.id, page * PAGE_SIZE + row));
  }
  return positions;
}

/** Reads a folder page by page, as its rows are asked for. */
export function useListing(
  scanId: number,
  directory: NodeId,
  sort: Sort,
  since: SnapshotId | null,
) {
  const key = [scanId, directory, sort.key, sort.descending, since].join(" ");
  const [shown, setShown] = useState<Listing | null>(null);
  const [failure, setFailure] = useState<{ key: string; error: UiError } | null>(null);
  const requests = useRef<Requests>(null);
  const { key: sortKey, descending } = sort;
  const error = failure?.key === key ? failure.error : null;

  const read = useCallback(
    (into: Requests, page: number) => {
      into.pending.add(page);
      const order = { key: sortKey, descending };
      getChildren(scanId, directory, order, since, page * PAGE_SIZE, PAGE_SIZE).then(
        (answer) => {
          into.pending.delete(page);
          if (requests.current !== into) return;
          const pages = new Map(into.listing?.pages).set(page, answer.items);
          for (const old of pages.keys()) {
            if (pages.size <= KEPT_PAGES) break;
            if (!into.visible.has(old)) pages.delete(old);
          }
          const positions = rows(pages);
          if (into.sought !== null) {
            const row = into.listing?.positions.get(into.sought);
            if (row !== undefined) positions.set(into.sought, row);
          }
          into.listing = {
            key: into.key,
            since,
            directory: answer.directory,
            ancestors: answer.ancestors,
            total: answer.total,
            pages,
            positions,
          };
          setShown(into.listing);
        },
        (reason: unknown) => {
          into.pending.delete(page);
          if (requests.current === into) {
            setFailure({ key: into.key, error: toCommandError(reason) });
          }
        },
      );
    },
    [scanId, directory, sortKey, descending, since],
  );

  const find = useCallback(
    (into: Requests, child: NodeId) => {
      into.sought = child;
      findChild(scanId, directory, { key: sortKey, descending }, since, child).then(
        (row) => {
          if (requests.current !== into || into.sought !== child || !into.listing || row === null)
            return;
          const positions = rows(into.listing.pages).set(child, row);
          into.listing = { ...into.listing, positions };
          setShown(into.listing);
        },
        (reason: unknown) => {
          if (into.sought !== child) return;
          into.sought = null;
          if (requests.current === into) {
            setFailure({ key: into.key, error: toCommandError(reason) });
          }
        },
      );
    },
    [scanId, directory, sortKey, descending, since],
  );

  // The first page tells how long the folder is.
  useEffect(() => {
    if (requests.current?.key !== key) {
      requests.current = {
        key,
        listing: null,
        pending: new Set(),
        visible: new Set(),
        sought: null,
      };
    }
    if (error === null && !requests.current.listing && !requests.current.pending.has(0)) {
      read(requests.current, 0);
    }
  }, [key, read, error]);

  /** Reads what is missing of the rows from `first` to `end`, and asks for the row of `child`. */
  const load = useCallback(
    (first: number, end: number, child: NodeId | null, active: number, focused: number) => {
      const into = requests.current;
      if (into?.key !== key || !into.listing || error !== null) return;
      if (child !== null && child !== into.sought && !into.listing.positions.has(child)) {
        find(into, child);
      }
      into.visible = new Set([Math.floor(active / PAGE_SIZE), Math.floor(focused / PAGE_SIZE)]);
      for (let page = Math.floor(first / PAGE_SIZE); page * PAGE_SIZE < end; page += 1) {
        into.visible.add(page);
        if (
          into.pending.size < MAX_REQUESTS &&
          !into.pending.has(page) &&
          !into.listing.pages.has(page)
        ) {
          read(into, page);
        }
      }
    },
    [key, read, find, error],
  );

  const retry = useCallback(() => {
    setFailure(null);
  }, []);

  return {
    /** The last folder that was read. It stays while the next one loads. */
    listing: shown,
    /** Whether `listing` is the folder and order that are wanted now. */
    current: shown?.key === key,
    error,
    load,
    retry,
  };
}
