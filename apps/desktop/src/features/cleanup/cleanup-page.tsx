import { ArrowLeft } from "lucide-react";
import { useEffect, useId, useRef, useState } from "react";
import type { CleanupHistory, CleanupPreview } from "@/bindings";
import { Failure } from "@/components/failure";
import { Button } from "@/components/ui/button";
import { CleanupDialog } from "./cleanup-dialog";
import { ItemText, Parts } from "./cleanup-page-list";
import { Trash } from "./cleanup-page-trash";
import { useCleanupHistory } from "./history-read";
import { isInTrash } from "./history-words";

/** What was moved to the trash, to put it back or to remove it for good. */
export function CleanupPage({ onClose }: { onClose: () => void }) {
  const { value, error, loading, retry } = useCleanupHistory();
  const heading = useRef<HTMLHeadingElement>(null);
  useEffect(() => {
    heading.current?.focus();
  }, []);

  // Here and not beside the list, which can change or fail to be read while the dialog is open.
  const [asking, setAsking] = useState<(() => Promise<CleanupPreview>) | null>(null);

  // After a run, the button that had the focus can be gone.
  const ran = useRef(false);
  useEffect(() => {
    if (!ran.current || loading) return;
    ran.current = false;
    if (document.activeElement === document.body) heading.current?.focus();
  }, [loading]);

  return (
    <main className="page flex flex-col gap-1">
      <div className="context-bar">
        <Button variant="ghost" size="sm" onClick={onClose} className="-ml-2.5 self-start">
          <ArrowLeft aria-hidden />
          Back to overview
        </Button>
      </div>
      <h1 ref={heading} tabIndex={-1} className="page-title">
        Cleanups
      </h1>
      <p className="max-w-prose text-pretty text-muted-foreground">
        The trash of your desktop holds the same files. Emptying it there removes them for good.
      </p>
      {error !== null && (
        <Failure
          error={error}
          what="The cleanups could not be read."
          onRetry={retry}
          className="mt-4"
        />
      )}
      <div role="status" className="empty:hidden">
        {value === null && error === null && <p className="mt-4">Reading the cleanups…</p>}
      </div>
      {value !== null && (
        <Lists
          history={value}
          onAsk={(ask) => {
            setAsking(() => ask);
          }}
        />
      )}
      {asking && (
        <CleanupDialog
          ask={asking}
          onClose={(changed) => {
            setAsking(null);
            ran.current = changed;
            retry();
          }}
        />
      )}
    </main>
  );
}

function Lists({
  history,
  onAsk,
}: {
  history: CleanupHistory;
  onAsk: (ask: () => Promise<CleanupPreview>) => void;
}) {
  const headingId = useId();
  const { items, inTrashBytes } = history;
  const trashed = items.filter(isInTrash);
  const past = items.filter((item) => !isInTrash(item));

  if (items.length === 0) {
    return (
      <p className="surface mt-4 max-w-prose text-pretty">
        Nothing has been cleaned up yet. What you move to the trash from a scan result is listed
        here. You can put it back, or remove it for good to free its space.
      </p>
    );
  }
  return (
    <>
      {trashed.length > 0 ? (
        <Trash items={trashed} bytes={inTrashBytes} onAsk={onAsk} />
      ) : (
        <p className="mt-4">
          {inTrashBytes === null
            ? "Some items could not be checked. The total size is unknown."
            : "Nothing that ReclaimFS moved is in the trash now."}
        </p>
      )}
      {past.length > 0 && (
        <section aria-labelledby={headingId} className="surface mt-5">
          <h2 id={headingId} className="section-title mb-2">
            History
          </h2>
          <Parts label="History" items={past}>
            {(item) => <ItemText item={item} />}
          </Parts>
        </section>
      )}
    </>
  );
}
