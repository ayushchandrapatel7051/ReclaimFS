import { useCallback, useId } from "react";
import type { ScannedFolder, ScanRoot } from "@/bindings";
import { PathLine } from "@/components/path-line";
import { Button } from "@/components/ui/button";
import { momentOf } from "@/features/history/describe";
import { listScannedFolders } from "@/features/history/history";
import { formatSize } from "@/lib/format";
import { useAnswer } from "@/lib/use-answer";

const SHOWN = 5;

/**
 * The folders that were scanned before, if `wanted`. Empty while they are read and when that fails,
 * because the overview works without them.
 */
export function useScannedFolders(wanted: boolean): ScannedFolder[] {
  const ask = useCallback(() => (wanted ? listScannedFolders() : Promise.resolve([])), [wanted]);
  const { value } = useAnswer(ask);
  return wanted ? (value?.slice(0, SHOWN) ?? []) : [];
}

export function ScannedFolders({
  folders,
  onScan,
}: {
  folders: ScannedFolder[];
  onScan: (root: ScanRoot) => void;
}) {
  const id = useId();
  return (
    <section aria-labelledby={id} className="surface">
      <h2 id={id} className="section-title mb-2">
        Scanned before
      </h2>
      <ul role="list" aria-labelledby={id} className="mt-1 divide-y">
        {folders.map(({ root, snapshot }) => (
          <li key={root.id} className="flex items-center gap-4 py-2">
            <div className="min-w-0 flex-1">
              <PathLine path={root.path} />
              <p className="text-sm text-muted-foreground">
                {formatSize(snapshot.allocatedBytes, snapshot.unreadableCount === 0)} on{" "}
                {momentOf(snapshot)}
              </p>
            </div>
            <Button
              variant="outline"
              size="sm"
              aria-label={`Scan again: ${root.path}`}
              onClick={() => {
                onScan(root);
              }}
            >
              Scan again
            </Button>
          </li>
        ))}
      </ul>
    </section>
  );
}
