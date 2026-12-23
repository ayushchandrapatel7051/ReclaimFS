import { useCallback, useId } from "react";
import type { ComparisonReport, Growth as Entry, History, Snapshot, SnapshotId } from "@/bindings";
import { PathLine } from "@/components/path-line";
import { Button } from "@/components/ui/button";
import { momentOf, previousOf } from "@/features/history/describe";
import { compareSnapshots } from "@/features/history/history";
import { useHistory } from "@/features/history/use-history";
import { formatBytes, formatDifference, lastPart } from "@/lib/format";
import { useAnswer } from "@/lib/use-answer";

const SHOWN = 3;

/**
 * How the folder has changed since the scan before the last one. Nothing is shown when there is none,
 * so that the overview does not speak of what is not there.
 */
export function Growth({ scanId, onShowChanges }: { scanId: number; onShowChanges: () => void }) {
  const { history, error } = useHistory(scanId);

  if (error) return <Quiet>Earlier scans could not be read: {error.message}</Quiet>;
  if (!history) return null;
  if (history.problem !== null) {
    return <Quiet>{problemOf({ ...history, problem: history.problem })}</Quiet>;
  }
  const { current } = history;
  const previous = previousOf(history.snapshots, current);
  if (current === null || !previous) return null;
  return (
    <Since scanId={scanId} previous={previous} current={current} onShowChanges={onShowChanges} />
  );
}

function Since({
  scanId,
  previous,
  current,
  onShowChanges,
}: {
  scanId: number;
  previous: Snapshot;
  current: SnapshotId;
  onShowChanges: () => void;
}) {
  const previousId = previous.id;
  const ask = useCallback(
    () => compareSnapshots(scanId, previousId, current),
    [scanId, previousId, current],
  );
  const { value, error } = useAnswer(ask);
  const id = useId();

  if (error) {
    return <Quiet>The change since the last scan could not be worked out: {error.message}</Quiet>;
  }

  return (
    <section aria-labelledby={id} className="mt-6">
      <h3 id={id} className="text-lg font-semibold">
        What has changed
      </h3>
      {!value ? (
        // Holds roughly the room of the answer, so that less moves when it arrives.
        <p className="min-h-52 text-muted-foreground">
          Comparing with the scan of {momentOf(previous)}…
        </p>
      ) : (
        <>
          <Answer report={value} />
          <Button variant="outline" className="mt-3" onClick={onShowChanges}>
            Show changes
          </Button>
        </>
      )}
    </section>
  );
}

function problemOf({ enabled, current, problem }: History & { problem: string }): string {
  const what =
    enabled && current === null
      ? "This scan could not be saved for later comparisons"
      : "Earlier scans could not be read";
  return `${what}: ${problem}`;
}

function Quiet({ children }: { children: React.ReactNode }) {
  return <p className="mt-4 text-sm wrap-anywhere text-muted-foreground">{children}</p>;
}

function Answer({ report }: { report: ComparisonReport }) {
  const { before, after, grownBytes, shrunkBytes } = report;
  const difference = after.allocatedBytes - before.allocatedBytes;
  // What shrank is only of interest when next to nothing has grown.
  const shrinking = difference < 0 && grownBytes < shrunkBytes / 10;
  const entries = (shrinking ? report.shrunk : report.grown).slice(0, SHOWN);

  return (
    <>
      <p className="text-pretty">{sentence(report, difference)}</p>
      {entries.length > 0 && (
        <ul
          role="list"
          aria-label={shrinking ? "What shrank most" : "What grew most"}
          className="mt-2 divide-y"
        >
          {entries.map((entry, index) => (
            // Paths that are not UTF-8 can look the same.
            <Row key={index} entry={entry} bytes={shrinking ? -entry.bytes : entry.bytes} />
          ))}
        </ul>
      )}
    </>
  );
}

/** A folder that could not be read can look like a change, so then nothing is stated as certain. */
function sentence({ before, after }: ComparisonReport, difference: number): string {
  const certain = before.unreadableCount === 0 && after.unreadableCount === 0;
  const moment = momentOf(before);
  const amount = `${formatBytes(Math.abs(difference))} ${difference > 0 ? "more" : "less"} than on ${moment}`;
  if (certain) return difference === 0 ? `No change in size since ${moment}.` : `${amount}.`;
  const seen =
    difference === 0
      ? `There seems to be no change in size since ${moment}`
      : `It seems to be ${amount}`;
  return `${seen}, but not everything could be read.`;
}

function Row({ entry, bytes }: { entry: Entry; bytes: number }) {
  const { path, isRest } = entry;
  const name = lastPart(path);
  const title = isRest ? `Other things in ${name}` : name;
  return (
    <li className="py-1.5">
      <p className="flex justify-between gap-x-4">
        <span title={title} className="min-w-0 truncate font-semibold">
          {title}
        </span>{" "}
        <span className="whitespace-nowrap tabular-nums">{formatDifference(bytes)}</span>
      </p>
      <PathLine path={parentOf(path)} className="text-sm text-muted-foreground" />
    </li>
  );
}

/** For display only. */
function parentOf(path: string): string {
  return path.slice(0, path.lastIndexOf("/")) || "/";
}
