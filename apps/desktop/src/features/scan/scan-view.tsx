import { ArrowLeft, ScanLine, CircleAlert, FolderSearch, RotateCw } from "lucide-react";
import { useEffect, useEffectEvent, useId, useRef } from "react";
import type { DiskReport, ScanReport, ScanRoot } from "@/bindings";
import { Notice } from "@/components/notice";
import { PathLine } from "@/components/path-line";
import { Button } from "@/components/ui/button";
import type { UiError } from "@/lib/command-error";
import { PickError } from "./pick-error";
import { ScanProgress } from "./scan-progress";
import { usePickRoot } from "./use-pick-root";
import { useScan, type ScanState } from "./use-scan";

interface ScanViewProps {
  root: ScanRoot;
  disk?: boolean;
  whole?: boolean;
  onDiskFinished?: (report: DiskReport) => void;
  /** Starts a new scan, of this folder or another. It must replace this view with a new one. */
  onScan: (root: ScanRoot) => void;
  onFinished: (scanId: number, report: ScanReport) => void;
  onCancelled: () => void;
  onClose: () => void;
}

/** A scan that runs, or that ended without a result. */
export function ScanView({
  root,
  disk,
  whole,
  onScan,
  onFinished,
  onDiskFinished,
  onCancelled,
  onClose,
}: ScanViewProps) {
  const { state, cancelling, cancel } = useScan(root.id, onFinished, onDiskFinished);
  const { pick, error: pickError } = usePickRoot(onScan);
  const heading = useRef<HTMLHeadingElement>(null);
  const pathId = useId();
  const { status } = state;

  // Whatever had the focus is gone when the state changes.
  useEffect(() => {
    heading.current?.focus();
  }, [status]);

  const reportCancelled = useEffectEvent(onCancelled);
  useEffect(() => {
    if (status === "cancelled") reportCancelled();
  }, [status]);

  const scanning = status === "scanning";

  return (
    <main className="page grid min-h-[80dvh] place-items-center">
      <div className="surface w-full max-w-2xl sm:p-10">
        {!scanning && (
          <Button variant="ghost" size="sm" onClick={onClose} className="mb-4 -ml-2.5">
            <ArrowLeft aria-hidden />
            {disk ? "Back to drives" : "Back to overview"}
          </Button>
        )}
        <div className="icon-box mb-4 size-12">
          {state.status === "failed" ? (
            <CircleAlert className="text-destructive" aria-hidden />
          ) : (
            <ScanLine aria-hidden />
          )}
        </div>
        <h1 ref={heading} tabIndex={-1} aria-describedby={pathId} className="page-title">
          {disk && scanning && !cancelling
            ? whole
              ? "Scanning entire disk…"
              : "Scanning volume…"
            : title(state, cancelling)}
        </h1>
        <PathLine id={pathId} path={root.path} className="mt-1 text-muted-foreground" />

        {pickError !== null && <PickError message={pickError} />}

        {state.status === "scanning" && <ScanProgress progress={state.progress} />}
        {state.status === "cancelled" && (
          <p className="mt-6 max-w-prose text-pretty">
            The scan stopped before it was finished, so there is no result.
          </p>
        )}
        {state.status === "failed" && <Failure error={state.error} />}

        <div className="mt-8 flex flex-wrap gap-3">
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
            <>
              <Button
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
            </>
          )}
        </div>
      </div>
    </main>
  );
}

function title(state: ScanState, cancelling: boolean): string {
  switch (state.status) {
    case "scanning":
      return cancelling ? "Cancelling the scan…" : "Scanning folder…";
    case "cancelled":
      return "Scan cancelled";
    case "failed":
      return state.error.code === "scan_already_running" ||
        state.error.code === "settings_unreadable"
        ? "Scan not started"
        : "Scan failed";
  }
}

function Failure({ error }: { error: UiError }) {
  return (
    <Notice role="alert" className="mt-6">
      {explanation(error)}
    </Notice>
  );
}

function explanation({ code, message }: UiError) {
  switch (code) {
    case "scan_already_running":
      return "A scan of the same volume is still running. Wait for it to end, then scan again.";
    case "settings_unreadable":
      return (
        <>
          <p>
            Nothing was scanned, because the settings could not be read and the scan could have
            included what you left out.
          </p>
          <p className="mt-1 text-muted-foreground">The system reported: {message}</p>
        </>
      );
    default:
      return `The system reported: ${message}`;
  }
}
