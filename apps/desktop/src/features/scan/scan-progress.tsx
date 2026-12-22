import type { Progress } from "@/bindings";
import { formatBytes, formatCount } from "@/lib/format";

/** `progress` is `null` until the first report arrives. */
export function ScanProgress({ progress }: { progress: Progress | null }) {
  // Rounded down, so that the bar is never full before the scan is.
  const fraction = progress?.fraction ?? null;
  const percent = fraction === null ? null : Math.floor(Math.min(fraction, 1) * 100);

  return (
    <div className="mt-8">
      <div
        role="progressbar"
        aria-label="Scan progress"
        aria-valuemin={0}
        aria-valuemax={100}
        aria-valuenow={percent ?? undefined}
        className="h-3 overflow-hidden rounded-full bg-muted forced-colors:border"
      >
        {percent === null ? (
          // Without motion, a faint full bar, so that it does not read as a share.
          <div className="h-full w-2/5 animate-sweep rounded-full bg-used forced-color-adjust-none motion-reduce:w-full motion-reduce:animate-none motion-reduce:opacity-40" />
        ) : (
          <div
            style={{ width: `${String(percent)}%` }}
            className="h-full rounded-full bg-used transition-[width] duration-300 forced-color-adjust-none motion-reduce:transition-none"
          />
        )}
      </div>

      {progress ? (
        <>
          <div className="mt-3 flex flex-wrap items-baseline justify-between gap-x-8 tabular-nums">
            <p>
              <span className="text-xl font-semibold">{formatCount(progress.entries)}</span>{" "}
              {progress.entries === 1 ? "item" : "items"} found
              {percent !== null && <span className="text-muted-foreground">, {percent}%</span>}
            </p>
            <p>
              <span className="text-xl font-semibold">{formatBytes(progress.allocatedBytes)}</span>{" "}
              used so far
            </p>
          </div>
          {/* One line, cut at the start: the end of a path is the part that changes. */}
          <p dir="rtl" className="mt-4 truncate text-left text-sm text-muted-foreground">
            <bdi dir="ltr">{progress.currentDirectory}</bdi>
          </p>
        </>
      ) : (
        <p className="mt-3 text-muted-foreground">Starting…</p>
      )}
    </div>
  );
}
