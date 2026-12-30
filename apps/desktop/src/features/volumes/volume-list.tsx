import { HardDrive } from "lucide-react";
import type { Capacity, Drive, Volume } from "@/bindings";
import { formatBytes } from "@/lib/format";
import { CapacityMeter, Swatch } from "./capacity-meter";

export function VolumeList({ volumes, busy }: { volumes: Drive[]; busy: boolean }) {
  return (
    <ul
      // Safari drops the list role from lists without markers.
      role="list"
      aria-label="Volumes"
      aria-busy={busy}
      className="divide-y transition-opacity delay-150 aria-busy:opacity-60"
    >
      {volumes.map((volume) => (
        <VolumeItem key={volume.root.id} volume={volume} />
      ))}
    </ul>
  );
}

function VolumeItem({ volume }: { volume: Volume }) {
  return (
    <li className="py-4 first:pt-0 last:pb-0">
      <div className="flex flex-wrap items-baseline justify-between gap-x-4">
        <h3 className="flex min-w-0 items-center gap-2 font-bold wrap-anywhere">
          <HardDrive aria-hidden className="size-5 shrink-0" />
          <bdi>{volume.mountPoint}</bdi>
        </h3>
        {volume.capacity ? (
          <p className="ml-auto whitespace-nowrap">
            <Swatch part="available" />{" "}
            <span className="font-semibold">{formatBytes(volume.capacity.availableBytes)}</span>{" "}
            available
          </p>
        ) : (
          <p className="ml-auto font-semibold">Size unknown</p>
        )}
      </div>
      <p className="text-sm wrap-anywhere text-muted-foreground">
        {volume.device}, {volume.fileSystem}
        {volume.readOnly && ", read-only"}
      </p>
      {volume.capacity ? (
        <Usage mountPoint={volume.mountPoint} capacity={volume.capacity} />
      ) : (
        <p className="text-sm wrap-anywhere text-muted-foreground">
          The system reported: {volume.problem}
        </p>
      )}
    </li>
  );
}

function Usage({ mountPoint, capacity }: { mountPoint: string; capacity: Capacity }) {
  return (
    <>
      <CapacityMeter mountPoint={mountPoint} capacity={capacity} />
      <div className="flex flex-wrap justify-between gap-x-4 text-sm text-muted-foreground">
        <p>
          <Swatch part="used" /> {formatBytes(capacity.usedBytes)} used of{" "}
          {formatBytes(capacity.totalBytes)}
        </p>
        {capacity.reservedBytes > 0 && (
          <p>
            <Swatch part="reserved" /> {formatBytes(capacity.reservedBytes)} reserved
          </p>
        )}
      </div>
    </>
  );
}
