import { useState } from "react";
import { TooltipProvider } from "@/components/ui/tooltip";
import type { ScanRoot } from "@/features/scan/scan";
import { ScanView } from "@/features/scan/scan-view";
import { VolumesView } from "@/features/volumes/volumes-view";

/** The open scan. `run` tells one scan from the next, also of the same folder. */
interface Scan {
  root: ScanRoot;
  run: number;
}

export function App() {
  const [scan, setScan] = useState<Scan | null>(null);
  const [returned, setReturned] = useState(false);

  function open(root: ScanRoot) {
    setScan((previous) => ({ root, run: (previous?.run ?? 0) + 1 }));
  }

  return (
    <TooltipProvider>
      {scan ? (
        <ScanView
          key={scan.run}
          root={scan.root}
          onScan={open}
          onClose={() => {
            setScan(null);
            setReturned(true);
          }}
        />
      ) : (
        <VolumesView onScan={open} focusHeading={returned} />
      )}
    </TooltipProvider>
  );
}
