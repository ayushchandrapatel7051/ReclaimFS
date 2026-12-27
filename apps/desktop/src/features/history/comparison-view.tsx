import { CircleAlert, FolderOpen } from "lucide-react";
import { useCallback, useId, useState, type ReactNode } from "react";
import type {
  ComparisonReport,
  FileChanges,
  Growth,
  LogGrowth,
  MovedFile,
  Place,
  SnapshotId,
} from "@/bindings";
import { Failure } from "@/components/failure";
import { Button } from "@/components/ui/button";
import type { Location } from "@/features/explore/location";
import {
  formatBytes,
  formatCount,
  formatDifference,
  formatQuantity,
  formatShare,
  lastPart,
} from "@/lib/format";
import { useAnswer } from "@/lib/use-answer";
import { momentOf } from "./describe";
import { compareSnapshots } from "./history";

type Show = (location: Location) => void;

/** So many rows of a group are listed at first, so that the groups below stay in reach. */
const FIRST_ROWS = 10;

interface ComparisonViewProps {
  scanId: number;
  earlier: SnapshotId;
  later: SnapshotId;
  /** The snapshot of the result itself, which the headline does not have to name. */
  current: SnapshotId | null;
  onShow: Show;
}

/** What has changed between two scans. While another pair loads, the last answer stays. */
export function ComparisonView({ scanId, earlier, later, current, onShow }: ComparisonViewProps) {
  const ask = useCallback(() => compareSnapshots(scanId, earlier, later), [scanId, earlier, later]);
  const { value, error, loading, retry } = useAnswer(ask);

  if (error) {
    return (
      <Failure
        error={error}
        what="The two scans could not be compared."
        onRetry={retry}
        className="mt-4"
      />
    );
  }
  if (!value) {
    return (
      <p role="status" className="mt-4 text-muted-foreground">
        Comparing the scans…
      </p>
    );
  }
  return (
    <div
      aria-busy={loading}
      className="surface mt-4 transition-opacity delay-150 aria-busy:opacity-60"
    >
      <Report report={value} current={current} onShow={onShow} />
    </div>
  );
}

export function Report({
  report,
  current,
  onShow,
}: {
  report: ComparisonReport;
  current: SnapshotId | null;
  onShow: Show;
}) {
  const { before, after, grownBytes, shrunkBytes, grown, shrunk, newFiles, deletedFiles } = report;
  const { movedFiles, movedCount, growingLogs } = report;
  const difference = after.allocatedBytes - before.allocatedBytes;
  const incomplete = before.unreadableCount + after.unreadableCount > 0;
  const nothing =
    grown.length + shrunk.length + movedCount + newFiles.count + deletedFiles.count === 0 &&
    growingLogs.length === 0;

  const then = `on ${momentOf(before)}`;
  const when = after.id === current ? "" : ` on ${momentOf(after)}`;
  const headline =
    difference === 0
      ? `The same size${when} as ${then}`
      : `${formatBytes(Math.abs(difference))} ${difference > 0 ? "more" : "less"}${when} than ${then}`;

  return (
    <>
      <div role="status">
        <h2 className="section-title text-balance">{headline}</h2>
        {grownBytes > 0 && shrunkBytes > 0 && (
          <p className="tabular-nums">
            {formatDifference(grownBytes)} grown, {formatDifference(-shrunkBytes)} freed
          </p>
        )}
      </div>
      {incomplete && (
        <p className="max-w-prose text-pretty text-muted-foreground">
          Not everything could be read, so the change may not be exact.
        </p>
      )}
      {nothing && <p className="mt-2">No recorded size has changed between these two scans.</p>}

      <Growths
        title="What has grown"
        rows={grown}
        places={report.grownPlaces}
        total={grownBytes}
        sign={1}
        root={after.root}
        onShow={onShow}
      />
      <Growths
        title="What has shrunk"
        rows={shrunk}
        places={report.shrunkPlaces}
        total={shrunkBytes}
        sign={-1}
        root={after.root}
        onShow={onShow}
      />
      <Files
        title="New large files"
        note="Not there before, or small."
        changes={newFiles}
        places={report.newPlaces}
        root={after.root}
        onShow={onShow}
      />
      <Files
        title="Large files that are gone"
        note="Deleted, or small now."
        changes={deletedFiles}
        places={[]}
        root={after.root}
        onShow={onShow}
      />
      <Moved
        files={movedFiles}
        count={movedCount}
        places={report.movedPlaces}
        root={after.root}
        onShow={onShow}
      />
      <Logs logs={growingLogs} places={report.logPlaces} root={after.root} onShow={onShow} />
    </>
  );
}

