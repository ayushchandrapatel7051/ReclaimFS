import { useCallback } from "react";
import type { ScanReport, ScanRoot } from "@/bindings";
import { Failure } from "@/components/failure";
import { Notice } from "@/components/notice";
import { PathLine } from "@/components/path-line";
import { Button } from "@/components/ui/button";
import { getAnalysis } from "@/features/projects/analysis";
import type { FinishedScan } from "@/features/scan/scan";
import { formatBytes, formatCount, formatDateTime, formatQuantity } from "@/lib/format";
import { useAnswer } from "@/lib/use-answer";
import { Categories } from "./categories";
import { Growth } from "./growth";
import { Suggestions } from "./suggestions";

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
  onShowProjects: () => void;
  onShowChanges: () => void;
  onScan: (root: ScanRoot) => void;
}

/** Where the space of the last scan went, and what of it can be freed. */
export function LastScan({ scan, onOpen, onShowProjects, onShowChanges, onScan }: LastScanProps) {
  const { scanId, root, report, finishedAt } = scan;
  const ask = useCallback(() => getAnalysis(scanId), [scanId]);
  const { value, error, loading, retry } = useAnswer(ask);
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
      {report.excludedCount > 0 && (
        <p className="text-sm text-muted-foreground">
          Your settings left out{" "}
          {report.excludedCount === 1
            ? "1 file or folder"
            : `${formatCount(report.excludedCount)} files and folders`}
          .
        </p>
      )}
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
          <Button variant="outline" className="mt-3" onClick={onOpen}>
            Open result
          </Button>
          <Growth scanId={scanId} onShowChanges={onShowChanges} />
          {/* Stays in place, so that the start of the wait is announced. */}
          <div role="status" className="mt-6 empty:hidden">
            {loading && (
              // Holds roughly the room of the answer, so that less moves when it arrives.
              <p className="min-h-72 text-muted-foreground">
                Working out what the space is used for and what can be freed…
              </p>
            )}
          </div>
          {error && (
            <Failure
              error={error}
              what="What the space is used for could not be worked out."
              onRetry={retry}
              className="mt-6"
            />
          )}
          {!loading && value && (
            <div className="mt-6 space-y-8">
              <Categories categories={value.analysis.categories} />
              <Suggestions report={value} onShowProjects={onShowProjects} />
            </div>
          )}
        </>
      )}
    </>
  );
}
