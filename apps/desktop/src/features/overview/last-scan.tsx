import { ArrowRight, Boxes, Copy, Files, FolderOpen, ShieldCheck } from "lucide-react";
import { useCallback } from "react";
import type { ScanReport, ScanRoot, Volume } from "@/bindings";
import { Failure } from "@/components/failure";
import { Notice } from "@/components/notice";
import { PathLine } from "@/components/path-line";
import { Button } from "@/components/ui/button";
import { getAnalysis } from "@/features/projects/analysis";
import type { FinishedScan } from "@/features/scan/scan";
import { formatBytes, formatCount, formatDateTime, formatQuantity } from "@/lib/format";
import { useAnswer } from "@/lib/use-answer";
import { formatReclaimable } from "@/features/projects/describe";
import { CapacityCard, SpaceBreakdown } from "./usage";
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
  volume?: Volume;
  onShowDuplicates?: () => void;
  onShowLarge?: () => void;
  onOpen: () => void;
  onShowProjects: () => void;
  onShowChanges: () => void;
  onScan: (root: ScanRoot) => void;
}

/** Where the space of the last scan went, and what of it can be freed. */
export function LastScan({
  scan,
  volume,
  onShowDuplicates,
  onShowLarge,
  onOpen,
  onShowProjects,
  onShowChanges,
  onScan,
}: LastScanProps) {
  const { scanId, root, report, finishedAt } = scan;
  const ask = useCallback(() => getAnalysis(scanId), [scanId]);
  const { value, error, loading, retry } = useAnswer(ask);
  const missing = worthMentioning(report);
  const forgotten = error?.code === "unknown_scan";

  return (
    <div className="grid gap-(--space)">
      <div className="grid gap-(--space) min-[58rem]:grid-cols-[minmax(0,1.64fr)_minmax(0,1fr)]">
        <CapacityCard volume={volume} />
        <section className="surface flex flex-col items-start justify-center gap-3">
          <h2 className="section-title flex w-full items-center justify-between gap-1">
            Low-risk cleanup{" "}
            <span className="icon-box size-8">
              <ShieldCheck aria-hidden />
            </span>
          </h2>
          {value && !loading ? (
            <>
              <p className="font-display text-[clamp(1.8rem,3vw,2.75rem)] leading-tight font-extrabold tracking-[-.045em] text-primary first-letter:uppercase">
                {formatReclaimable(value.analysis.lowRisk)}
              </p>
              <p className="text-pretty text-muted-foreground">
                Space you could free after emptying the trash.
              </p>
              <Button onClick={onShowProjects}>
                Review projects <ArrowRight aria-hidden />
              </Button>
            </>
          ) : (
            <p className="text-muted-foreground">
              {loading ? "Checking projects…" : "Estimate unavailable"}
            </p>
          )}
        </section>
      </div>
      <div className="surface flex flex-wrap items-center gap-3 py-4">
        <span className="icon-box">
          <FolderOpen aria-hidden />
        </span>
        <div className="min-w-0 flex-1 basis-48">
          <div className="flex items-center gap-2 font-semibold">
            <h2 className="shrink-0 text-base font-bold">Latest scan</h2>·
            <PathLine path={report.root} className="min-w-0" />
          </div>
          <p className="text-[13px] text-muted-foreground">
            {formatDateTime(finishedAt)} · {formatQuantity(report.fileCount, "file")} in{" "}
            {formatQuantity(report.directoryCount, "folder")} · {!report.complete && "At least "}
            <span className="font-semibold whitespace-nowrap">
              {formatBytes(report.allocatedBytes)}
            </span>{" "}
            used.{" "}
            {scan.partitions?.some((part) => part.status === "skipped")
              ? "Some partitions were skipped. Open the result for details."
              : report.complete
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
        </div>
        {!forgotten && (
          <Button variant="outline" onClick={onOpen}>
            Open result <ArrowRight aria-hidden />
          </Button>
        )}
      </div>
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
          {/* Stays in place, so that the start of the wait is announced. */}
          <div role="status" className="empty:hidden">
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
            <div className="grid min-w-0 gap-(--space) min-[58rem]:grid-cols-2">
              <SpaceBreakdown categories={value.analysis.categories} report={report} />
              <section className="surface">
                <h2 className="section-title mb-2">Cleanup opportunities</h2>
                <div className="divide-y">
                  {[
                    {
                      title: "Project files",
                      body: "Review before removing",
                      icon: Boxes,
                      open: onShowProjects,
                      amount: formatReclaimable(value.analysis.reclaimable),
                    },
                    {
                      title: "Duplicate files",
                      body: "Compare exact copies",
                      icon: Copy,
                      open: onShowDuplicates,
                    },
                    {
                      title: "Large files",
                      body: "Inspect in their folders",
                      icon: Files,
                      open: onShowLarge,
                    },
                  ].map(
                    ({ title, body, icon: Icon, open, amount }) =>
                      open && (
                        <button
                          key={title}
                          type="button"
                          onClick={open}
                          className="flex w-full flex-wrap items-center gap-3 rounded-sm py-3 text-left hover:text-primary focus-visible:outline-2"
                        >
                          <span className="icon-box">
                            <Icon aria-hidden />
                          </span>
                          <span className="flex-1 basis-28">
                            <strong className="block font-semibold">{title}</strong>
                            <span className="text-xs text-muted-foreground">{body}</span>
                          </span>
                          {amount && <span className="font-semibold">{amount}</span>}
                          <ArrowRight className="size-4 text-muted-foreground" aria-hidden />
                        </button>
                      ),
                  )}
                </div>
              </section>
              <Categories categories={value.analysis.categories} />
              <Suggestions report={value} onShowProjects={onShowProjects} />
            </div>
          )}
        </>
      )}
      {!forgotten && <Growth scanId={scanId} onShowChanges={onShowChanges} />}
    </div>
  );
}
