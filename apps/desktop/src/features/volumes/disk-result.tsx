import { ChevronRight, HardDrive } from "lucide-react";
import { useState } from "react";
import type { History, PartitionReport, SnapshotId } from "@/bindings";
import { Name } from "@/components/name";
import { CompareChoice } from "@/features/explore/compare-choice";
import type { Location } from "@/features/explore/location";
import { momentOf } from "@/features/history/describe";
import { Treemap } from "@/features/treemap/treemap";
import { formatQuantity, formatSize } from "@/lib/format";

interface DiskOverviewProps {
  scanId: number;
  name: string;
  partitions: PartitionReport[];
  location: Location;
  onNavigate: (location: Location) => void;
  history: History | null;
  since: SnapshotId | null;
  onSince: (since: SnapshotId | null) => void;
  onGone: (snapshot: SnapshotId) => void;
  onBack: () => void;
}

export function DiskOverview({
  scanId,
  name,
  partitions,
  location,
  onNavigate,
  history,
  since,
  onSince,
  onGone,
  onBack,
}: DiskOverviewProps) {
  const [palette, setPalette] = useState<ReadonlyMap<number, number>>(new Map());
  const measured = partitions
    .filter((part) => part.status === "measured")
    .sort((a, b) => b.report.allocatedBytes - a.report.allocatedBytes);
  return (
    <>
      <CompareChoice history={history} since={since} onSince={onSince} className="mb-3 flex" />
      <div className="grid min-h-96 flex-1 grid-rows-[auto_minmax(18rem,1fr)] max-[48rem]:flex-none gap-(--space) min-[48rem]:grid-cols-[minmax(17rem,40%)_1fr] min-[48rem]:grid-rows-1">
        <section className="relative min-w-0 overflow-auto rounded-2xl border bg-popover py-4 pr-5.5 pl-3 max-[48rem]:max-h-72">
          <h2 className="section-title mb-2 pl-2">Mounted partitions</h2>
          {measured.map((one) => {
            const {
              root: path,
              complete,
              allocatedBytes,
              unreadableCount,
              excludedCount,
            } = one.report;
            const hue = palette.get(one.nodeId);
            return (
              <div key={one.nodeId} className="border-b last:border-0">
                <button
                  type="button"
                  onClick={() => {
                    onNavigate({ directory: one.nodeId, selected: null });
                  }}
                  data-active={location.selected?.child === one.nodeId}
                  className="flex min-h-16 w-full items-center gap-3 rounded-xl px-2 py-3 text-left hover:bg-muted focus-visible:outline-2 data-[active=true]:bg-secondary"
                >
                  <HardDrive
                    aria-hidden
                    className="size-5 shrink-0"
                    style={{
                      color: hue === undefined ? undefined : `var(--chart-${String(hue + 1)})`,
                    }}
                  />
                  <span className="min-w-0 flex-1">
                    <strong className="block wrap-anywhere">
                      <span className="sr-only">Open partition </span>
                      <Name text={path} />
                    </strong>
                    <span className="text-xs text-muted-foreground">
                      {formatQuantity(one.report.fileCount, "file")}
                    </span>
                  </span>
                  <strong className="text-right text-sm tabular-nums">
                    {formatSize(allocatedBytes, complete)}
                  </strong>
                  <ChevronRight className="size-4 shrink-0" aria-hidden />
                </button>
                {excludedCount > 0 && (
                  <p className="px-2 pb-2 text-xs text-muted-foreground">
                    {formatQuantity(excludedCount, "item")} excluded by settings
                  </p>
                )}
                {unreadableCount > 0 && (
                  <details className="px-2 pb-2 text-xs">
                    <summary className="cursor-pointer text-destructive">
                      {formatQuantity(unreadableCount, "folder")} could not be read
                    </summary>
                    {one.report.unreadable.map((folder, i) => (
                      <p key={i} className="mt-2 wrap-anywhere">
                        <Name text={folder.path} /> · {folder.reason}
                      </p>
                    ))}
                    {unreadableCount > one.report.unreadable.length && (
                      <p>Showing the first {one.report.unreadable.length}.</p>
                    )}
                  </details>
                )}
              </div>
            );
          })}
          {partitions.map(
            (one) =>
              one.status === "skipped" && (
                <div key={one.mountId} className="px-2 py-3 wrap-anywhere">
                  <strong>
                    <Name text={one.path} />
                  </strong>
                  <p className="mt-1 text-sm text-muted-foreground">Skipped · {one.reason}</p>
                </div>
              ),
          )}
        </section>
        <section className="flex min-h-0 min-w-0 flex-col rounded-2xl border bg-popover p-2">
          <h2 className="section-title px-2 pt-1 pb-2">Disk usage map</h2>
          <Treemap
            scanId={scanId}
            name={name}
            location={location}
            since={since}
            onPalette={setPalette}
            onNavigate={onNavigate}
            onUp={onBack}
            onGone={onGone}
            momentFor={(id) => {
              const snapshot = history?.snapshots.find((one) => one.id === id);
              return snapshot ? momentOf(snapshot) : "the earlier scan";
            }}
          />
        </section>
      </div>
      <p className="mt-3 shrink-0 rounded-xl bg-secondary px-4 py-3 text-[13px] text-secondary-foreground">
        Open a partition to explore its folders. The analysis tabs cover all scanned partitions.
      </p>
    </>
  );
}
