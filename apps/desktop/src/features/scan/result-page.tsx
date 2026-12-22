import { ArrowLeft, CircleAlert, FolderSearch, RotateCw } from "lucide-react";
import { useEffect, useId, useRef, useState } from "react";
import { flushSync } from "react-dom";
import type { ScanReport, ScanRoot } from "@/bindings";
import { PathLine } from "@/components/path-line";
import { Button } from "@/components/ui/button";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/components/ui/tabs";
import { ExploreView } from "@/features/explore/explore-view";
import { SCANNED_FOLDER, type Location } from "@/features/explore/location";
import { LargeFilesView } from "@/features/large-files/large-files-view";
import { formatBytes, formatQuantity } from "@/lib/format";
import { AboutScan } from "./about-scan";
import { PickError } from "./pick-error";
import type { FinishedScan } from "./scan";
import { usePickRoot } from "./use-pick-root";

type Tab = "folders" | "large" | "about";

interface ResultPageProps {
  scan: FinishedScan;
  onScan: (root: ScanRoot) => void;
  onClose: () => void;
}

export function ResultPage({ scan, onScan, onClose }: ResultPageProps) {
  const { scanId, root, report } = scan;
  const { pick, error: pickError } = usePickRoot(onScan);
  const [tab, setTab] = useState<Tab>("folders");
  // The large files stay once they were opened, with their choice of size and their place.
  const [largeOpened, setLargeOpened] = useState(false);
  const [location, setLocation] = useState<Location>({
    directory: SCANNED_FOLDER,
    selected: null,
  });
  const heading = useRef<HTMLHeadingElement>(null);
  const foldersPanel = useRef<HTMLDivElement>(null);
  const aboutPanel = useRef<HTMLDivElement>(null);
  const pathId = useId();

  useEffect(() => {
    heading.current?.focus();
  }, []);

  function show(next: Tab) {
    setTab(next);
    if (next === "large") setLargeOpened(true);
  }

  /** For buttons that lead to a tab: what had the focus may be hidden afterwards. */
  function goTo(next: "folders" | "about", to?: Location) {
    flushSync(() => {
      if (to) setLocation(to);
      show(next);
    });
    const panel = (next === "folders" ? foldersPanel : aboutPanel).current;
    if (!panel?.contains(document.activeElement)) panel?.focus();
  }

  return (
    <main className="flex h-dvh flex-col px-4 pt-3 pb-4 sm:px-6">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <Button variant="ghost" size="sm" onClick={onClose} className="-ml-2.5">
          <ArrowLeft aria-hidden />
          Back to overview
        </Button>
        <div className="flex flex-wrap gap-2">
          <Button
            variant="outline"
            size="sm"
            onClick={() => {
              onScan(root);
            }}
          >
            <RotateCw aria-hidden />
            Scan again
          </Button>
          <Button variant="outline" size="sm" onClick={pick}>
            <FolderSearch aria-hidden />
            Scan another folder
          </Button>
        </div>
      </div>
      {pickError !== null && <PickError message={pickError} />}

      <header className="mt-2">
        <h1
          ref={heading}
          tabIndex={-1}
          aria-describedby={pathId}
          className="text-xl font-semibold outline-none"
        >
          <UsedSpace report={report} />
        </h1>
        <PathLine id={pathId} path={report.root} className="text-muted-foreground" />
        <div className="flex flex-wrap items-center gap-x-6 text-sm text-muted-foreground">
          <p>
            {formatQuantity(report.fileCount, "file")} in{" "}
            {formatQuantity(report.directoryCount, "folder")}
          </p>
          {report.unreadableCount > 0 && (
            <button
              type="button"
              onClick={() => {
                goTo("about");
              }}
              className="flex items-center gap-1.5 rounded-sm font-semibold text-foreground underline underline-offset-4 focus-visible:outline-2"
            >
              <CircleAlert aria-hidden className="size-4 shrink-0 text-destructive" />
              {formatQuantity(report.unreadableCount, "folder")} could not be read
            </button>
          )}
        </div>
      </header>

      <Tabs
        value={tab}
        onValueChange={(value) => {
          show(value as Tab);
        }}
        // The height of a small window is not enough for the lists. The page then scrolls.
        className="mt-2 min-h-80 flex-1"
      >
        <TabsList aria-label="Result">
          <TabsTrigger value="folders">Folders</TabsTrigger>
          <TabsTrigger value="large">Large files</TabsTrigger>
          <TabsTrigger value="about">About this scan</TabsTrigger>
        </TabsList>
        <TabsContent
          ref={foldersPanel}
          value="folders"
          className="flex min-h-0 flex-1 flex-col pt-3 data-[state=inactive]:hidden"
        >
          <ExploreView scanId={scanId} location={location} onNavigate={setLocation} />
        </TabsContent>
        <TabsContent
          value="large"
          forceMount
          hidden={tab !== "large"}
          className="flex min-h-0 flex-1 flex-col pt-3 data-[state=inactive]:hidden"
        >
          {largeOpened && (
            <>
              {!report.complete && (
                <p className="mb-2 text-sm text-pretty text-muted-foreground">
                  Some folders could not be read. Large files in them are not listed.
                </p>
              )}
              <LargeFilesView
                scanId={scanId}
                onShow={(to) => {
                  goTo("folders", to);
                }}
              />
            </>
          )}
        </TabsContent>
        <TabsContent
          ref={aboutPanel}
          value="about"
          className="-mr-4 min-h-0 flex-1 overflow-y-auto pt-4 pr-5.5 data-[state=inactive]:hidden sm:-mr-6 sm:pr-6"
        >
          <AboutScan scan={scan} />
        </TabsContent>
      </Tabs>
    </main>
  );
}

function UsedSpace({ report }: { report: ScanReport }) {
  return (
    <>
      {!report.complete && "At least "}
      <span className="text-3xl font-bold tracking-tight whitespace-nowrap">
        {formatBytes(report.allocatedBytes)}
      </span>{" "}
      used
    </>
  );
}
