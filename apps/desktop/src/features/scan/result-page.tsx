import { ArrowLeft, HardDrive, CircleAlert, FolderSearch, RotateCw } from "lucide-react";
import { useEffect, useId, useRef, useState } from "react";
import { flushSync } from "react-dom";
import type { ScanReport, ScanRoot, SnapshotId } from "@/bindings";
import { RESULTS, Sidebar, type SidebarProps, type ResultTab } from "@/components/sidebar";
import { PathLine } from "@/components/path-line";
import { Button } from "@/components/ui/button";
import { Tabs, TabsContent } from "@/components/ui/tabs";
import { SelectionProvider } from "@/features/cleanup/selection";
import { SelectionBar } from "@/features/cleanup/selection-bar";
import { DuplicatesView } from "@/features/duplicates/duplicates-view";
import { ExploreView } from "@/features/explore/explore-view";
import { SCANNED_FOLDER, type Location } from "@/features/explore/location";
import { ChangesView } from "@/features/history/changes-view";
import { useHistory } from "@/features/history/use-history";
import { LargeFilesView } from "@/features/large-files/large-files-view";
import { ProjectsView } from "@/features/projects/projects-view";
import { formatBytes, formatQuantity } from "@/lib/format";
import { useMedia } from "@/lib/use-media";
import { AboutScan } from "./about-scan";
import { PickError } from "./pick-error";
import type { FinishedScan } from "./scan";
import { usePickRoot } from "./use-pick-root";

export type { ResultTab } from "@/components/sidebar";

interface ResultPageProps {
  sidebar: SidebarProps;
  scan: FinishedScan;
  /** The tab to start with. */
  initialTab?: ResultTab;
  onScan: (root: ScanRoot) => void;
  onClose: () => void;
}

/** One result with everything that is picked in it. */
export function ResultPage(props: ResultPageProps) {
  return (
    <SelectionProvider key={props.scan.scanId}>
      <Result {...props} />
    </SelectionProvider>
  );
}

