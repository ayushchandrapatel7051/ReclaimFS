import { CircleAlert, FolderSearch, RefreshCw } from "lucide-react";
import { useEffect, useRef } from "react";
import { Button } from "@/components/ui/button";
import { PickError } from "@/features/scan/pick-error";
import type { ScanRoot } from "@/features/scan/scan";
import { usePickRoot } from "@/features/scan/use-pick-root";
import { formatBytes } from "@/lib/format";
import { CapacityMeter, Swatch } from "./capacity-meter";
import { useVolumes } from "./use-volumes";
import type { Volume } from "./volume";

interface VolumesViewProps {
  onScan: (root: ScanRoot) => void;
  /** Set when the user comes back from another view, whose focused control is gone. */
  focusHeading: boolean;
}

export function VolumesView({ onScan, focusHeading }: VolumesViewProps) {
  const { pick, error: pickError } = usePickRoot(onScan);
  const heading = useRef<HTMLHeadingElement>(null);
  useEffect(() => {
    if (focusHeading) heading.current?.focus();
  }, [focusHeading]);
  const { reading, error, loading, refresh } = useVolumes();
  const volumes = reading?.volumes ?? [];

  let title = "Reading volumes…";
  if (reading) title = count(volumes);
  else if (error !== null) title = "Volumes could not be read";

  let status = "";
  if (loading && (reading || error !== null)) status = "Reading volumes…";
  else if (reading) status = `Read at ${reading.takenAt.toLocaleTimeString()}`;

  return (
    <main className="mx-auto max-w-5xl px-6 py-8 sm:px-10 sm:py-10">
      <header className="flex flex-wrap items-start justify-between gap-x-8 gap-y-4">
        <div>
          <h1
            ref={heading}
            tabIndex={-1}
            className="text-3xl font-bold tracking-tight text-balance outline-none"
          >
            {title}
          </h1>
          <p role="status" className="mt-1 min-h-6 text-muted-foreground">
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
        </div>
      </header>

      {pickError !== null && <PickError message={pickError} />}

      {/* Hidden while a new attempt runs, so that a second failure is announced again. */}
      {error !== null && !loading && (
        <div role="alert" className="mt-4 flex gap-3">
          <CircleAlert aria-hidden className="mt-0.5 size-5 shrink-0 text-destructive" />
          <div className="max-w-prose">
            <p className="font-semibold">
              {reading
                ? "Refresh failed. These are the figures from the last successful reading."
                : "Refresh to try again."}
            </p>
            <p className="wrap-anywhere text-muted-foreground">The system reported: {error}</p>
          </div>
        </div>
      )}

      {reading && volumes.length === 0 && (
        <p className="mt-6 max-w-prose text-pretty">
          ReclaimFS shows filesystems that are mounted from a disk or partition. Mount one, then
          refresh.
        </p>
      )}

      {volumes.length > 0 && (
        <ul
          // Safari drops the list role from lists without markers.
          role="list"
          aria-label="Volumes"
          aria-busy={loading}
          className="mt-8 space-y-8 transition-opacity delay-150 aria-busy:opacity-60"
        >
          {volumes.map((volume) => (
            <VolumeItem key={volume.mountPoint} volume={volume} />
          ))}
        </ul>
      )}

      {volumes.some((volume) => volume.reservedBytes > 0) && (
        <p className="mt-10 max-w-prose text-sm text-balance text-muted-foreground">
          Reserved space is free, but the filesystem holds it back. Your files cannot use it.
        </p>
      )}
    </main>
  );
}

function VolumeItem({ volume }: { volume: Volume }) {
  return (
    <li>
      <div className="flex flex-wrap items-baseline justify-between gap-x-8">
        <div className="flex min-w-0 flex-wrap items-baseline gap-x-3">
          <h2 className="text-xl font-semibold wrap-anywhere">{volume.mountPoint}</h2>
          <p className="wrap-anywhere text-muted-foreground">
            {volume.device}, {volume.fileSystem}
            {volume.readOnly && ", read-only"}
          </p>
        </div>
        <p className="whitespace-nowrap">
          <Swatch part="available" />{" "}
          <span className="text-xl font-semibold">{formatBytes(volume.availableBytes)}</span>{" "}
          available
        </p>
      </div>
      <CapacityMeter volume={volume} />
      <div className="flex flex-wrap justify-between gap-x-8 text-muted-foreground">
        <p>
          <Swatch part="used" /> {formatBytes(volume.usedBytes)} used of{" "}
          {formatBytes(volume.totalBytes)}
        </p>
        {volume.reservedBytes > 0 && (
          <p>
            <Swatch part="reserved" /> {formatBytes(volume.reservedBytes)} reserved
          </p>
        )}
      </div>
    </li>
  );
}

/** No sum of the free space: ZFS datasets share it, so adding it up would count it several times. */
function count(volumes: Volume[]): string {
  if (volumes.length === 0) return "No volumes found";
  return volumes.length === 1 ? "1 volume" : `${String(volumes.length)} volumes`;
}
