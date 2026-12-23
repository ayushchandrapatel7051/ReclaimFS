import type { SearchProgress } from "@/bindings";
import { formatBytes, formatCount, formatQuantity } from "@/lib/format";

/** What a search is doing, in one or two words. `null` is the time before its first report. */
export function stepName(progress: SearchProgress | null): string {
  if (progress === null) return "Preparing";
  return progress.step === "comparing" ? "Comparing files" : "Reading files";
}

/** The bar and the words of a running search. */
export function Progress({ progress }: { progress: SearchProgress | null }) {
  const fraction = share(progress);
  // Rounded down, so that the bar is never full before the step is.
  const percent = fraction === null ? null : Math.floor(Math.min(fraction, 1) * 100);

  return (
    <div>
      <div
        role="progressbar"
        aria-label="Search progress"
        aria-valuemin={0}
        aria-valuemax={100}
        aria-valuenow={percent ?? undefined}
        aria-valuetext={
          percent === null ? "Preparing" : `${stepName(progress)}, ${String(percent)}%`
        }
        className="h-3 overflow-hidden rounded-full bg-muted forced-colors:border"
      >
        {percent === null ? (
          // Without motion, a faint full bar, so that it does not read as a share.
          <div className="h-full w-2/5 animate-sweep rounded-full bg-used forced-color-adjust-none motion-reduce:w-full motion-reduce:animate-none motion-reduce:opacity-40" />
        ) : (
          <div
            // A new step starts at nothing, without running backwards.
            key={progress?.step}
            style={{ width: `${String(percent)}%` }}
            className="h-full rounded-full bg-used transition-[width] duration-300 forced-color-adjust-none motion-reduce:transition-none"
          />
        )}
      </div>
      <p className="mt-2 text-pretty tabular-nums">
        <span className="font-semibold">{stepName(progress)}…</span>{" "}
        <span className="text-muted-foreground">{detail(progress)}</span>
      </p>
    </div>
  );
}

function share(progress: SearchProgress | null): number | null {
  if (progress === null) return null;
  const { step, doneFiles, totalFiles, doneBytes, totalBytes } = progress;
  const [done, total] = step === "comparing" ? [doneFiles, totalFiles] : [doneBytes, totalBytes];
  return total > 0 ? done / total : null;
}

function detail(progress: SearchProgress | null): string {
  if (progress === null) return "Folders of programs are recognised first.";
  const { step, doneFiles, totalFiles, doneBytes, totalBytes } = progress;
  return step === "comparing"
    ? `${formatCount(doneFiles)} of ${formatQuantity(totalFiles, "file")}`
    : `${formatBytes(doneBytes)} of ${formatBytes(totalBytes)}`;
}
