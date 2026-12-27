import { useCallback, useState } from "react";
import { Button } from "@/components/ui/button";
import { formatQuantity } from "@/lib/format";
import { previewCleanup } from "./cleanup";
import { CleanupDialog } from "./cleanup-dialog";
import { useSelection } from "./selection";

/**
 * Says how much is picked and leads to the preview. It stays at the bottom of the window while
 * something is picked, and adds up no sizes: those are for the preview.
 */
export function SelectionBar({ scanId, onChanged }: { scanId: number; onChanged: () => void }) {
  const { choices, clear } = useSelection();
  const [open, setOpen] = useState(false);
  /** Whether something was tried since the scan. */
  const [old, setOld] = useState(false);
  const [height, setHeight] = useState(0);

  // The bar lies over the page, so room of the same height is kept free below the content.
  const measure = useCallback((bar: HTMLElement) => {
    if (typeof ResizeObserver === "undefined") return;
    const page = document.documentElement;
    const observer = new ResizeObserver(() => {
      setHeight(bar.offsetHeight + 8);
      // What gets the focus must not end up behind the bar.
      page.style.scrollPaddingBottom = `${String(bar.offsetHeight + 8)}px`;
    });
    observer.observe(bar);
    return () => {
      observer.disconnect();
      page.style.scrollPaddingBottom = "";
    };
  }, []);

  return (
    <>
      {old && choices.length === 0 && (
        <p role="status" className="mt-2 text-sm text-pretty">
          This result is from before the cleanup. Scan again to see what is there now.
        </p>
      )}
      {choices.length > 0 && (
        <>
          <div aria-hidden className="shrink-0" style={{ height }} />
          <section
            ref={measure}
            aria-label="Selection"
            className="fixed right-(--gutter) bottom-2 left-(--gutter) z-40 flex flex-wrap items-center justify-between gap-2 rounded-2xl border border-primary/50 bg-popover px-4 py-3 shadow-md sm:px-6 min-[59rem]:left-[calc(var(--sidebar)+var(--gutter))]"
          >
            <p role="status" className="font-semibold">
              {formatQuantity(choices.length, "item")} selected
            </p>
            <div className="flex flex-wrap gap-2">
              <Button variant="outline" size="sm" onClick={clear}>
                {/* Short in a narrow window, where large text would make the bar half of it. */}
                Clear<span className="max-sm:sr-only"> selection</span>
              </Button>
              <Button
                size="sm"
                onClick={() => {
                  setOpen(true);
                }}
              >
                Preview<span className="max-sm:sr-only"> cleanup</span>
              </Button>
            </div>
          </section>
        </>
      )}
      {open && (
        <CleanupDialog
          ask={() => previewCleanup(scanId, [...choices])}
          onClose={(changed) => {
            setOpen(false);
            if (!changed) return;
            // What was picked is gone or has changed.
            clear();
            setOld(true);
          }}
          onScanAgain={onChanged}
        />
      )}
    </>
  );
}
