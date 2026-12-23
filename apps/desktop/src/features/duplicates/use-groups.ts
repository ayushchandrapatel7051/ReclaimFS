import { useCallback, useEffect, useRef, useState } from "react";
import type { DuplicateGroup, DuplicateReport } from "@/bindings";
import { toCommandError, type UiError } from "@/lib/command-error";
import { listDuplicateGroups } from "./duplicates";

/** How many groups are asked for at a time. */
export const PAGE_SIZE = 100;

/** Identifies a group: no file is in two of them. */
export const groupKey = (group: DuplicateGroup) => group.files[0]?.id;

/**
 * The result of the last search that finished, with as many groups as the user has asked for. It is
 * read again whenever `active` becomes true, because the folders to keep can have changed.
 */
export function useGroups(scanId: number, active: boolean) {
  /** `undefined` until the first answer, `null` if there was no search yet. */
  const [report, setReport] = useState<DuplicateReport | null>();
  const [error, setError] = useState<UiError | null>(null);
  const [moreError, setMoreError] = useState<UiError | null>(null);
  const [loadingMore, setLoadingMore] = useState(false);
  const wanted = useRef(PAGE_SIZE);
  /** Answers to an older question are dropped. */
  const latest = useRef(0);

  const load = useCallback(async () => {
    const mine = ++latest.current;
    try {
      const pages = await Promise.all(
        Array.from({ length: Math.ceil(wanted.current / PAGE_SIZE) }, (_, page) =>
          listDuplicateGroups(scanId, page * PAGE_SIZE, PAGE_SIZE),
        ),
      );
      if (mine !== latest.current) return null;
      const [first = null] = pages;
      const all = first && { ...first, groups: pages.flatMap((page) => page?.groups ?? []) };
      setReport(all);
      setError(null);
      // A request for more that was still under way is not wanted any more.
      setLoadingMore(false);
      setMoreError(null);
      return all;
    } catch (reason) {
      if (mine !== latest.current) return null;
      setError(toCommandError(reason));
      setLoadingMore(false);
      return null;
    }
  }, [scanId]);

  useEffect(() => {
    if (active) void load();
  }, [active, load]);

  /** Reads the result of a new search, from the start. */
  const reload = useCallback(() => {
    wanted.current = PAGE_SIZE;
    return load();
  }, [load]);

  /** Adds the next groups to the report. */
  async function loadMore() {
    if (!report || loadingMore) return;
    const mine = ++latest.current;
    setLoadingMore(true);
    setMoreError(null);
    try {
      const next = await listDuplicateGroups(scanId, report.groups.length, PAGE_SIZE);
      if (mine !== latest.current || !next) return;
      const known = new Set(report.groups.map(groupKey));
      const added = next.groups.filter((group) => !known.has(groupKey(group)));
      const groups = [...report.groups, ...added];
      wanted.current = groups.length;
      setReport({ ...next, groups });
    } catch (reason) {
      if (mine === latest.current) setMoreError(toCommandError(reason));
    } finally {
      if (mine === latest.current) setLoadingMore(false);
    }
  }

  return { report, error, reload, loadMore, loadingMore, moreError };
}
