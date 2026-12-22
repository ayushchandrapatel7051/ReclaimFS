import type { Capacity, Volume } from "@/bindings";
import { formatBytes } from "@/lib/format";
import { CapacityMeter, Swatch } from "./capacity-meter";

export function VolumeList({ volumes, busy }: { volumes: Volume[]; busy: boolean }) {
  return (
    <ul
      // Safari drops the list role from lists without markers.
      role="list"
      aria-label="Volumes"
      aria-busy={busy}
      className="space-y-6 transition-opacity delay-150 aria-busy:opacity-60"
    >
      {volumes.map((volume) => (
        <VolumeItem key={volume.mountPoint} volume={volume} />
      ))}
    </ul>
  );
}

function VolumeItem({ volume }: { volume: Volume }) {
  return (
    <li>
      <div className="flex flex-wrap items-baseline justify-between gap-x-4">
        <h2 className="min-w-0 text-lg font-semibold wrap-anywhere">{volume.mountPoint}</h2>
        {volume.capacity ? (
          <p className="ml-auto whitespace-nowrap">
            <Swatch part="available" />{" "}
            <span className="text-lg font-semibold">
              {formatBytes(volume.capacity.availableBytes)}
            </span>{" "}
            available
          </p>
        ) : (
          <p className="ml-auto text-lg font-semibold">Size unknown</p>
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