function Result({ sidebar, scan, initialTab = "folders", onScan, onClose }: ResultPageProps) {
  const { scanId, root, report } = scan;
  const vertical = useMedia("(min-width: 59rem)");
  const { pick, error: pickError } = usePickRoot(onScan);
  const [tab, setTab] = useState(initialTab);
  // These stay once they were opened, with what was chosen in them and their place.
  const [opened, setOpened] = useState<ReadonlySet<ResultTab>>(new Set([initialTab]));
  const [location, setLocation] = useState<Location>({
    directory: SCANNED_FOLDER,
    selected: null,
  });
  const { history, error: historyError, retry: retryHistory, onChange } = useHistory(scanId);
  /** The snapshot that the list and the map of the folders are compared with. */
  const [since, setSince] = useState<SnapshotId | null>(null);
  const heading = useRef<HTMLHeadingElement>(null);
  const foldersPanel = useRef<HTMLDivElement>(null);
  const aboutPanel = useRef<HTMLDivElement>(null);
  const pathId = useId();

  useEffect(() => {
    heading.current?.focus();
  }, []);

  function show(next: ResultTab) {
    setTab(next);
    setOpened((previous) => new Set([...previous, next]));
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
    <Tabs
      orientation={vertical ? "vertical" : "horizontal"}
      className="workspace"
      value={tab}
      onValueChange={(value) => {
        show(value as ResultTab);
      }}
    >
      <Sidebar {...sidebar} />
      <main className="page flex h-dvh flex-col max-[59rem]:h-[calc(100dvh-8rem)]">
        <div className="context-bar">
          <div className="flex min-w-0 flex-1 items-center gap-2">
            <HardDrive aria-hidden className="size-4 shrink-0" />
            <PathLine
              id={pathId}
              path={report.root}
              className="min-w-0 font-semibold text-foreground"
            />
          </div>
          <Button variant="ghost" size="sm" onClick={onClose}>
            <ArrowLeft aria-hidden />
            Back to overview
          </Button>
        </div>
        {pickError !== null && <PickError message={pickError} />}
        <header className="flex flex-wrap items-center justify-between gap-2">
          <div className="min-w-0 flex-1 basis-[18rem]">
            <h1 ref={heading} tabIndex={-1} aria-describedby={pathId} className="page-title">
              {RESULTS[tab].title}
            </h1>
            <div className="mt-1 flex flex-wrap items-center gap-x-3 text-[13px] text-muted-foreground">
              <p>
                <UsedSpace report={report} /> · {formatQuantity(report.fileCount, "file")} in{" "}
                {formatQuantity(report.directoryCount, "folder")}
              </p>
              {report.unreadableCount > 0 && (
                <button
                  type="button"
                  onClick={() => {
                    goTo("about");
                  }}
                  className="flex items-center gap-1.5 rounded-sm font-semibold text-destructive hover:underline focus-visible:outline-2"
                >
                  <CircleAlert aria-hidden className="size-4 shrink-0" />
                  {formatQuantity(report.unreadableCount, "folder")} could not be read
                </button>
              )}
            </div>
          </div>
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
        </header>
        <div className="mt-1 flex min-h-80 flex-1 flex-col">
          <TabsContent
            ref={foldersPanel}
            value="folders"
            className="flex min-h-0 flex-1 flex-col pt-3 data-[state=inactive]:hidden"
          >
            <ExploreView
              scanId={scanId}
              location={location}
              onNavigate={setLocation}
              history={history}
              since={since}
              onSince={setSince}
              onGone={(gone) => {
                setSince(null);
                if (!history) return;
                const snapshots = history.snapshots.filter(({ id }) => id !== gone);
                onChange({ ...history, snapshots });
              }}
            />
          </TabsContent>
          <TabsContent
            value="changes"
            forceMount
            hidden={tab !== "changes"}
            className="flex min-h-0 flex-1 flex-col pt-3 data-[state=inactive]:hidden"
          >
            {opened.has("changes") && (
              <ChangesView
                scanId={scanId}
                history={history}
                error={historyError}
                onRetry={retryHistory}
                onHistory={(changed) => {
                  onChange(changed);
                  // A snapshot that was removed cannot be compared with any more.
                  if (!changed.snapshots.some(({ id }) => id === since)) setSince(null);
                }}
                onShow={(to) => {
                  goTo("folders", to);
                }}
              />
            )}
          </TabsContent>
          <TabsContent
            value="projects"
            forceMount
            hidden={tab !== "projects"}
            className="flex min-h-0 flex-1 flex-col pt-3 data-[state=inactive]:hidden"
          >
            {opened.has("projects") && (
              <ProjectsView
                scanId={scanId}
                onShow={(to) => {
                  goTo("folders", to);
                }}
              />
            )}
          </TabsContent>
          <TabsContent
            value="large"
            forceMount
            hidden={tab !== "large"}
            className="flex min-h-0 flex-1 flex-col pt-3 data-[state=inactive]:hidden"
          >
            {opened.has("large") && (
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
            value="duplicates"
            forceMount
            hidden={tab !== "duplicates"}
            className="flex min-h-0 flex-1 flex-col pt-3 data-[state=inactive]:hidden"
          >
            {opened.has("duplicates") && (
              <DuplicatesView
                scanId={scanId}
                active={tab === "duplicates"}
                complete={report.complete}
                onShow={(to) => {
                  goTo("folders", to);
                }}
              />
            )}
          </TabsContent>
          <TabsContent
            ref={aboutPanel}
            value="about"
            className="relative -mr-4 min-h-0 flex-1 overflow-y-auto pt-4 pr-5.5 data-[state=inactive]:hidden sm:-mr-6 sm:pr-6"
          >
            <AboutScan scan={scan} />
          </TabsContent>
        </div>
        <SelectionBar
          scanId={scanId}
          onChanged={() => {
            onScan(root);
          }}
        />
      </main>
    </Tabs>
  );
}

function UsedSpace({ report }: { report: ScanReport }) {
  return (
    <span>
      {!report.complete && "At least "}
      {formatBytes(report.allocatedBytes)} used
    </span>
  );
}