/** A group of rows with its heading, which also names the list. */
function Group({
  title,
  note,
  more = 0,
  children,
}: {
  title: string;
  note?: string;
  /** How many there are beyond `children`. */
  more?: number;
  children: ReactNode[];
}) {
  const headingId = useId();
  const [all, setAll] = useState(false);
  const folded = all ? 0 : children.length - FIRST_ROWS;
  return (
    <section aria-labelledby={headingId} className="mt-5">
      <h3 id={headingId} className="font-semibold">
        {title}
      </h3>
      {note !== undefined && <p className="text-muted-foreground">{note}</p>}
      <ul aria-labelledby={headingId} className="mt-1">
        {folded > 0 ? children.slice(0, FIRST_ROWS) : children}
      </ul>
      {(all || folded > 0) && (
        <div className="border-t pt-1">
          <Button
            variant="ghost"
            size="sm"
            className="-ml-2.5"
            aria-expanded={all}
            aria-describedby={headingId}
            onClick={() => {
              setAll(!all);
            }}
          >
            {all ? "Show fewer" : `Show ${formatCount(folded)} more`}
          </Button>
        </div>
      )}
      {folded <= 0 && more > 0 && (
        <p className="border-t pt-1 text-muted-foreground">
          {formatCount(more)} more {more === 1 ? "is" : "are"} not listed.
        </p>
      )}
    </section>
  );
}

/** One line of a group: what it is on the left, how much on the right, and the way to it. */
function Row({
  amount,
  place,
  name,
  onShow,
  children,
}: {
  amount: string;
  place: Place | null | undefined;
  /** The last part of the path, which names the button. */
  name: string;
  onShow: Show;
  children: ReactNode;
}) {
  const textId = useId();
  return (
    <li className="flex items-start gap-3 border-t py-1.5 hover:bg-muted">
      <div id={textId} className="min-w-0 flex-1 wrap-anywhere">
        {children}
      </div>
      <p className="shrink-0 text-right font-semibold whitespace-nowrap tabular-nums">{amount}</p>
      {/* The room stays without a button, so that the sizes line up. */}
      <div className="-my-0.5 w-8 shrink-0">
        {place && (
          <Button
            variant="ghost"
            size="icon-sm"
            aria-label={`Show ${name} in its folder`}
            aria-describedby={textId}
            title="Show in folder"
            onClick={() => {
              const itself = place.id === place.directory;
              onShow({
                directory: place.directory,
                selected: itself ? null : { id: place.id, child: place.id },
              });
            }}
          >
            <FolderOpen aria-hidden />
          </Button>
        )}
      </div>
    </li>
  );
}

/** A path below the scanned folder: the folders quieter than what is in them. */
function Path({ path, root }: { path: string; root: string }) {
  const below = root.endsWith("/") ? root : `${root}/`;
  const shown = path.startsWith(below) ? path.slice(below.length) : path;
  const name = lastPart(shown);
  return (
    <bdi>
      <span className="text-muted-foreground">{shown.slice(0, shown.length - name.length)}</span>
      <span className="font-semibold">{name}</span>
    </bdi>
  );
}

function Growths({
  title,
  rows,
  places,
  total,
  sign,
  root,
  onShow,
}: {
  title: string;
  rows: Growth[];
  places: (Place | null)[];
  /** All growth or all loss, which the bars are shares of. */
  total: number;
  sign: 1 | -1;
  root: string;
  onShow: Show;
}) {
  if (rows.length === 0) return null;
  return (
    <Group title={title}>
      {rows.map((row, index) => (
        <GrowthRow
          key={index}
          row={row}
          place={places[index]}
          total={total}
          sign={sign}
          root={root}
          onShow={onShow}
        />
      ))}
    </Group>
  );
}

