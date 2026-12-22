import { ArrowLeft, CircleAlert, FolderSearch, RotateCw } from "lucide-react";
import { useEffect, useId, useRef, type ReactNode } from "react";
import { Button } from "@/components/ui/button";
import type { CommandError } from "@/lib/command-error";
import { formatBytes } from "@/lib/format";
import { PickError } from "./pick-error";
import type { ScanReport, ScanRoot } from "./scan";
import { ScanProgress } from "./scan-progress";
import { ScanResult } from "./scan-result";
import { usePickRoot } from "./use-pick-root";
import { useScan, type ScanState } from "./use-scan";

interface ScanViewProps {
  root: ScanRoot;
  /** Starts a new scan, of this folder or another. It must replace this view with a new one. */
  onScan: (root: ScanRoot) => void;
  onClose: () => void;
}

export function ScanView({ root, onScan, onClose }: ScanViewProps) {
  const { state, cancelling, cancel } = useScan(root.id);
  const { pick, error: pickError } = usePickRoot(onScan);
  const heading = useRef<HTMLHeadingElement>(null);
  const pathId = useId();
  const { status } = state;

  // Whatever had the focus is gone when the state changes.
  useEffect(() => {
    heading.current?.focus();
  }, [status]);

  const scanning = status === "scanning";
  const path = state.status === "finished" ? state.report.root : root.path;

  return (
    <main className="mx-auto max-w-5xl px-6 py-8 sm:px-10 sm:py-10">
      {!scanning && (
        <Button variant="ghost" size="sm" onClick={onClose} className="mb-4 -ml-2.5">
          <ArrowLeft aria-hidden />
          Back to volumes
        </Button>
      )}
      <header className="flex flex-wrap items-start justify-between gap-x-8 gap-y-4">
        {/* The width does not depend on the path, so a long one wraps and leaves the buttons in place. */}
        <div className="min-w-0 flex-1 basis-80">
          <h1
            ref={heading}
            tabIndex={-1}
            aria-describedby={pathId}
            className="text-3xl font-bold tracking-tight text-balance outline-none"
          >
            {title(state, cancelling)}
          </h1>
          <p id={pathId} className="mt-1 wrap-anywhere text-muted-foreground">
            {path}
          </p>
        </div>
        {scanning ? (
          // aria-disabled instead of disabled, so that the button keeps the keyboard focus.
          <Button
            variant="outline"
            aria-disabled={cancelling}
            onClick={cancel}
            className="aria-disabled:opacity-50"
          >
            Cancel
          </Button>
        ) : (
          <div className="flex flex-wrap gap-3">
            <Button
              variant="outline"
              onClick={() => {
                onScan(root);
              }}
            >
              <RotateCw aria-hidden />
              Scan again
            </Button>
            <Button variant="outline" onClick={pick}>
              <FolderSearch aria-hidden />
              Scan another folder
            </Button>
          </div>
        )}
      </header>

      {/* Only the end is announced here. Progress changes far too often to be read out. */}
      <p role="status" className="sr-only">
        {announcement(state)}
      </p>

      {pickError !== null && <PickError message={pickError} />}

      {state.status === "scanning" && <ScanProgress progress={state.progress} />}
      {state.status === "finished" && <ScanResult report={state.report} />}
      {state.status === "cancelled" && (
        <p className="mt-6 max-w-prose text-pretty">
          The scan stopped before it was finished, so there is no result.
        </p>
      )}
      {state.status === "failed" && <Failure error={state.error} />}
    </main>
  );
}

function title(state: ScanState, cancelling: boolean): ReactNode {
  switch (state.status) {
    case "scanning":
      return cancelling ? "Cancelling the scan…" : "Scanning folder…";
    case "finished":
      return <UsedSpace report={state.report} />;
    case "cancelled":
      return "Scan cancelled";
    case "failed":
      return state.error.code === "scan_already_running" ? "Scan not started" : "Scan failed";
  }
}

function UsedSpace({ report }: { report: ScanReport }) {
  return (
    <>
      {!report.complete && <span className="text-2xl font-semibold">At least </span>}
      <span className="text-5xl whitespace-nowrap">{formatBytes(report.allocatedBytes)}</span>
      <span className="text-2xl font-semibold"> used</span>
    </>
  );
}

/** A failure is not announced here, because it appears as an alert. */
function announcement(state: ScanState): string {
  if (state.status === "cancelled") return "Scan cancelled.";
  if (state.status !== "finished") return "";
  const { complete, allocatedBytes } = state.report;
  return `Scan finished. ${complete ? "" : "At least "}${formatBytes(allocatedBytes)} used.`;
}

function Failure({ error }: { error: CommandError }) {
  return (
    <div role="alert" className="mt-6 flex gap-3">
      <CircleAlert aria-hidden className="mt-0.5 size-5 shrink-0 text-destructive" />
      <p className="max-w-prose wrap-anywhere">
        {error.code === "scan_already_running"
          ? "A scan of the same volume is still running. Wait for it to end, then scan again."
          : `The system reported: ${error.message}`}
      </p>
    </div>
  );
}
