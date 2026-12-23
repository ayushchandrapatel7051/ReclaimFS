import { ChevronDown } from "lucide-react";
import type { History, SnapshotId } from "@/bindings";
import { momentOf } from "@/features/history/describe";

interface CompareChoiceProps {
  history: History | null;
  since: SnapshotId | null;
  onSince: (since: SnapshotId | null) => void;
  className: string;
}

/** Which earlier scan the list and the map are compared with. Nothing is shown if there is none. */
export function CompareChoice({ history, since, onSince, className }: CompareChoiceProps) {
  const earlier = history?.snapshots.filter(({ id }) => id !== history.current) ?? [];
  if (earlier.length === 0) return null;
  return (
    <label className={`items-center gap-2 text-sm ${className}`}>
      <span className="whitespace-nowrap text-muted-foreground">Compare with</span>
      {/* The look of WebKitGTK ignores the colours of the page. */}
      <span className="relative min-w-0">
        <select
          value={since ?? ""}
          onChange={(event) => {
            onSince(event.target.value === "" ? null : Number(event.target.value));
          }}
          className="h-8 max-w-full appearance-none rounded-md border border-input bg-popover pr-8 pl-2.5 text-popover-foreground focus-visible:outline-2"
        >
          <option value="">Nothing</option>
          {earlier.map((snapshot) => (
            <option key={snapshot.id} value={snapshot.id}>
              {momentOf(snapshot)}
            </option>
          ))}
        </select>
        <ChevronDown
          aria-hidden
          className="pointer-events-none absolute top-1/2 right-2 size-4 -translate-y-1/2 text-muted-foreground"
        />
      </span>
    </label>
  );
}
