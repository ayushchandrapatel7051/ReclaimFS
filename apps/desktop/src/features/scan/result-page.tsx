import {
  ArrowLeft,
  HardDrive,
  CircleAlert,
  FolderOpen,
  FolderSearch,
  RotateCw,
} from "lucide-react";
import { useEffect, useId, useRef, useState, type ReactNode } from "react";
import { flushSync } from "react-dom";
import type { Drive, ScanReport, ScanRoot, SnapshotId } from "@/bindings";
import { RESULTS, Sidebar, type SidebarProps, type ResultTab } from "@/components/sidebar";
import { PathLine } from "@/components/path-line";
import { Button } from "@/components/ui/button";
import { Tabs, TabsContent } from "@/components/ui/tabs";
import { SelectionProvider } from "@/features/cleanup/selection";
import { SelectionBar } from "@/features/cleanup/selection-bar";
import { DuplicatesView } from "@/features/duplicates/duplicates-view";
import { ExploreView } from "@/features/explore/explore-view";
import type { Location } from "@/features/explore/location";
import { ChangesView } from "@/features/history/changes-view";
import { useHistory } from "@/features/history/use-history";
import { LargeFilesView } from "@/features/large-files/large-files-view";
import { ProjectsView } from "@/features/projects/projects-view";
import { formatBytes, formatQuantity } from "@/lib/format";
import { useMedia } from "@/lib/use-media";
import { DiskOverview } from "@/features/volumes/disk-result";
import { useResultNavigation } from "./use-result-navigation";
import { AboutScan } from "./about-scan";
import { PickError } from "./pick-error";
import type { FinishedScan } from "./scan";
import { usePickRoot } from "./use-pick-root";

export type { ResultTab } from "@/components/sidebar";

interface ResultPageProps {
  sidebar: SidebarProps;
  scan: FinishedScan;
  drives?: Drive[];
  /** The tab to start with. */
  initialTab?: ResultTab;
  onScan: (root: ScanRoot) => void;
  onBrowse: (drive: Drive) => void;
  appearanceChoice: ReactNode;
  onClose: () => void;
}

/** One result with everything that is picked in it. */
export function ResultPage(props: ResultPageProps) {
  return (
    <SelectionProvider key={props.scan.scanId} readOnly={!!props.scan.partitions}>
      <Result {...props} />
    </SelectionProvider>
  );
}

