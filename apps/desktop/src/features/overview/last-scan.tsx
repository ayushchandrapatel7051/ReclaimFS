import { useCallback, useId, type ReactNode } from "react";
import type { Kind, ScanReport, ScanRoot } from "@/bindings";
import { Failure } from "@/components/failure";
import { Notice } from "@/components/notice";
import { PathLine } from "@/components/path-line";
import { Button } from "@/components/ui/button";
import { EntryIcon, reasonWithoutSize } from "@/features/explore/entry";
import { listLargeFiles } from "@/features/large-files/large-files";
import type { FinishedScan } from "@/features/scan/scan";
import { formatBytes, formatDateTime, formatQuantity, formatSize, lastPart } from "@/lib/format";
import { useAnswer } from "@/lib/use-answer";

const SHOWN = 5;

/** Too little to matter is what a filesystem needs for itself, or what changed during the scan. */
function worthMentioning(report: ScanReport): number | null {
  const { volume } = report;
  if (!volume?.missingBytes) return null;
  const { missingBytes, usedBytes } = volume;
  return missingBytes >= 100 * 1024 ** 2 && missingBytes >= usedBytes / 100 ? missingBytes : null;
}

interface LastScanProps {
  scan: FinishedScan;
  onOpen: () => void;
  onScan: (root: ScanRoot) => void;
}

export function LastScan({ scan, onOpen, onScan }: LastScanProps) {
  const { scanId, root, report, finishedAt } = scan;
  const ask = useCallback(() => listLargeFiles(scanId, 0, SHOWN), [scanId]);
  const { value: large, error, retry } = useAnswer(ask);
  const missing = worthMentioning(report);
  const forgotten = error?.code === "unknown_scan";

  return (
    <>
      <p>
        {!report.complete && "At least "}
        <span className="text-3xl font-bold tracking-tight whitespace-nowrap">
          {formatBytes(report.allocatedBytes)}
        </span>{" "}
        used
      </p>
      <PathLine path={report.root} />
      <p className="text-sm text-muted-foreground">
        {formatDateTime(finishedAt)}.{" "}
        {report.complete
          ? "Everything could be read."
          : `Incomplete: ${formatQuantity(report.unreadableCount, "folder")} could not be read.`}
      </p>
      {missing !== null && (
        <p className="text-sm text-muted-foreground">
          The scan did not find {formatBytes(missing)} that is in use on the volume.
        </p>
      )}

      {forgotten ? (
        <Notice role="alert" className="mt-4">
          <p>This result is no longer in memory.</p>
          <Button
            variant="outline"
            size="sm"
            className="mt-2"
            onClick={() => {
              onScan(root);
            }}
          >
            Scan it again
          </Button>
        </Notice>
      ) : (
        <>
          <div className="mt-4 space-y-4">
            <LargestList
              title="Largest items in the folder"
              items={report.largest
                .filter((entry) => reasonWithoutSize(entry) === null)
                .slice(0, SHOWN)}
            >
              The folder is empty, or nothing in it was measured.
            </LargestList>
            {error ? (
              <Failure
                error={error}
                what="The largest files could not be listed."
                onRetry={retry}
                className=""
              />
            ) : large ? (
              <LargestList
                title="Largest files, also in folders below"
                items={large.files.map(({ path, allocatedBytes }) => ({
                  name: lastPart(path),
                  kind: "file",
                  allocatedBytes,
                  complete: true,
                }))}
              >
                No files were found.
              </LargestList>
            ) : (
              <p className="text-sm text-muted-foreground">Looking for the largest files…</p>
            )}
          </div>
          <Button variant="outline" className="mt-4" onClick={onOpen}>
            Open result
          </Button>
        </>
      )}
    </>
  );
}

interface Largest {
  name: string;
  kind: Kind;
  allocatedBytes: number;
  complete: boolean;
}

interface LargestListProps {
  title: string;
  items: Largest[];
  /** Said when there are none. */
  children: ReactNode;
}

function LargestList({ title, items, children }: LargestListProps) {
  const id = useId();
  return (
    <div>
      <h3 id={id} className="text-sm font-semibold text-muted-foreground">
        {title}
      </h3>
      {items.length === 0 ? (
        <p className="text-sm">{children}</p>
      ) : (
        <ul role="list" aria-labelledby={id}>
          {items.map((item, index) => (
            // Names can repeat.
            <li key={index} className="flex items-center gap-2 py-0.5">
              <EntryIcon kind={item.kind} />
              <span title={item.name} className="min-w-0 flex-1 truncate">
                {item.name}
              </span>
              <span className="whitespace-nowrap tabular-nums">
                {formatSize(item.allocatedBytes, item.complete)}
              </span>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}
