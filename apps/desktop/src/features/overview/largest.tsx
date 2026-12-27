import { useCallback, useId, type ReactNode } from "react";
import type { Kind } from "@/bindings";
import { Failure } from "@/components/failure";
import { EntryIcon, reasonWithoutSize } from "@/features/explore/entry";
import { listLargeFiles } from "@/features/large-files/large-files";
import type { FinishedScan } from "@/features/scan/scan";
import { formatSize, lastPart } from "@/lib/format";
import { useAnswer } from "@/lib/use-answer";

const SHOWN = 5;

/** The largest folders and files of the last scan. */
export function Largest({ scan }: { scan: FinishedScan }) {
  const { scanId, report } = scan;
  const ask = useCallback(() => listLargeFiles(scanId, 0, SHOWN), [scanId]);
  const { value: large, error, retry } = useAnswer(ask);
  const id = useId();

  // The part about the last scan says so and offers a new one.
  if (error?.code === "unknown_scan") return null;

  return (
    <section aria-labelledby={id} className="surface space-y-4">
      <h2 id={id} className="section-title mb-2">
        Largest in the last scan
      </h2>
      <LargestList
        title="Largest items in the folder"
        items={report.largest.filter((entry) => reasonWithoutSize(entry) === null).slice(0, SHOWN)}
      >
        The folder is empty, or nothing in it was measured.
      </LargestList>
      {error ? (
        <Failure
          error={error}
          what="The largest files could not be listed."
          onRetry={retry}
          className=""
        />
      ) : large ? (
        <LargestList
          title="Largest files, also in folders below"
          items={large.files.map(({ path, allocatedBytes }) => ({
            name: lastPart(path),
            kind: "file",
            allocatedBytes,
            complete: true,
          }))}
        >
          No files were found.
        </LargestList>
      ) : (
        <p className="text-sm text-muted-foreground">Looking for the largest files…</p>
      )}
    </section>
  );
}

interface Item {
  name: string;
  kind: Kind;
  allocatedBytes: number;
  complete: boolean;
}

interface LargestListProps {
  title: string;
  items: Item[];
  /** Said when there are none. */
  children: ReactNode;
}

function LargestList({ title, items, children }: LargestListProps) {
  const id = useId();
  return (
    <div>
      <h3 id={id} className="text-sm font-semibold text-muted-foreground">
        {title}
      </h3>
      {items.length === 0 ? (
        <p className="text-sm">{children}</p>
      ) : (
        <ul role="list" aria-labelledby={id}>
          {items.map((item, index) => (
            // Names can repeat.
            <li key={index} className="flex items-center gap-2 py-0.5">
              <EntryIcon kind={item.kind} />
              <span title={item.name} className="min-w-0 flex-1 truncate">
                {item.name}
              </span>
              <span className="whitespace-nowrap tabular-nums">
                {formatSize(item.allocatedBytes, item.complete)}
              </span>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}