function Result({
  sidebar,
  drives = [],
  scan,
  initialTab = "folders",
  onScan,
  onBrowse,
  appearanceChoice,
  onClose,
}: ResultPageProps) {
  const { scanId, root, report, drive, partitions } = scan;
  const vertical = useMedia("(min-width: 59rem)");
  const { pick, error: pickError } = usePickRoot(onScan);
  const {
    tab,
    location,
    show: visit,
    back,
    destination,
    allPartitions,
  } = useResultNavigation(initialTab, !!partitions, sidebar.onDrives);
  const measured = partitions?.filter((part) => part.status === "measured");
  // Every partition occupies a contiguous range of node ids in scan order.
  const partition = measured?.findLast((part) => part.nodeId <= location.directory);
  const shown = tab === "folders" && partition ? partition.report : report;
  const overview = !!partitions && !partition;

  // These stay once they were opened, with what was chosen in them and their place.
  const [opened, setOpened] = useState<ReadonlySet<ResultTab>>(new Set(["folders", initialTab]));
  const { history, error: historyError, retry: retryHistory, onChange } = useHistory(scanId);
  /** The snapshot that the list and the map of the folders are compared with. */
  const [since, setSince] = useState<SnapshotId | null>(null);
  const heading = useRef<HTMLHeadingElement>(null);
  const foldersPanel = useRef<HTMLDivElement>(null);
  const aboutPanel = useRef<HTMLDivElement>(null);
  const pathId = useId();

  useEffect(() => {
    heading.current?.focus();
  }, [partition?.nodeId]);

  function show(next: ResultTab, to?: Location) {
    visit(next, to);
    setOpened((previous) => new Set([...previous, next]));
  }

  /** For buttons that lead to a tab: what had the focus may be hidden afterwards. */
  function goTo(next: "folders" | "about", to?: Location) {
    flushSync(() => {
      show(next, to);
    });
    const panel = (next === "folders" ? foldersPanel : aboutPanel).current;
    if (!panel?.contains(document.activeElement)) panel?.focus();
  }

  function onGone(gone: SnapshotId) {
    setSince(null);
    if (!history) return;
    const snapshots = history.snapshots.filter(({ id }) => id !== gone);
    onChange({ ...history, snapshots });
  }

  function navigate(to: Location) {
    visit("folders", to);
  }

  const mounts = measured
    ? new Map(
        measured.map((part) => [
          part.mountId,
          {
            label: "Open partition",
            open: () => {
              navigate({ directory: part.nodeId, selected: null });
            },
          },
        ]),
      )
    : new Map(
        drives.map((one) => [
          one.mountId,
          {
            label: "Browse volume",
            open: () => {
              onBrowse(one);
            },
          },
        ]),
      );

  const headingText =
    partitions && tab === "folders"
      ? shown.root
      : drive && tab === "folders"
        ? "Disk usage"
        : RESULTS[tab].title;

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
      <main
        className={`page flex h-dvh flex-col max-[59rem]:h-[calc(100dvh-8rem)] ${overview && tab === "folders" ? "max-[48rem]:h-auto" : ""}`}
      >
        <div className="context-bar shrink-0">
          <div
            className={`flex min-w-0 flex-1 items-center gap-2 ${drive || partitions ? "basis-56" : ""}`}
          >
            {partitions ? (
              <Button
                variant="ghost"
                size="sm"
                onClick={back}
                className="-ml-2"
                aria-label={
                  destination
                    ? `Back to ${destination === "Entire disk" ? "entire disk" : destination}`
                    : "Back"
                }
                title="Back (Alt+Left)"
              >
                <ArrowLeft aria-hidden /> {destination ?? "Back"}
              </Button>
            ) : drive ? (
              <Button
                variant="ghost"
                size="sm"
                onClick={sidebar.onDrives}
                aria-label="Back to Disks & drives"
              >
                <ArrowLeft aria-hidden /> Disks &amp; drives
              </Button>
            ) : (
              <HardDrive aria-hidden className="size-4 shrink-0" />
            )}
            <PathLine
              id={pathId}
              path={report.root}
              className={
                partitions && tab === "folders"
                  ? "sr-only"
                  : "min-w-0 font-semibold text-foreground"
              }
            />
          </div>
          {drive || partitions ? (
            appearanceChoice
          ) : (
            <Button variant="ghost" size="sm" onClick={onClose}>
              <ArrowLeft aria-hidden />
              Back to overview
            </Button>
          )}
        </div>
        {pickError !== null && <PickError message={pickError} />}
        <header className="flex flex-wrap items-center justify-between gap-2">
          <div className="min-w-0 flex-1 basis-[18rem]">
            <h1
              ref={heading}
              tabIndex={-1}
              aria-describedby={pathId}
              className="page-title wrap-anywhere"
            >
              {headingText}
            </h1>
            <div className="mt-1 flex flex-wrap items-center gap-x-3 text-[13px] text-muted-foreground">
              <p>
                <UsedSpace report={shown} /> · {formatQuantity(shown.fileCount, "file")}
                {partitions && measured && shown === report ? (
                  <>
                    {" "}
                    · {measured.length} of {formatQuantity(partitions.length, "partition")} scanned
                  </>
                ) : (
                  <> in {formatQuantity(shown.directoryCount, "folder")}</>
                )}
              </p>
              {report.unreadableCount > 0 && (!(drive ?? partitions) || tab !== "folders") && (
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
            {partition && tab === "folders" && !destination && (
              <Button size="sm" variant="outline" onClick={allPartitions}>
                <HardDrive aria-hidden /> All partitions
              </Button>
            )}
            {drive && (
              <Button
                size="sm"
                variant="outline"
                onClick={() => {
                  onBrowse(drive);
                }}
              >
                <FolderOpen aria-hidden /> Browse
              </Button>
            )}
            <Button
              variant={drive || partitions ? "default" : "outline"}
              size="sm"
              onClick={() => {
                onScan(root);
              }}
            >
              <RotateCw aria-hidden />
              {partitions ? "Scan entire disk again" : "Scan again"}
            </Button>
            {!drive && !partitions && (
              <Button variant="outline" size="sm" onClick={pick}>
                <FolderSearch aria-hidden />
                Scan another folder
              </Button>
            )}
          </div>
        </header>
        <div className="mt-1 flex min-h-80 flex-1 flex-col">
          <TabsContent
            ref={foldersPanel}
            value="folders"
            className="flex min-h-0 flex-1 flex-col pt-3 data-[state=inactive]:hidden"
          >
            {drive && (
              <DiskSummary
                report={report}
                onAbout={() => {
                  goTo("about");
                }}
              />
            )}
            {overview ? (
              <DiskOverview
                scanId={scanId}
                name={root.path}
                partitions={partitions}
                location={location}
                onNavigate={navigate}
                history={history}
                since={since}
                onSince={setSince}
                onGone={onGone}
                onBack={back}
              />
            ) : (
              <ExploreView
                mounts={mounts}
                scanId={scanId}
                location={location}
                onNavigate={navigate}
                history={history}
                since={since}
                onSince={setSince}
                onGone={onGone}
              />
            )}
          </TabsContent>
          <TabsContent
            value="changes"
            forceMount
            hidden={tab !== "changes"}
            className="flex min-h-0 flex-1 flex-col pt-3 data-[state=inactive]:hidden"
          >
            {opened.has("changes") && (
              <ChangesView
                disk={!!partitions}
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
        {!partitions && (
          <SelectionBar
            scanId={scanId}
            onChanged={() => {
              onScan(root);
            }}
          />
        )}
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

function DiskSummary({ report, onAbout }: { report: ScanReport; onAbout: () => void }) {
  const { volume, unreadableCount } = report;
  return (
    <div className="mb-2 grid shrink-0 grid-cols-2 gap-2 rounded-2xl border bg-popover px-4 py-3 text-xs text-muted-foreground sm:grid-cols-4 sm:divide-x sm:gap-4 sm:text-[13px]">
      <div>
        Used on disk
        <strong className="block font-display text-base font-extrabold text-foreground lg:text-xl">
          {volume ? formatBytes(volume.usedBytes) : "Unknown"}
        </strong>
      </div>
      <div>
        Measured by scan
        <strong className="block font-display text-base font-extrabold text-primary lg:text-xl">
          {formatBytes(report.allocatedBytes)}
        </strong>
      </div>
      <div>
        Unaccounted for
        <strong className="block font-display text-base font-extrabold text-foreground lg:text-xl">
          {volume?.missingBytes != null ? formatBytes(volume.missingBytes) : "Unknown"}
        </strong>
      </div>
      <button
        type="button"
        className="rounded-sm text-left font-semibold text-primary hover:underline focus-visible:outline-2"
        onClick={onAbout}
      >
        {unreadableCount > 0 && (
          <span className="flex items-center gap-1.5 text-destructive">
            <CircleAlert aria-hidden className="size-4 shrink-0" />
            {formatQuantity(unreadableCount, "folder")} could not be read
          </span>
        )}
        About this scan →
      </button>
    </div>
  );
}
