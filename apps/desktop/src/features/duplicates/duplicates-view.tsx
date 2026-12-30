import { cn } from "cn";
import { ChevronDown, Search } from "lucide-react";
import { useCallback, useLayoutEffect, useRef, useState, type Ref } from "react";
import { flushSync } from "react-dom";
import type { DuplicateReport } from "@/bindings";
import { Failure } from "@/components/failure";
import { Notice } from "@/components/notice";
import { Button } from "@/components/ui/button";
import { useSelection } from "@/features/cleanup/selection";
import type { Location } from "@/features/explore/location";
import { formatBytes, formatCount, formatQuantity } from "@/lib/format";
import { sizeChoice, summary } from "./describe";
import { Group } from "./duplicate-group";
import { Progress, stepName } from "./search-progress";
import { groupKey, useGroups } from "./use-groups";
import { useSearch } from "./use-search";

const KIB = 1024;
const MIB = 1024 * KIB;
const SMALLEST_SIZES = [100 * KIB, MIB, 10 * MIB, 100 * MIB];
const USUAL_SIZE = MIB;

export interface DuplicatesViewProps {
  scanId: number;
  /** Whether its tab is the one that is shown. */
  active: boolean;
  /** Whether the scan could read every folder. */
  complete: boolean;
  /** Shows a file in its folder. */
  onShow: (location: Location) => void;
}

/** The files of a scan that exist more than once. It looks for them only when asked to. */
export function DuplicatesView({ scanId, active, complete, onShow }: DuplicatesViewProps) {
  const { report, error, reload, loadMore, loadingMore, moreError } = useGroups(scanId, active);
  const [choice, setChoice] = useState<number | null>(null);
  const [ended, setEnded] = useState("");
  const selection = useSelection();
  const startButton = useRef<HTMLButtonElement>(null);
  const cancelButton = useRef<HTMLButtonElement>(null);
  const scroller = useRef<HTMLDivElement>(null);
  const scrolled = useRef(0);
  const list = useRef<HTMLUListElement>(null);
  const found = useRef<DuplicateReport | null>(null);
  const show = useRef(onShow);
  useLayoutEffect(() => {
    show.current = onShow;
  });
  // The same function for good, so that progress does not draw the groups again.
  const showFile = useCallback((to: Location) => {
    show.current(to);
  }, []);

  // Not every browser keeps the place of an element that was hidden.
  useLayoutEffect(() => {
    if (active && scroller.current) scroller.current.scrollTop = scrolled.current;
  }, [active]);

  const { state, cancelling, start, cancel } = useSearch(
    scanId,
    async () => {
      found.current = await reload();
    },
    (end, change) => {
      // The button that has the focus goes away with the search.
      const focused = document.activeElement === cancelButton.current;
      flushSync(() => {
        change();
        setEnded(endWords(end, found.current));
      });
      if (focused) startButton.current?.focus();
    },
  );

  const minBytes = choice ?? report?.minBytes ?? USUAL_SIZE;
  const running = state.status === "running";

  function search() {
    scrolled.current = 0;
    found.current = null;
    // A new result can leave out a selected file, and nothing is selected that is not shown.
    selection.set(
      selection.choices.filter(({ type }) => type === "copy"),
      false,
    );
    flushSync(() => {
      setEnded("");
      start(minBytes);
    });
    if (scroller.current) scroller.current.scrollTop = 0;
    cancelButton.current?.focus();
  }

  // The first of the new groups is where the button was, and takes the focus from it. After the last
  // of them, the button is gone.
  const awaited = useRef<{ index: number; button: Element | null }>(null);
  useLayoutEffect(() => {
    const next = awaited.current;
    const added = next && list.current?.children[next.index];
    if (!added) return;
    awaited.current = null;
    const focused = document.activeElement;
    if (focused !== next.button && focused !== document.body) return;
    added.querySelector("h2")?.focus({ preventScroll: true });
  }, [report]);

  function more() {
    if (!report) return;
    awaited.current = { index: report.groups.length, button: document.activeElement };
    void loadMore();
  }

  const status = (
    <p role="status" className="sr-only">
      {running ? stepName(state.progress) : ended}
    </p>
  );

  if (error && !running) {
    return (
      <>
        {status}
        <Failure
          error={error}
          what="The duplicates could not be listed."
          onRetry={() => void reload()}
          className=""
        />
      </>
    );
  }

  return (
    // WebKitGTK lays the scroll bar over the content, where it would take the clicks on the buttons.
    // So it goes into the margin of the page.
    <div
      ref={scroller}
      onScroll={(event) => {
        if (active) scrolled.current = event.currentTarget.scrollTop;
      }}
      className="relative -mr-4 min-h-0 flex-1 overflow-y-auto pr-5.5 text-sm sm:-mr-6 sm:pr-6"
    >
      {status}
      {report === undefined ? (
        <p className="text-muted-foreground">Looking up the last search…</p>
      ) : (
        <>
          <div className="surface">
            {report === null && (
              <div className="mb-4 max-w-prose space-y-2 text-base text-pretty">
                <p>
                  Find files with the same content under different names or in different folders.
                </p>
                <p className="text-sm text-muted-foreground">
                  The files have to be read for this, which can take minutes on a large disk.{" "}
                  {selection.readOnly
                    ? "Copies on different partitions are compared. Each disk search reads the files again."
                    : "What was read is remembered, so the next search is much faster."}
                </p>
                <p className="text-sm text-muted-foreground">Nothing is changed by looking.</p>
              </div>
            )}

            {running ? (
              <div className="max-w-xl">
                <Progress progress={state.progress} />
                <Button
                  ref={cancelButton}
                  variant="outline"
                  size="sm"
                  className="mt-2 aria-disabled:opacity-50"
                  aria-disabled={cancelling}
                  onClick={cancel}
                >
                  {cancelling ? "Cancelling…" : "Cancel"}
                </Button>
              </div>
            ) : (
              <Controls
                minBytes={minBytes}
                onChoose={setChoice}
                buttonRef={startButton}
                first={report === null}
                onSearch={search}
              />
            )}
          </div>
          {state.status === "failed" && (
            <Failure
              error={state.error}
              what="The search did not finish."
              onRetry={search}
              className="mt-4"
            />
          )}

          {report && (
            <>
              <Summary report={report} complete={complete} />
              {report.groups.length > 0 && (
                <ul
                  ref={list}
                  aria-label="Groups of files with the same content"
                  className="mt-4 space-y-4"
                >
                  {report.groups.map((group) => (
                    <Group key={groupKey(group)} group={group} onShow={showFile} />
                  ))}
                </ul>
              )}
              {report.groups.length < report.groupCount && (
                <div className="border-t pt-3">
                  <p className="text-muted-foreground">
                    {formatCount(report.groups.length)} of {formatCount(report.groupCount)} groups
                    are listed.
                  </p>
                  <Button
                    variant="outline"
                    size="sm"
                    className="mt-2 mb-1 aria-disabled:opacity-50"
                    aria-disabled={loadingMore}
                    onClick={more}
                  >
                    Show more groups
                  </Button>
                  {moreError && (
                    <Failure
                      error={moreError}
                      what="More groups could not be listed."
                      onRetry={more}
                      className="mt-2"
                    />
                  )}
                </div>
              )}
            </>
          )}
        </>
      )}
    </div>
  );
}

