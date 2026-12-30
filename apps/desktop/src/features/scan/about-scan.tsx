import { useId, type ReactNode } from "react";
import type { ScanReport, VolumeUsage } from "@/bindings";
import {
  formatBytes,
  formatCount,
  formatDateTime,
  formatDuration,
  formatQuantity,
  formatSize,
} from "@/lib/format";
import type { FinishedScan } from "./scan";

/** How the figures of a result came about, and what they leave out. */
export function AboutScan({ scan }: { scan: FinishedScan }) {
  const { report, finishedAt } = scan;

  return (
    <div className="grid gap-(--space) pb-4 min-[72rem]:grid-cols-2">
      <Section title="The scan">
        <Facts
          facts={[
            [scan.partitions ? "Disk" : "Folder", report.root],
            ["Finished", formatDateTime(finishedAt)],
            ["Took", formatDuration(report.elapsedMs)],
          ]}
        />
      </Section>

      <Section title="Size">
        <Facts
          facts={[
            ["Space used on disk", formatSize(report.allocatedBytes, report.complete)],
            ["Length of all files added up", formatSize(report.apparentBytes, report.complete)],
          ]}
        />
        <p className="mt-2 text-pretty text-muted-foreground">
          The two can differ. A file with long empty stretches, such as a virtual disk, takes less
          space than its length. Many small files take more, because the disk hands out space in
          blocks.
        </p>
      </Section>

      {scan.partitions && (
        <Section title="Mounted partitions">
          <Facts
            facts={scan.partitions.map((part) =>
              part.status === "measured"
                ? [part.report.root, formatSize(part.report.allocatedBytes, part.report.complete)]
                : [part.path, `Skipped · ${part.reason}`],
            )}
          />
          <p className="mt-2 text-muted-foreground">
            Analysis covers the measured partitions. Scan a volume separately for cleanup.
          </p>
        </Section>
      )}
      {report.excludedCount > 0 && (
        <Section title="Left out by your settings">
          <p className="text-pretty">
            {report.excludedCount === 1
              ? "1 file or folder was left out because of the settings. Its size is not known."
              : `${formatCount(report.excludedCount)} files and folders were left out because of the settings. Their size is not known.`}
          </p>
        </Section>
      )}

      {report.volume && <Volume report={report} volume={report.volume} />}
      {scan.drive && !report.volume && (
        <Section title="Compared with the volume">
          <p>
            A comparison needs a reading for the whole filesystem. This mount may expose only part
            of it, or the system could not report its usage during the scan.
          </p>
        </Section>
      )}

      {report.unreadableCount > 0 && <Unreadable report={report} />}

      {report.vanishedCount > 0 && (
        <p className="text-pretty text-muted-foreground">
          {formatQuantity(report.vanishedCount, "item")} disappeared while the scan ran. That is
          normal on a computer in use.
        </p>
      )}
    </div>
  );
}

function Section({ title, children }: { title: string; children: ReactNode }) {
  const id = useId();
  return (
    <section aria-labelledby={id} className="surface">
      <h2 id={id} className="section-title mb-3">
        {title}
      </h2>
      {children}
    </section>
  );
}

function Facts({ facts }: { facts: [string, string][] }) {
  return (
    <dl className="grid gap-x-6 sm:grid-cols-[auto_1fr]">
      {facts.map(([label, value]) => (
        <div key={label} className="col-span-full grid grid-cols-subgrid not-sm:mb-1">
          <dt className="text-muted-foreground">{label}</dt>
          <dd className="font-semibold wrap-anywhere tabular-nums">{value}</dd>
        </div>
      ))}
    </dl>
  );
}

function Volume({ report, volume }: { report: ScanReport; volume: VolumeUsage }) {
  const { usedBytes, missingBytes } = volume;

  return (
    <Section title="Compared with the volume">
      <p className="text-pretty">The volume has {formatBytes(usedBytes)} in use.</p>
      {missingBytes === null ? (
        <p className="mt-2 text-pretty">
          The scan found more than that. This can happen when copies of a file share their space:
          each copy is counted by the scan, but the space is used once.
        </p>
      ) : missingBytes === 0 ? (
        <p className="mt-2">The scan found all of it.</p>
      ) : (
        <>
          <p className="mt-2 text-pretty">
            The scan did not find <span className="font-semibold">{formatBytes(missingBytes)}</span>{" "}
            of it.
          </p>
          <h3 className="mt-4 font-semibold">What is known</h3>
          <p className="text-pretty">
            {report.unreadableCount > 0
              ? `${formatQuantity(report.unreadableCount, "folder")} could not be read. ${report.unreadableCount === 1 ? "Its" : "Their"} contents are part of the space that was not found.`
              : report.excludedCount > 0
                ? "Every folder that was scanned could be read."
                : "Every folder could be read."}
          </p>
          {report.excludedCount > 0 && (
            <p className="text-pretty">
              What your settings left out is not counted, so it can be part of this space.
            </p>
          )}
          <h3 className="mt-4 font-semibold">Other possible reasons</h3>
          <p className="text-muted-foreground">ReclaimFS has not checked these.</p>
          <ul className="mt-1 list-disc space-y-1 pl-5">
            <li>
              Deleted files that a program still has open. Their space is freed when the program
              closes them.
            </li>
            <li>
              Snapshots: earlier states that filesystems such as Btrfs, ZFS or LVM keep, including
              files deleted since.
            </li>
            <li>Files hidden in a folder because another disk is now mounted on that folder.</li>
          </ul>
        </>
      )}
    </Section>
  );
}

function Unreadable({ report }: { report: ScanReport }) {
  const { unreadable, unreadableCount } = report;
  const more = unreadableCount - unreadable.length;

  return (
    <Section title="Folders that could not be read">
      <p className="text-pretty">
        Their contents are not counted, so the real size is larger than shown.
      </p>
      <ul role="list" aria-label="Unreadable folders" className="mt-3 space-y-2 text-sm">
        {unreadable.map((folder, index) => (
          // Two names can look the same once bytes that are not valid UTF-8 are replaced.
          <li key={index} className="wrap-anywhere">
            {folder.path}
            <span className="block text-muted-foreground">{folder.reason}</span>
          </li>
        ))}
      </ul>
      {more > 0 && <p className="mt-2 text-sm font-semibold">And {formatCount(more)} more.</p>}
    </Section>
  );
}
