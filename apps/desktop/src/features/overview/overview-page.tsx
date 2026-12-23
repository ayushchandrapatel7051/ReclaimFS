import { cn } from "cn";
import { FolderSearch, RefreshCw, Settings, Trash2 } from "lucide-react";
import { useEffect, useId, useRef } from "react";
import type { ScanRoot, Volume } from "@/bindings";
import { Notice } from "@/components/notice";
import { Button } from "@/components/ui/button";
import { TrashNotice } from "@/features/cleanup/history-notice";
import { PickError } from "@/features/scan/pick-error";
import type { ResultTab } from "@/features/scan/result-page";
import type { FinishedScan } from "@/features/scan/scan";
import { usePickRoot } from "@/features/scan/use-pick-root";
import { useVolumes } from "@/features/volumes/use-volumes";
import { VolumeList } from "@/features/volumes/volume-list";
import { formatTime } from "@/lib/format";
import { AppearanceChoice } from "./appearance-choice";
import { Largest } from "./largest";
import { LastScan } from "./last-scan";
import { ScannedFolders, useScannedFolders } from "./scanned-folders";

interface OverviewPageProps {
  lastScan: FinishedScan | null;
  onScan: (root: ScanRoot) => void;
  /** Opens the last result, on a certain tab if one is given. */
  onOpenResult: (tab?: ResultTab) => void;
  onOpenSettings: () => void;
  onOpenCleanups: () => void;
  /** Set when the user comes back from another view, whose focused control is gone. */
  focus: OverviewFocus | null;
}

/** The heading, or the button that led to the other view. */
export type OverviewFocus = "heading" | "settings" | "cleanups";

export function OverviewPage({
  lastScan,
  onScan,
  onOpenResult,
  onOpenSettings,
  onOpenCleanups,
  focus,
}: OverviewPageProps) {
  const { pick, error: pickError } = usePickRoot(onScan);
  const heading = useRef<HTMLHeadingElement>(null);
  const settingsButton = useRef<HTMLButtonElement>(null);
  const cleanupsButton = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    if (focus === "heading") heading.current?.focus();
    if (focus === "settings") settingsButton.current?.focus();
    if (focus === "cleanups") cleanupsButton.current?.focus();
  }, [focus]);
  const { reading, error, loading, refresh } = useVolumes();
  const volumes = reading?.volumes ?? [];
  const lastScanId = useId();
  const folders = useScannedFolders(lastScan === null);

  let title = "Reading volumes…";
  if (reading) title = count(volumes);
  else if (error !== null) title = "Volumes could not be read";

  let status = "";
  if (loading && (reading || error !== null)) status = "Reading volumes…";
  else if (reading) status = `Read at ${formatTime(reading.takenAt)}`;

  return (
    <main
      className={cn(
        "mx-auto flex min-h-dvh flex-col px-6 pt-6 pb-4 sm:px-8",
        lastScan ? "max-w-6xl" : "max-w-3xl",
      )}
    >
      <header className="flex flex-wrap items-start justify-between gap-x-8 gap-y-3">
        <div>
          <h1
            ref={heading}
            tabIndex={-1}
            className="text-3xl font-bold tracking-tight text-balance outline-none"
          >
            {title}
          </h1>
          <p role="status" className="min-h-6 text-muted-foreground">
            {status}
          </p>
        </div>
        <div className="flex flex-wrap gap-3">
          <Button onClick={pick}>
            <FolderSearch aria-hidden />
            Scan a folder
          </Button>
          {/* aria-disabled instead of disabled, so that the button keeps the keyboard focus. */}
          <Button
            variant="outline"
            aria-disabled={loading}
            onClick={refresh}
            className="aria-disabled:opacity-50"
          >
            <RefreshCw aria-hidden />
            Refresh
          </Button>
          <Button ref={cleanupsButton} variant="outline" onClick={onOpenCleanups}>
            <Trash2 aria-hidden />
            Cleanups
          </Button>
          <Button ref={settingsButton} variant="outline" onClick={onOpenSettings}>
            <Settings aria-hidden />
            Settings
          </Button>
        </div>
      </header>

      {pickError !== null && <PickError message={pickError} />}

      <TrashNotice onOpen={onOpenCleanups} />

      {/* Hidden while a new attempt runs, so that a second failure is announced again. */}
      {error !== null && !loading && (
        <Notice role="alert" className="mt-4">
          <p className="font-semibold">
            {reading
              ? "Refresh failed. These are the figures from the last successful reading."
              : "Refresh to try again."}
          </p>
          <p className="text-muted-foreground">The system reported: {error}</p>
        </Notice>
      )}

      <div
        className={cn(
          "mt-4 grid items-start gap-x-12 gap-y-8",
          lastScan && "md:grid-cols-[minmax(0,1fr)_minmax(0,1fr)]",
        )}
      >
        {/* Gives way to the folders scanned before, which come after the volumes. */}
        {(lastScan !== null || folders.length === 0) && (
          <section
            aria-labelledby={lastScanId}
            // Without a scan it is one sentence, which reads best before the volumes.
            className={cn("min-w-0", lastScan ? "md:order-last" : "-mb-2")}
          >
            <h2
              id={lastScanId}
              className={lastScan ? "mb-1 text-sm font-semibold text-muted-foreground" : "sr-only"}
            >
              Last scan
            </h2>
            {lastScan ? (
              <LastScan
                key={lastScan.scanId}
                scan={lastScan}
                onOpen={() => {
                  onOpenResult();
                }}
                onShowProjects={() => {
                  onOpenResult("projects");
                }}
                onShowChanges={() => {
                  onOpenResult("changes");
                }}
                onScan={onScan}
              />
            ) : (
              <p className="max-w-prose text-pretty">
                Scan a folder to see which folders and files take up its space. Scanning changes and
                deletes nothing.
              </p>
            )}
          </section>
        )}

        {/* Below each other, a line shows where the last scan ends and the volumes begin. */}
        <div className={cn("min-w-0", lastScan && "max-md:border-t max-md:pt-6")}>
          {reading && volumes.length === 0 && (
            <p className="max-w-prose text-pretty">
              ReclaimFS shows filesystems that are mounted from a disk or partition. Mount one, then
              refresh.
            </p>
          )}
          {volumes.length > 0 && <VolumeList volumes={volumes} busy={loading} />}
          {lastScan && (
            <div className={cn(volumes.length > 0 && "mt-8 border-t pt-6")}>
              <Largest key={lastScan.scanId} scan={lastScan} />
            </div>
          )}
        </div>

        {folders.length > 0 && (
          <div className="min-w-0 border-t pt-6">
            <ScannedFolders folders={folders} onScan={onScan} />
          </div>
        )}
      </div>

      <footer className="mt-auto flex flex-wrap items-end justify-between gap-x-8 gap-y-3 pt-6">
        <p className="max-w-prose text-sm text-muted-foreground">
          {volumes.some((volume) => (volume.capacity?.reservedBytes ?? 0) > 0) &&
            "Reserved space is free, but the filesystem holds it back. Your files cannot use it."}
        </p>
        <AppearanceChoice />
      </footer>
    </main>
  );
}

/** No sum of the free space: ZFS datasets share it, so adding it up would count it several times. */
function count(volumes: Volume[]): string {
  if (volumes.length === 0) return "No volumes found";
  return volumes.length === 1 ? "1 volume" : `${String(volumes.length)} volumes`;
}