function endWords(end: "finished" | "cancelled" | "failed", found: DuplicateReport | null) {
  if (end === "cancelled") return "Search cancelled.";
  // A failure appears as an alert.
  if (end === "failed" || !found) return "";
  const { found: sentence, amount, after } = summary(found);
  return `Search finished. ${sentence} ${amount ?? ""}${after}`;
}

interface ControlsProps {
  minBytes: number;
  onChoose: (minBytes: number) => void;
  buttonRef: Ref<HTMLButtonElement>;
  /** Whether there is no result yet. */
  first: boolean;
  onSearch: () => void;
}

function Controls({ minBytes, onChoose, buttonRef, first, onSearch }: ControlsProps) {
  return (
    <div className="flex flex-wrap items-center gap-x-4 gap-y-2">
      <label className="flex items-center gap-2">
        <span className="text-muted-foreground">Smallest size</span>
        {/* The look of WebKitGTK ignores the colours of the page. */}
        <span className="relative">
          <select
            value={minBytes}
            onChange={(event) => {
              onChoose(Number(event.target.value));
            }}
            className="h-8 appearance-none rounded-md border border-input bg-popover pr-8 pl-2.5 text-popover-foreground focus-visible:outline-2"
          >
            {SMALLEST_SIZES.map((bytes) => (
              <option key={bytes} value={bytes}>
                {sizeChoice(bytes)}
              </option>
            ))}
          </select>
          <ChevronDown
            aria-hidden
            className="pointer-events-none absolute top-2 right-2 size-4 text-muted-foreground"
          />
        </span>
      </label>
      <Button ref={buttonRef} variant={first ? "default" : "outline"} size="sm" onClick={onSearch}>
        {first && <Search aria-hidden />}
        {first ? "Look for duplicates" : "Search again"}
      </Button>
    </div>
  );
}

/** What was found, and what was not looked at. */
function Summary({ report, complete }: { report: DuplicateReport; complete: boolean }) {
  const { readOnly } = useSelection();
  const { found, amount, after } = summary(report);
  const { leftOutBytes, unreadableCount, changedCount, storeProblem, minBytes } = report;

  return (
    <>
      <p className="mt-4 max-w-prose text-base text-pretty">
        {found}{" "}
        <span className={cn("block", amount === null && "font-semibold")}>
          {amount !== null && (
            <span className="text-2xl font-bold tracking-tight tabular-nums">{amount}</span>
          )}
          {after}
        </span>
      </p>
      <div className="mt-2 max-w-prose space-y-1 text-pretty text-muted-foreground">
        {report.groupCount > 0 && (
          <p>
            {readOnly
              ? "Scan a volume separately for cleanup."
              : "Select the files that can go. Nothing happens before you have seen a preview."}{" "}
            Files smaller than {sizeChoice(minBytes)} were not compared.
          </p>
        )}
        {leftOutBytes > 0 && (
          <p>
            {formatBytes(leftOutBytes)} in folders of programs was left out, because a program
            relies on every one of its files.
          </p>
        )}
        {!complete && <p>Some folders could not be read. Copies in them are not listed.</p>}
        {unreadableCount > 0 && (
          <p>
            {formatQuantity(unreadableCount, "file")} could not be read. Copies of{" "}
            {unreadableCount === 1 ? "it" : "them"} can be missing here.
          </p>
        )}
        {changedCount > 0 && (
          <p>
            {formatQuantity(changedCount, "file")} changed since the scan and{" "}
            {changedCount === 1 ? "was" : "were"} not compared. Scan again to include{" "}
            {changedCount === 1 ? "it" : "them"}.
          </p>
        )}
      </div>
      {storeProblem !== null && (
        <Notice className="mt-2">
          What was read could not be remembered, so the next search reads the same files again. The
          system reported: {storeProblem}
        </Notice>
      )}
    </>
  );
}
