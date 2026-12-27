import { FolderSearch, HardDrive, RefreshCw, ShieldCheck } from "lucide-react";
import { useEffect, useRef, type ReactNode } from "react";
import type { ScanRoot, Volume } from "@/bindings";
import { Notice } from "@/components/notice";
import { Platter } from "@/components/sidebar";
import { Button } from "@/components/ui/button";
import { TrashNotice } from "@/features/cleanup/history-notice";
import { PickError } from "@/features/scan/pick-error";
import type { ResultTab } from "@/features/scan/result-page";
import type { FinishedScan } from "@/features/scan/scan";
import { usePickRoot } from "@/features/scan/use-pick-root";
import type { useVolumes } from "@/features/volumes/use-volumes";
import { VolumeList } from "@/features/volumes/volume-list";
import { formatTime } from "@/lib/format";
import { Largest } from "./largest";
import { LastScan } from "./last-scan";
import { ScannedFolders, useScannedFolders } from "./scanned-folders";

interface OverviewPageProps {
  lastScan: FinishedScan | null;
  onScan: (root: ScanRoot) => void;
  onOpenResult: (tab?: ResultTab) => void;
  onOpenCleanups: () => void;
  focus: OverviewFocus | null;
  volumes: ReturnType<typeof useVolumes>;
  volume?: Volume;
  appearanceChoice: ReactNode;
}

export type OverviewFocus = "heading" | "settings" | "cleanups";

export function OverviewPage({
  lastScan,
  onScan,
  onOpenResult,
  onOpenCleanups,
  focus,
  volumes: { reading, error, loading, refresh },
  volume,
  appearanceChoice,
}: OverviewPageProps) {
  const { pick, error: pickError } = usePickRoot(onScan);
  const heading = useRef<HTMLHeadingElement>(null);
  useEffect(() => {
    if (focus === "heading") heading.current?.focus();
  }, [focus]);

  const volumes = reading?.volumes ?? [];
  const folders = useScannedFolders(lastScan === null);

  let title = "Reading volumes…";
  if (reading) title = count(volumes);
  else if (error !== null) title = "Volumes could not be read";

  let status = "";
  if (loading && (reading || error !== null)) status = "Reading volumes…";
  else if (reading) status = `Read at ${formatTime(reading.takenAt)}`;

  const scanButton = (
    <Button onClick={pick}>
      <FolderSearch aria-hidden />
      Scan a folder
    </Button>
  );

  return (
    <main className="page">
      <div className="context-bar">
        <div className="flex min-w-0 flex-1 items-center gap-2">
          <HardDrive className="size-4 shrink-0" aria-hidden />
          <bdi className="truncate" title={lastScan?.report.root}>
            {lastScan?.report.root ?? "Local storage"}
          </bdi>
        </div>
        {appearanceChoice}
      </div>
      <div className="grid gap-(--space)">
        <header className="flex flex-wrap items-center justify-between gap-3 py-1">
          <div>
            <h1 ref={heading} tabIndex={-1} className="page-title">
              Storage overview
            </h1>
            <p className="mt-1.5 text-muted-foreground">
              {lastScan
                ? "Here’s how your storage is being used."
                : "Choose a folder to see how its space is used."}
            </p>
          </div>
          {lastScan && scanButton}
        </header>
        {pickError !== null && <PickError message={pickError} />}
        {error !== null && !loading && (
          <Notice role="alert">
            <p className="font-semibold">
              {reading
                ? "Refresh failed. These are the figures from the last successful reading."
                : "Refresh to try again."}
            </p>
            <p className="text-muted-foreground">The system reported: {error}</p>
          </Notice>
        )}

        <section aria-label="Last scan" className="min-w-0">
          {lastScan ? (
            <LastScan
              key={lastScan.scanId}
              scan={lastScan}
              volume={volume}
              onOpen={() => {
                onOpenResult();
              }}
              onShowProjects={() => {
                onOpenResult("projects");
              }}
              onShowChanges={() => {
                onOpenResult("changes");
              }}
              onShowDuplicates={() => {
                onOpenResult("duplicates");
              }}
              onShowLarge={() => {
                onOpenResult("large");
              }}
              onScan={onScan}
            />
          ) : (
            <div className="surface flex items-center justify-between gap-3 bg-linear-to-r from-popover to-secondary sm:px-8">
              <div className="py-3">
                <p className="mb-2 text-[11px] font-bold tracking-widest text-muted-foreground uppercase">
                  {folders.length ? "New scan" : "Your first scan"}
                </p>
                <h2 className="font-display text-[clamp(1.65rem,3.1vw,2.6rem)] leading-tight font-extrabold tracking-[-0.045em]">
                  Explore your storage
                </h2>
                <p className="mt-2 mb-5 max-w-[45ch] text-pretty text-muted-foreground">
                  {folders.length
                    ? "Scan another folder or revisit a previous scan below."
                    : "Scan a folder to see large files, projects and duplicates."}{" "}
                  Scanning changes and deletes nothing.
                </p>
                {scanButton}
              </div>
              <StorageStack />
            </div>
          )}
        </section>
        <TrashNotice onOpen={onOpenCleanups} />
        <section className="surface">
          <div className="mb-4 flex flex-wrap items-center justify-between gap-2">
            <div className="flex flex-wrap items-baseline gap-x-3">
              <h2 className="section-title">{title}</h2>
              <p role="status" className="text-xs text-muted-foreground">
                {status}
              </p>
            </div>
            <Button
              variant="ghost"
              size="sm"
              aria-disabled={loading}
              onClick={refresh}
              className="text-secondary-foreground aria-disabled:opacity-50"
            >
              <RefreshCw aria-hidden />
              Refresh
            </Button>
          </div>
          {reading && volumes.length === 0 && (
            <p className="max-w-prose text-pretty">
              ReclaimFS shows filesystems that are mounted from a disk or partition. Mount one, then
              refresh.
            </p>
          )}
          {volumes.length > 0 && <VolumeList volumes={volumes} busy={loading} />}
          {volumes.some((volume) => (volume.capacity?.reservedBytes ?? 0) > 0) && (
            <p className="mt-3 text-xs text-muted-foreground">
              Reserved space is free, but the filesystem holds it back. Your files cannot use it.
            </p>
          )}
        </section>
        {lastScan && <Largest scan={lastScan} />}
        {folders.length > 0 && <ScannedFolders folders={folders} onScan={onScan} />}
        <div className="flex gap-3 rounded-xl bg-secondary p-4">
          <ShieldCheck className="size-5 shrink-0 text-secondary-foreground" aria-hidden />
          <p className="text-[13px]">
            <strong className="mb-1 block text-sm text-secondary-foreground">
              Private by design
            </strong>
            Scans run locally. Nothing moves without your approval.
          </p>
        </div>
      </div>
    </main>
  );
}

