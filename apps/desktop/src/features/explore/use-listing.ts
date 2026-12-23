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
  /** The row of every item that has been read or looked for. */
  positions: ReadonlyMap<NodeId, number>;
}

export function itemAt(listing: Listing, index: number): Item | undefined {
  return listing.pages.get(Math.floor(index / PAGE_SIZE))?.[index % PAGE_SIZE];
}

/** Rows that the user scrolls past quickly are not read: no new request starts while two run. */
const MAX_REQUESTS = 2;

/** The requests for the listing that is wanted now. Answers for an earlier one are dropped. */
interface Requests {
  key: string;
  listing: Listing | null;
  /** Pages that were read or are being read. */
  asked: Set<number>;
  running: number;
  /** The item whose row was asked for last. */
  sought: NodeId | null;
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
      into.asked.add(page);
      into.running += 1;
      const order = { key: sortKey, descending };
      getChildren(scanId, directory, order, since, page * PAGE_SIZE, PAGE_SIZE).then(
        (answer) => {
          into.running -= 1;
          if (requests.current !== into) return;
          const positions = new Map(into.listing?.positions);
          answer.items.forEach((item, row) => positions.set(item.id, page * PAGE_SIZE + row));
          into.listing = {
            key: into.key,
            since,
            directory: answer.directory,
            ancestors: answer.ancestors,
            total: answer.total,
            pages: new Map(into.listing?.pages).set(page, answer.items),
            positions,
          };
          setShown(into.listing);
        },
        (reason: unknown) => {
          into.running -= 1;
          into.asked.delete(page);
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
          if (requests.current !== into || !into.listing || row === null) return;
          const positions = new Map(into.listing.positions).set(child, row);
          into.listing = { ...into.listing, positions };
          setShown(into.listing);
        },
        (reason: unknown) => {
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
      requests.current = { key, listing: null, asked: new Set(), running: 0, sought: null };
    }
    if (error === null && !requests.current.asked.has(0)) read(requests.current, 0);
  }, [key, read, error]);

  /** Reads what is missing of the rows from `first` to `end`, and asks for the row of `child`. */
  const load = useCallback(
    (first: number, end: number, child: NodeId | null) => {
      const into = requests.current;
      if (into?.key !== key || !into.listing || error !== null) return;
      if (child !== null && child !== into.sought && !into.listing.positions.has(child)) {
        find(into, child);
      }
      for (let page = Math.floor(first / PAGE_SIZE); page * PAGE_SIZE < end; page += 1) {
        if (into.running >= MAX_REQUESTS) return;
        if (!into.asked.has(page)) read(into, page);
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
