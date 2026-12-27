import { useId } from "react";
import type { Category, CategoryTotal, Reclaimable } from "@/bindings";
import { bytesOf, formatReclaimable } from "@/features/projects/describe";
import { formatShare, formatSize } from "@/lib/format";

export const NAMES: Record<Category, string> = {
  applications: "Applications",
  development: "Development",
  aiModels: "AI models",
  containers: "Containers",
  downloads: "Downloads",
  caches: "Caches",
  documents: "Documents",
  media: "Media",
  trash: "Trash",
  other: "Other",
};

/** The colour key that ties the words to the marked part of a bar. */
function Freeable() {
  return (
    <span
      aria-hidden
      className="inline-block size-2.5 rounded-[3px] bg-freeable forced-color-adjust-none forced-colors:bg-[Highlight]"
    />
  );
}

/** The scanned folder by what it is used for, as bars on one scale. */
export function Categories({ categories }: { categories: CategoryTotal[] }) {
  const id = useId();
  const total = categories.reduce((sum, { allocatedBytes }) => sum + allocatedBytes, 0);
  const largest = Math.max(...categories.map(({ allocatedBytes }) => allocatedBytes));
  const marked = categories.some(({ reclaimable }) => bytesOf(reclaimable) > 0);

  return (
    <section aria-labelledby={id} className="surface">
      <h2 id={id} className="section-title mb-2">
        What the space is used for
      </h2>
      {categories.length === 0 && <p>Nothing in the folder takes up space.</p>}
      {marked && (
        <p className="text-sm text-pretty text-muted-foreground">
          The part of a bar marked <Freeable /> can be freed, some of it only after a look.
        </p>
      )}
      <ul role="list" aria-labelledby={id} className="mt-3 space-y-3">
        {categories.map(({ category, allocatedBytes, complete, reclaimable }) => {
          const free = Math.min(bytesOf(reclaimable), allocatedBytes);
          return (
            <li key={category}>
              <p className="flex justify-between gap-x-4">
                <span className="min-w-0 font-semibold">{NAMES[category]}</span>{" "}
                <span className="whitespace-nowrap tabular-nums">
                  {formatSize(allocatedBytes, complete)}
                </span>
              </p>
              <div
                aria-hidden
                style={{ width: `${String((allocatedBytes / largest) * 100)}%` }}
                className="my-0.5 flex h-3 min-w-2 gap-0.5"
              >
                {[
                  { part: "kept", bytes: allocatedBytes - free, color: "bg-used" },
                  {
                    part: "freeable",
                    bytes: free,
                    color: "bg-freeable forced-colors:bg-[Highlight]",
                  },
                ].map(
                  ({ part, bytes, color }) =>
                    bytes > 0 && (
                      <div
                        key={part}
                        data-part={part}
                        style={{ flexGrow: bytes / allocatedBytes }}
                        className={`min-w-1 basis-0 forced-color-adjust-none first:rounded-l-full last:rounded-r-full ${color}`}
                      />
                    ),
                )}
              </div>
              <p className="flex flex-wrap justify-between gap-x-4 text-sm text-muted-foreground">
                <span>{formatShare(allocatedBytes, total)} of the total</span>{" "}
                <span className="inline-flex items-center gap-1.5">
                  {free > 0 && <Freeable />}
                  {freeableWords(reclaimable)}
                </span>
              </p>
            </li>
          );
        })}
      </ul>
    </section>
  );
}

function freeableWords(amount: Reclaimable): string {
  if (bytesOf(amount) > 0) {
    const words = formatReclaimable(amount);
    return `${words.charAt(0).toUpperCase()}${words.slice(1)} can be freed`;
  }
  // "At least nothing" says nothing about what there is.
  return amount.type === "exact" ? "Nothing suggested for removal" : "Freeable amount unknown";
}