function GrowthRow({
  row,
  place,
  total,
  sign,
  root,
  onShow,
}: {
  row: Growth;
  place: Place | null | undefined;
  total: number;
  sign: 1 | -1;
  root: string;
  onShow: Show;
}) {
  const { path, bytes, beforeBytes, afterBytes, isRest, exact } = row;
  // What is missing on one side was not there, or too small to be recorded.
  const missing =
    sign > 0
      ? beforeBytes === null && "new or small before"
      : afterBytes === null && "gone or small now";
  const share = total > 0 ? bytes / total : 0;
  const words = [isRest && "the rest of this folder", missing].filter(Boolean).join(", ");

  return (
    <Row
      amount={formatDifference(sign * bytes)}
      place={place}
      name={lastPart(path)}
      onShow={onShow}
    >
      <p>
        <Path path={path} root={root} />
        {words !== "" && <span className="text-muted-foreground"> · {words}</span>}
      </p>
      <div className="mt-1 flex items-center gap-2">
        <div aria-hidden className="h-1.5 max-w-80 flex-1 rounded-full bg-muted">
          <div
            data-share
            className={`h-full min-w-0.5 rounded-full forced-colors:bg-[CanvasText] ${sign > 0 ? "bg-used" : "bg-reserved"}`}
            style={{ width: `${String(share * 100)}%` }}
          />
        </div>
        <span className="sr-only">
          {formatShare(bytes, total)} of what has {sign > 0 ? "grown" : "shrunk"}
        </span>
      </div>
      {!exact && (
        <p className="mt-0.5 flex gap-1.5 text-muted-foreground">
          <CircleAlert aria-hidden className="mt-0.5 size-4 shrink-0 text-destructive" />
          Something in it could not be read, so this may not be a real change.
        </p>
      )}
    </Row>
  );
}

function Files({
  title,
  note,
  changes,
  places,
  root,
  onShow,
}: {
  title: string;
  note: string;
  changes: FileChanges;
  /** Empty for files that are gone, which have no place any more. */
  places: (Place | null)[];
  root: string;
  onShow: Show;
}) {
  const { count, allocatedBytes, files } = changes;
  if (count === 0) return null;
  return (
    <Group
      title={title}
      note={`${formatQuantity(count, "file")}, ${formatBytes(allocatedBytes)}. ${note}`}
      more={count - files.length}
    >
      {files.map((file, index) => (
        <Row
          key={index}
          amount={formatBytes(file.allocatedBytes)}
          place={places[index]}
          name={lastPart(file.path)}
          onShow={onShow}
        >
          <Path path={file.path} root={root} />
        </Row>
      ))}
    </Group>
  );
}

function Moved({
  files,
  count,
  places,
  root,
  onShow,
}: {
  files: MovedFile[];
  count: number;
  places: (Place | null)[];
  root: string;
  onShow: Show;
}) {
  if (count === 0) return null;
  return (
    <Group title="Large files that have moved" more={count - files.length}>
      {files.map((file, index) => (
        <Row
          key={index}
          amount={formatBytes(file.allocatedBytes)}
          place={places[index]}
          name={lastPart(file.to)}
          onShow={onShow}
        >
          <p>
            <Path path={file.to} root={root} />
          </p>
          <p className="text-muted-foreground">
            was <Path path={file.from} root={root} />
          </p>
        </Row>
      ))}
    </Group>
  );
}

/** Two sizes that look the same would seem to contradict the growth, so then only one is named. */
function logSizes({ beforeBytes, afterBytes }: LogGrowth) {
  const now = `${formatBytes(afterBytes)} now`;
  if (beforeBytes === null) return `${now}, new or small before`;
  const before = formatBytes(beforeBytes);
  return before === formatBytes(afterBytes) ? now : `${before} before, ${now}`;
}

function Logs({
  logs,
  places,
  root,
  onShow,
}: {
  logs: LogGrowth[];
  places: (Place | null)[];
  root: string;
  onShow: Show;
}) {
  if (logs.length === 0) return null;
  return (
    <Group title="Fast-growing logs">
      {logs.map((log, index) => (
        <Row
          key={index}
          amount={`${log.beforeBytes === null ? "at least " : ""}${formatBytes(log.bytesPerDay)} per day`}
          place={places[index]}
          name={lastPart(log.path)}
          onShow={onShow}
        >
          <p>
            <Path path={log.path} root={root} />
          </p>
          <p className="text-muted-foreground tabular-nums">{logSizes(log)}</p>
        </Row>
      ))}
    </Group>
  );
}
