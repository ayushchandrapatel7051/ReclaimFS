import { Button } from "@/components/ui/button";
import { formatBytes } from "@/lib/format";
import { useCleanupHistory } from "./history-read";
import { isInTrash } from "./history-words";

/**
 * Says on the overview that the trash still holds something. It says nothing if it cannot tell; the
 * page of the cleanups then says why.
 */
export function TrashNotice({ onOpen }: { onOpen: () => void }) {
  const { value } = useCleanupHistory();
  if (!value?.items.some(isInTrash)) return null;
  return (
    <div className="mt-4 flex flex-wrap items-center justify-between gap-x-6 gap-y-2 rounded-md border px-4 py-3">
      <p className="min-w-0 text-pretty">
        {value.inTrashBytes === null ? (
          "Items you cleaned up are in the trash. The total size is unknown."
        ) : (
          <>
            <span className="font-bold tabular-nums">{formatBytes(value.inTrashBytes)}</span> that
            you cleaned up is in the trash.
          </>
        )}{" "}
        This space is not free yet.
      </p>
      <Button variant="outline" size="sm" onClick={onOpen}>
        Show what is in the trash
      </Button>
    </div>
  );
}
