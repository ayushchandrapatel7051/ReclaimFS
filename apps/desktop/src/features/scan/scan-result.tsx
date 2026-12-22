import { CircleAlert, File, FileQuestion, Folder, Link, type LucideIcon } from "lucide-react";
import {
  formatBytes,
  formatCount,
  formatDuration,
  formatQuantity,
  formatShare,
} from "@/lib/format";
import type { Boundary, Kind, LargestEntry, ScanReport } from "./scan";

const KINDS: Record<Kind, { icon: LucideIcon; label: string }> = {
  directory: { icon: Folder, label: "Folder" },
  file: { icon: File, label: "File" },
  symlink: { icon: Link, label: "Link" },
  other: { icon: FileQuestion, label: "Special file" },
};

const BOUNDARIES: Record<Boundary, string> = {
  mountPoint: "Another volume is mounted here",
  otherFileSystem: "Another filesystem",
  excluded: "Excluded",
};

export function ScanResult({ report }: { report: ScanReport }) {
  const { complete, largest, unreadableCount, vanishedCount } = report;

  return (
    <>
      <div className="mt-6 max-w-prose">
        <p className="text-xl font-semibold">
          {formatQuantity(report.fileCount, "file")} in{" "}
          {formatQuantity(report.directoryCount, "folder")}
        </p>
        <p className="text-pretty text-muted-foreground">
          The contents of the files add up to {complete ? "" : "at least "}
          {formatBytes(report.apparentBytes)}. The space they take on disk can be more or less than
          that. The scan took {formatDuration(report.elapsedMs)}.
        </p>
      </div>

      {unreadableCount > 0 && <Unreadable report={report} />}

      {largest.length === 0 ? (
        <p className="mt-8 max-w-prose text-pretty">
          {complete ? "This folder is empty." : "No items in this folder could be listed."}
        </p>
      ) : (
        <section className="mt-10">
          <h2 className="text-xl font-semibold">Largest items</h2>
          {!complete && (
            <p className="text-muted-foreground">Shares are of the space that could be measured.</p>
          )}
          <ul role="list" aria-label="Largest items" className="mt-4 space-y-4">
            {largest.map((entry, index) => (
              // Two names can look the same once bytes that are not valid UTF-8 are replaced.
              <Item key={index} entry={entry} total={report.allocatedBytes} />
            ))}
          </ul>
        </section>
      )}

      {vanishedCount > 0 && (
        <p className="mt-10 text-sm text-muted-foreground">
          {formatQuantity(vanishedCount, "item")} disappeared while the scan ran.
        </p>
      )}
    </>
  );
}

function Unreadable({ report }: { report: ScanReport }) {
  const { unreadable, unreadableCount } = report;
  const more = unreadableCount - unreadable.length;

  return (
    <div className="mt-6 flex gap-3">
      <CircleAlert aria-hidden className="mt-0.5 size-5 shrink-0 text-destructive" />
      <div className="min-w-0 flex-1">
        <p className="max-w-prose font-semibold text-pretty">
          {formatQuantity(unreadableCount, "folder")} could not be read, so the real size is larger.
        </p>
        <details className="mt-1">
          <summary className="w-fit cursor-pointer rounded-sm text-primary underline underline-offset-4">
            Folders and reasons
          </summary>
          <ul role="list" aria-label="Unreadable folders" className="mt-3 space-y-2 text-sm">
            {unreadable.map((folder, index) => (
              <li key={index} className="wrap-anywhere">
                {folder.path}
                <span className="block text-muted-foreground">{folder.reason}</span>
              </li>
            ))}
          </ul>
          {more > 0 && <p className="mt-2 text-sm font-semibold">And {formatCount(more)} more.</p>}
        </details>
      </div>
    </div>
  );
}

function Item({ entry, total }: { entry: LargestEntry; total: number }) {
  const { icon: Icon, label } = KINDS[entry.kind];
  // An item at a boundary was not measured, so it has no size to show, not even 0.
  const measured = entry.boundary === null;

  return (
    <li className="flex gap-3">
      <Icon aria-hidden className="mt-0.5 size-5 shrink-0 text-muted-foreground" />
      <div className="min-w-0 flex-1">
        <div className="flex flex-wrap items-baseline justify-between gap-x-8">
          <p className="min-w-0 wrap-anywhere">
            <span className="sr-only">{label}: </span>
            <span className="font-semibold">{entry.name}</span>
            {entry.kind === "directory" && <span aria-hidden>/</span>}
          </p>
          {entry.boundary === null ? (
            <p className="ml-auto whitespace-nowrap tabular-nums">
              {!entry.complete && "at least "}
              <span className="font-semibold">{formatBytes(entry.allocatedBytes)}</span>
              <span className="inline-block min-w-14 text-right text-muted-foreground">
                {formatShare(entry.allocatedBytes, total)}
              </span>
            </p>
          ) : (
            <p className="text-muted-foreground">{BOUNDARIES[entry.boundary]}</p>
          )}
        </div>
        {measured && (
          <div
            aria-hidden
            className="mt-1 h-2 overflow-hidden rounded-full bg-muted forced-colors:border"
          >
            <div
              data-share
              style={{ width: `${String(total > 0 ? (entry.allocatedBytes / total) * 100 : 0)}%` }}
              className="h-full rounded-full bg-used forced-color-adjust-none"
            />
          </div>
        )}
      </div>
    </li>
  );
}
