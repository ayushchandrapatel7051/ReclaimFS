import { Pin, Trash2 } from "lucide-react";
import { useId, useLayoutEffect, useRef, useState } from "react";
import { flushSync } from "react-dom";
import type { History, Snapshot, SnapshotId } from "@/bindings";
import { Notice } from "@/components/notice";
import { Button } from "@/components/ui/button";
import { toCommandError } from "@/lib/command-error";
import { formatSize } from "@/lib/format";
import { momentOf } from "./describe";
import { pinSnapshot, removeSnapshot } from "./history";

interface EarlierScansProps {
  scanId: number;
  history: History;
  onHistory: (history: History) => void;
}

/** Every scan that can be compared, newest first. This is also the chart in words. */
export function EarlierScans({ scanId, history, onHistory }: EarlierScansProps) {
  const { snapshots, current } = history;
  const [failed, setFailed] = useState<string | null>(null);
  const headingId = useId();
  const heading = useRef<HTMLHeadingElement>(null);
  const list = useRef<HTMLUListElement>(null);

  function change(answer: Promise<History>, what: string, then?: () => void) {
    setFailed(null);
    answer.then(
      (changed) => {
        flushSync(() => {
          onHistory(changed);
        });
        then?.();
      },
      (error: unknown) => {
        setFailed(`${what} The system reported: ${toCommandError(error).message}`);
      },
    );
  }

  /** The scan that takes the place of the removed one gets the focus, or else the heading. */
  function focusAt(index: number) {
    const rows = list.current?.children;
    const row = rows?.[Math.min(index, rows.length - 1)];
    const next = row?.querySelector<HTMLButtonElement>("[data-remove]");
    (next ?? heading.current)?.focus();
  }

  return (
    <section aria-labelledby={headingId} className="surface mt-4">
      <h2
        ref={heading}
        id={headingId}
        tabIndex={-1}
        className="section-title rounded-sm focus-visible:outline-2"
      >
        Earlier scans
      </h2>
      <p className="max-w-prose text-pretty text-muted-foreground">
        {snapshots.length === 0
          ? "No scan of this folder is saved."
          : "Scans are thinned out as they get older, except those that you keep."}
      </p>
      {failed !== null && (
        <Notice role="alert" className="mt-2">
          <p>{failed}</p>
        </Notice>
      )}
      {snapshots.length > 0 && (
        <ul ref={list} aria-labelledby={headingId} className="mt-1">
          {snapshots.map((snapshot, index) => (
            <Scan
              key={snapshot.id}
              snapshot={snapshot}
              isThis={snapshot.id === current}
              onKeep={() => {
                change(
                  pinSnapshot(scanId, snapshot.id, !snapshot.pinned),
                  "The scan could not be changed.",
                );
              }}
              onRemove={(id) => {
                change(removeSnapshot(scanId, id), "The scan could not be removed.", () => {
                  focusAt(index);
                });
              }}
            />
          ))}
        </ul>
      )}
    </section>
  );
}

function Scan({
  snapshot,
  isThis,
  onKeep,
  onRemove,
}: {
  snapshot: Snapshot;
  isThis: boolean;
  onKeep: () => void;
  onRemove: (id: SnapshotId) => void;
}) {
  const [asking, setAsking] = useState(false);
  const momentId = useId();
  const questionId = useId();
  const remove = useRef<HTMLButtonElement>(null);
  const cancel = useRef<HTMLButtonElement>(null);
  const answered = useRef(false);

  // The button that had the focus is replaced, so the focus moves along.
  useLayoutEffect(() => {
    if (asking) cancel.current?.focus();
    else if (answered.current) remove.current?.focus();
    answered.current = asking;
  }, [asking]);

  return (
    <li className="border-t py-1">
      <div className="flex flex-wrap items-center gap-x-4 gap-y-1">
        <p id={momentId} className="mr-auto tabular-nums">
          <span className="inline-block min-w-40">{momentOf(snapshot)}</span>{" "}
          <span className="inline-block min-w-24 font-semibold">
            {formatSize(snapshot.allocatedBytes, snapshot.unreadableCount === 0)}
          </span>
          {isThis && <span className="text-muted-foreground"> this scan</span>}
        </p>
        <div className="-ml-2.5 flex gap-1 sm:ml-0">
          <Button
            variant={snapshot.pinned ? "secondary" : "ghost"}
            size="sm"
            aria-pressed={snapshot.pinned}
            aria-describedby={momentId}
            onClick={onKeep}
          >
            {/* Filled when it is kept, so that the button does not change its width. */}
            <Pin aria-hidden className={snapshot.pinned ? "fill-current" : ""} />
            Keep this scan
          </Button>
          <Button
            ref={remove}
            data-remove
            variant="ghost"
            size="sm"
            aria-describedby={momentId}
            aria-expanded={asking}
            onClick={() => {
              setAsking(true);
            }}
          >
            <Trash2 aria-hidden />
            Remove
          </Button>
        </div>
      </div>
      {asking && (
        <div
          role="group"
          aria-labelledby={questionId}
          className="mt-1 mb-1 flex flex-wrap items-center gap-x-3 gap-y-1"
          onKeyDown={(event) => {
            if (event.key === "Escape") setAsking(false);
          }}
        >
          <p id={questionId} className="max-w-prose text-pretty">
            Remove the record of this scan? No file is deleted or changed.
          </p>
          <div className="flex gap-2">
            <Button
              variant="outline"
              size="sm"
              aria-describedby={`${questionId} ${momentId}`}
              onClick={() => {
                onRemove(snapshot.id);
              }}
            >
              Remove record
            </Button>
            <Button
              ref={cancel}
              variant="ghost"
              size="sm"
              aria-describedby={questionId}
              onClick={() => {
                setAsking(false);
              }}
            >
              Cancel
            </Button>
          </div>
        </div>
      )}
    </li>
  );
}
