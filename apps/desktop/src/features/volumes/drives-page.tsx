import {
  ArrowRight,
  FolderOpen,
  FolderSearch,
  HardDrive,
  LayoutGrid,
  RefreshCw,
  ScanLine,
} from "lucide-react";
import { useEffect, useRef, type ReactNode } from "react";
import type { Drive, ScanRoot } from "@/bindings";
import { Name } from "@/components/name";
import { Notice } from "@/components/notice";
import { Button } from "@/components/ui/button";
import { CapacityCard } from "@/features/overview/usage";
import { PickError } from "@/features/scan/pick-error";
import type { FinishedScan } from "@/features/scan/scan";
import { usePickRoot } from "@/features/scan/use-pick-root";
import {
  formatBytes,
  formatQuantity,
  formatShare,
  formatSize,
  lastPart,
  visible,
} from "@/lib/format";
import { CapacityMeter } from "./capacity-meter";
import type { useVolumes } from "./use-volumes";

interface DrivesProps {
  volumes: ReturnType<typeof useVolumes>;
  onBrowse: (drive: Drive) => void;
  onScan: (root: ScanRoot) => void;
  lastScan: FinishedScan | null;
  onResult: () => void;
  appearanceChoice: ReactNode;
}

export function DrivesPage({
  volumes,
  onBrowse,
  onScan,
  lastScan,
  onResult,
  appearanceChoice,
}: DrivesProps) {
  const heading = useRef<HTMLHeadingElement>(null);
  useEffect(() => {
    heading.current?.focus();
  }, []);
  const { pick, error: pickError } = usePickRoot(onScan);
  const { reading, loading, error, refresh } = volumes;
  const disks = reading?.volumes ?? [];
  const system = disks.find((drive) => drive.mountPoint === "/");
  const others = disks.filter((drive) => drive !== system);

  const groups = new Map<number, ScanRoot>();
  for (const drive of disks) {
    if (drive.disk) groups.set(drive.disk.id, drive.disk);
  }
  const last = lastScan?.partitions || lastScan?.drive ? lastScan : null;

  function actions(drive: Drive) {
    const hero = drive === system;
    return (
      <div className="flex flex-wrap gap-2.5">
        <Button
          variant="outline"
          aria-label={`Browse ${visible(drive.mountPoint)}`}
          className={
            hero
              ? "border-white/50 bg-black/10 hover:bg-white/15 hover:text-white focus-visible:ring-white"
              : ""
          }
          onClick={() => {
            onBrowse(drive);
          }}
        >
          <FolderOpen aria-hidden /> Browse
        </Button>
        <Button
          aria-label={`Scan volume ${visible(drive.mountPoint)}`}
          className={
            hero ? "bg-white text-(--deep) hover:bg-white/90 focus-visible:ring-white" : ""
          }
          onClick={() => {
            onScan(drive.root);
          }}
        >
          <ScanLine aria-hidden /> Scan volume
        </Button>
      </div>
    );
  }

  return (
    <main className="page">
      <div className="context-bar">
        <p role="status" className="flex items-center gap-2">
          <HardDrive aria-hidden className="size-4" />
          {loading
            ? "Reading volumes…"
            : reading
              ? formatQuantity(disks.length, "mounted volume")
              : "Volumes unavailable"}
        </p>
        {appearanceChoice}
      </div>
      <div className="grid gap-(--space)">
        <header className="flex flex-wrap items-center justify-between gap-3 py-1">
          <div>
            <h1 className="page-title" tabIndex={-1} ref={heading}>
              Disks &amp; drives
            </h1>
            <p className="mt-1.5 text-muted-foreground">
              Browse files or measure space across one or more mounted volumes.
            </p>
          </div>
          <Button variant="outline" onClick={pick}>
            <FolderSearch aria-hidden /> Scan a folder
          </Button>
        </header>
        {pickError !== null && <PickError message={pickError} />}
        {error !== null && !loading && (
          <Notice role="alert">
            {reading && (
              <p>Refresh failed. These are the figures from the last successful reading.</p>
            )}
            {error}
          </Notice>
        )}
        {[...groups.values()].map((disk) => {
          const parts = disks.filter((d) => d.disk?.id === disk.id);
          return (
            <section
              key={disk.id}
              className="flex flex-wrap items-center justify-between gap-3 rounded-2xl border border-primary/30 bg-secondary px-5 py-4 text-secondary-foreground"
            >
              <div className="min-w-0 flex-1 basis-64">
                <h2 className="section-title flex items-center gap-2">
                  <HardDrive aria-hidden className="size-5" /> <Name text={disk.path} /> ·{" "}
                  {formatQuantity(parts.length, "mounted partition")}
                </h2>
                <p className="mt-1 text-[13px] wrap-anywhere">
                  {parts.map((d) => visible(d.diskMountPoint ?? d.mountPoint)).join(" · ")}
                </p>
              </div>
              <Button
                onClick={() => {
                  onScan(disk);
                }}
                aria-label={`Scan entire disk ${visible(disk.path)}`}
              >
                <ScanLine aria-hidden /> Scan entire disk
              </Button>
            </section>
          );
        })}
        {system && <CapacityCard volume={system} actions={actions(system)} />}
        <section>
          <div className="mb-2.5 flex items-center justify-between">
            <h2 className="section-title">{system ? "Other volumes" : "Mounted volumes"}</h2>
            <Button size="sm" variant="ghost" onClick={refresh} disabled={loading}>
              <RefreshCw aria-hidden /> Refresh
            </Button>
          </div>
          {reading && !others.length && (
            <p className="text-muted-foreground">
              {system
                ? "No other local volumes are mounted."
                : "No mounted local volumes found. You can still scan a folder."}
            </p>
          )}
          {others.length > 0 && (
            <ul role="list" className="divide-y rounded-2xl border bg-popover">
              {others.map((drive) => {
                const { capacity, mountPoint } = drive;
                return (
                  <li
                    key={drive.root.id}
                    className="flex flex-wrap items-center gap-x-8 gap-y-3 p-5 min-[76rem]:px-6"
                  >
                    <div className="flex min-w-0 flex-1 basis-44 items-center gap-3">
                      <span className="icon-box">
                        <HardDrive aria-hidden />
                      </span>
                      <div className="min-w-0 wrap-anywhere">
                        <h3 className="font-display text-base font-extrabold">
                          <Name text={lastPart(mountPoint)} />
                        </h3>
                        <p className="text-[13px] text-muted-foreground">
                          <Name text={mountPoint} /> · {drive.fileSystem}
                          {drive.readOnly && " · read-only"}
                        </p>
                      </div>
                    </div>
                    <div className="min-w-0 flex-[1.5] basis-56 text-[13px]">
                      {capacity ? (
                        <>
                          <div className="flex flex-wrap justify-between gap-x-3">
                            <strong className="font-semibold">
                              {formatBytes(capacity.availableBytes)} available
                            </strong>
                            <span className="text-muted-foreground">
                              {formatShare(capacity.usedBytes, capacity.totalBytes)} used
                            </span>
                          </div>
                          <CapacityMeter capacity={capacity} mountPoint={mountPoint} />
                          <p className="text-xs text-muted-foreground">
                            {formatBytes(capacity.usedBytes)} used of{" "}
                            {formatBytes(capacity.totalBytes)}
                          </p>
                        </>
                      ) : (
                        <>
                          <strong>Size unknown</strong>
                          <p className="wrap-anywhere text-muted-foreground">{drive.problem}</p>
                        </>
                      )}
                    </div>
                    {actions(drive)}
                  </li>
                );
              })}
            </ul>
          )}
        </section>
        {last && (
          <section className="surface flex flex-wrap items-center gap-4">
            <span className="icon-box">
              <LayoutGrid aria-hidden />
            </span>
            <div className="min-w-0 flex-1 basis-60 wrap-anywhere">
              <h2 className="font-display text-base font-extrabold">
                Latest disk scan · <Name text={last.root.path} />
              </h2>
              <p className="mt-1 text-[13px] text-muted-foreground">
                {formatSize(last.report.allocatedBytes, last.report.complete)} measured ·{" "}
                {formatQuantity(last.report.fileCount, "file")}
                {last.report.unreadableCount > 0 &&
                  ` · ${formatQuantity(last.report.unreadableCount, "folder")} could not be read`}
              </p>
            </div>
            <Button
              variant="outline"
              onClick={() => {
                onResult();
              }}
            >
              Open result <ArrowRight aria-hidden />
            </Button>
          </section>
        )}
      </div>
    </main>
  );
}
