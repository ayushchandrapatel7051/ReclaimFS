import { HardDrive } from "lucide-react";
import type { ReactNode } from "react";
import type { CategoryTotal, ScanReport, Volume } from "@/bindings";
import { formatBytes, formatShare, formatSize } from "@/lib/format";
import { NAMES } from "./categories";

/** Decorative only. Every amount also appears in the accompanying text. */
function Ring({ parts }: { parts: { bytes: number; color: string }[] }) {
  const total = parts.reduce((sum, part) => sum + part.bytes, 0);
  if (!total) return null;
  return (
    <svg viewBox="0 0 100 100" className="absolute inset-0 size-full -rotate-90" aria-hidden>
      {parts.map(({ bytes, color }, index) => {
        const size = (bytes / total) * 100;
        const start =
          (parts.slice(0, index).reduce((sum, part) => sum + part.bytes, 0) / total) * 100;
        if (!size) return null;
        const gap = size === 100 ? 0 : Math.min(size * 0.1, 0.55);
        return (
          <circle
            key={color}
            cx="50"
            cy="50"
            r="45"
            pathLength="100"
            fill="none"
            stroke={color}
            strokeWidth="7.5"
            strokeDasharray={`${String(size - gap)} 100`}
            strokeDashoffset={-start}
          />
        );
      })}
    </svg>
  );
}

function Contours() {
  return (
    <svg
      viewBox="0 0 900 300"
      className="absolute inset-0 size-full"
      preserveAspectRatio="xMidYMid slice"
      fill="none"
      stroke="var(--foam)"
      aria-hidden
    >
      {Array.from({ length: 28 }, (_, i) => {
        const points = [
          -10,
          193 + i * 6,
          238,
          467 - i * 8,
          351,
          -94 + i * 11,
          571,
          95 + i * 6,
          793,
          96 + i * 6,
          960,
          -70 + i * 8,
        ];
        return (
          <path
            key={i}
            d={`M${points.slice(0, 2).join(" ")}C${points.slice(2, 8).join(" ")}S${points.slice(8).join(" ")}`}
            opacity={0.11 + i * 0.003}
          />
        );
      })}
    </svg>
  );
}

export function CapacityCard({ volume, actions }: { volume?: Volume; actions?: ReactNode }) {
  const capacity = volume?.capacity;
  const [amount, unit] = capacity ? formatBytes(capacity.availableBytes).split(" ") : [];
  const parts = capacity
    ? [
        { bytes: capacity.usedBytes, color: "var(--foam)", label: "Used" },
        { bytes: capacity.reservedBytes, color: "var(--sand)", label: "Reserved" },
        { bytes: capacity.availableBytes, color: "var(--sea)", label: "Available" },
      ]
    : [];
  return (
    <section className="relative isolate flex min-w-0 flex-wrap items-center justify-between gap-3 overflow-hidden rounded-2xl bg-(image:--dial) p-[clamp(18px,2.3vw,32px)] text-white forced-colors:border">
      <Contours />
      <div className="relative min-w-0 flex-1 basis-48">
        <h2 className="flex items-center gap-2 text-base font-bold">
          <HardDrive aria-hidden className="size-5 shrink-0" />
          <bdi className="truncate" title={volume?.mountPoint}>
            {volume?.mountPoint === "/"
              ? actions
                ? "System volume (/)"
                : "System (/)"
              : (volume?.mountPoint ?? "Volume capacity")}
          </bdi>
          {actions && (
            <span className="border-l border-white/30 pl-3 text-sm font-medium">
              {volume?.fileSystem}
              {volume?.readOnly && " · read-only"}
            </span>
          )}
        </h2>
        {capacity ? (
          <>
            <p className="mt-5 font-display text-xl font-bold tracking-tight">
              <span className="mr-1 text-[clamp(2.2rem,4vw,3.5rem)] leading-tight font-extrabold tracking-[-0.05em]">
                {amount}
              </span>{" "}
              {unit} available
            </p>
            <p className="mt-1.5">
              {formatBytes(capacity.usedBytes)} used of {formatBytes(capacity.totalBytes)}
            </p>
            {!actions && (
              <div className="mt-5 flex flex-wrap gap-x-4 gap-y-1 text-xs">
                {parts.map(({ color, label, bytes }) => (
                  <span
                    key={label}
                    className="flex items-center gap-1.5"
                    title={formatBytes(bytes)}
                  >
                    <span className="size-2.5 rounded-full" style={{ backgroundColor: color }} />
                    {label}
                  </span>
                ))}
              </div>
            )}
          </>
        ) : (
          <p className="mt-5 text-xl font-semibold">Size unknown</p>
        )}
        {actions && volume?.problem && <p className="mt-2 wrap-anywhere">{volume.problem}</p>}
        {actions && <div className="mt-5">{actions}</div>}
      </div>
      {capacity && capacity.totalBytes > 0 && (
        <div className="relative grid aspect-square w-[34%] min-w-28 max-w-52 place-content-center text-center">
          <Ring parts={parts} />
          <strong className="font-display text-[clamp(1.5rem,2.6vw,2.5rem)] font-extrabold tracking-tight">
            {formatShare(capacity.usedBytes, capacity.totalBytes)}
          </strong>
          <span className="text-xs">Used</span>
        </div>
      )}
      {actions && capacity && (
        <dl className="relative grid min-w-48 divide-y divide-white/20 text-[13px] min-[76rem]:ml-6 max-[70rem]:w-full max-[70rem]:grid-cols-3 max-[70rem]:divide-none">
          {parts.map(({ color, label, bytes }) => (
            <div
              key={label}
              className="flex flex-wrap items-center justify-between gap-x-2 py-3 max-[70rem]:flex-col max-[70rem]:gap-1 max-[70rem]:py-0"
            >
              <dt className="flex items-center gap-2">
                <span className="size-2.5 rounded-full" style={{ backgroundColor: color }} />
                {label}
              </dt>
              <dd className="font-semibold">{formatBytes(bytes)}</dd>
            </div>
          ))}
        </dl>
      )}
    </section>
  );
}

export function SpaceBreakdown({
  categories,
  report,
}: {
  categories: CategoryTotal[];
  report: ScanReport;
}) {
  if (!categories.length) return null;
  const parts = categories.map(({ category, allocatedBytes, complete }, i) => ({
    label: NAMES[category],
    bytes: allocatedBytes,
    complete,
    color: `var(--chart-${String(i + 1)})`,
  }));
  return (
    <section className="surface">
      <h2 className="section-title">Space by category</h2>
      <div className="mt-4 flex flex-wrap items-center gap-5">
        <div className="relative mx-auto grid aspect-square w-[40%] min-w-36 max-w-48 place-content-center text-center">
          <Ring parts={parts} />
          <strong className="font-display text-lg font-extrabold tracking-tight">
            {formatBytes(report.allocatedBytes)}
          </strong>
          <span className="text-xs text-muted-foreground">
            {report.complete ? "Scanned" : "Partial scan"}
          </span>
        </div>
        <dl className="min-w-0 flex-1 basis-44 divide-y text-[13px]">
          {parts.map(({ label, color, bytes, complete }) => (
            <div key={label} className="flex flex-wrap items-center justify-between gap-x-2 py-2">
              <dt className="flex items-center gap-2">
                <span className="size-2.5 rounded-full" style={{ backgroundColor: color }} />
                {label}
              </dt>
              <dd className="font-semibold">{formatSize(bytes, complete)}</dd>
            </div>
          ))}
        </dl>
      </div>
    </section>
  );
}