function StorageStack() {
  return (
    <svg
      className="hidden w-[39%] max-w-[365px] shrink-0 sm:block"
      viewBox="0 0 380 265"
      aria-hidden
    >
      <ellipse cx="193" cy="205" rx="132" ry="40" fill="var(--primary)" opacity=".09" />
      {[2, 1, 0].map((i) => (
        <g key={i} transform={`translate(16 ${String(28 + 36 * i)})`}>
          <path d="M45 67v18q0 6 12 12l107 51q14 6 28 0l109-50q13-6 13-14V67Z" fill="var(--deep)" />
          <path
            d="m55 55 110-50q10-5 23 0l115 50q21 10 0 22l-113 51q-13 6-25 0L55 78Q32 66 55 55"
            fill="var(--harbor)"
          />
          <path
            d="m60 63 113-51a14 14 0 0 1 10 0l113 51q8 4 0 8l-113 51a14 14 0 0 1-10 0L60 71q-8-4 0-8"
            fill="white"
            opacity={i === 0 ? 0.15 : 0.35}
          />
          <circle cx="282" cy="98" r="3.6" fill="var(--foam)" />
          <path
            d="M65 91l68 32"
            stroke="white"
            strokeWidth="3"
            strokeLinecap="round"
            opacity=".6"
          />
        </g>
      ))}
      <g transform="matrix(2.1 1 -2.1 1 191 58)">
        <Platter />
      </g>
    </svg>
  );
}

/** ZFS datasets share free space, so it must never be added up. */
function count(volumes: Volume[]): string {
  if (volumes.length === 0) return "No volumes found";
  return volumes.length === 1 ? "1 volume" : `${String(volumes.length)} volumes`;
}
