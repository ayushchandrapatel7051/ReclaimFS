import { useState, type ComponentProps } from "react";
import type { Capacity } from "@/bindings";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";
import { formatBytes, formatShare } from "@/lib/format";

/** Reserved comes last: a volume that fills up reaches it before the end of the device. */
const PARTS = ["used", "available", "reserved"] as const;
type Part = (typeof PARTS)[number];

const PART_COLOR: Record<Part, string> = {
  used: "bg-used",
  available: "bg-available",
  reserved: "bg-reserved",
};

/** The colour key that ties a figure to its segment of the meter. */
export function Swatch({ part }: { part: Part }) {
  return (
    <span
      aria-hidden
      className={`inline-block size-2.5 rounded-[3px] forced-color-adjust-none ${PART_COLOR[part]}`}
    />
  );
}

/**
 * Drops the description that the tooltip adds, because the value text already says the same. Setting
 * the attribute on the child of TooltipTrigger has no effect: Radix merges it with its own.
 */
function Meter(props: ComponentProps<"div">) {
  return <div role="meter" {...props} aria-describedby={undefined} />;
}

interface CapacityMeterProps {
  mountPoint: string;
  capacity: Capacity;
}

export function CapacityMeter({ mountPoint, capacity }: CapacityMeterProps) {
  // Distance from the left edge, so that the tooltip opens where the pointer is.
  const [pointer, setPointer] = useState<number>();

  const bytes = {
    used: capacity.usedBytes,
    available: capacity.availableBytes,
    reserved: capacity.reservedBytes,
  };
  const parts = PARTS.filter((part) => bytes[part] > 0).map((part) => ({
    part,
    bytes: bytes[part],
    percent: (bytes[part] / capacity.totalBytes) * 100,
    share: formatShare(bytes[part], capacity.totalBytes),
  }));

  return (
    <Tooltip>
      <TooltipTrigger asChild>
        <Meter
          tabIndex={0}
          aria-label={`Capacity of ${mountPoint}`}
          aria-valuemin={0}
          aria-valuemax={100}
          aria-valuenow={Math.round((capacity.usedBytes / capacity.totalBytes) * 100) || 0}
          aria-valuetext={parts
            .map(({ part, bytes, share }) => `${formatBytes(bytes)} ${part} (${share})`)
            .join(", ")}
          onPointerMove={(event) => {
            setPointer(event.clientX - event.currentTarget.getBoundingClientRect().left);
          }}
          onFocus={() => {
            setPointer(undefined);
          }}
          className="-mx-1 flex h-7 items-center gap-0.5 rounded-md px-1 -outline-offset-2 focus-visible:outline-2"
        >
          {parts.map(({ part, percent }) => (
            <div
              key={part}
              data-part={part}
              style={{ flexGrow: percent }}
              className={`h-2.5 min-w-1 basis-0 transition-[flex-grow] duration-300 first:rounded-l-full last:rounded-r-full forced-color-adjust-none motion-reduce:transition-none ${PART_COLOR[part]}`}
            />
          ))}
        </Meter>
      </TooltipTrigger>
      <TooltipContent align={pointer === undefined ? "center" : "start"} alignOffset={pointer ?? 0}>
        <ul className="grid grid-cols-[auto_auto_1fr] items-center gap-x-2 gap-y-0.5">
          {parts.map(({ part, bytes, share }) => (
            <li key={part} className="col-span-3 grid grid-cols-subgrid items-center">
              <span
                aria-hidden
                className={`h-0.5 w-3 forced-color-adjust-none ${PART_COLOR[part]}`}
              />
              <span className="text-right font-semibold">{share}</span>
              <span className="text-muted-foreground">
                {part}, {formatBytes(bytes)}
              </span>
            </li>
          ))}
        </ul>
      </TooltipContent>
    </Tooltip>
  );
}
