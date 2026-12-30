import { useState } from "react";
import { Sidebar, type SidebarProps } from "@/components/sidebar";
import { AppearanceChoice } from "@/features/overview/appearance-choice";
import { useVolumes } from "@/features/volumes/use-volumes";
import { DrivesPage } from "@/features/volumes/drives-page";
import { BrowseDisk } from "@/features/volumes/browse-disk";
import { chooseAppearance, readAppearance } from "@/lib/appearance";
import type { Drive, ScanRoot } from "@/bindings";
import { TooltipProvider } from "@/components/ui/tooltip";
import { CleanupPage } from "@/features/cleanup/cleanup-page";
import { OverviewPage, type OverviewFocus } from "@/features/overview/overview-page";
import { ResultPage, type ResultTab } from "@/features/scan/result-page";
import type { FinishedScan } from "@/features/scan/scan";
import { ScanView } from "@/features/scan/scan-view";
import { SettingsPage } from "@/features/settings/settings-page";
import { formatSize } from "@/lib/format";

type Page =
  | { name: "overview" }
  | { name: "drives" }
  | { name: "browse"; drive: Drive }
  /** `run` tells one scan from the next, also of the same folder. */
  | { name: "scan"; root: ScanRoot; run: number; drive?: Drive; whole: boolean }
  | { name: "result"; tab?: ResultTab }
  | { name: "cleanups" | "settings" };

export function App() {
  const [page, setPage] = useState<Page>({ name: "overview" });
  const [lastScan, setLastScan] = useState<FinishedScan | null>(null);
  /** What the overview focuses when the user comes back to it. */
  const [focus, setFocus] = useState<OverviewFocus | null>(null);
  const [announcement, setAnnouncement] = useState("");

  const [appearance, setAppearance] = useState(readAppearance);
  const appearanceChoice = (
    <AppearanceChoice
      appearance={appearance}
      onChange={(choice) => {
        chooseAppearance(choice);
        setAppearance(choice);
      }}
    />
  );
  const volumes = useVolumes(page.name === "overview" || page.name === "drives" ? page.name : null);
  const disks = volumes.reading?.volumes ?? [];
  const system = disks.find((disk) => disk.mountPoint === "/") ?? disks[0];
  // A different drive can be mounted under the same name since the scan.
  const matching = lastScan?.drive
    ? disks.find((disk) => disk.root.id === lastScan.root.id)
    : disks.find((disk) => disk.mountPoint === lastScan?.report.root);
  const volume = matching ?? system;

  function start(root: ScanRoot) {
    setAnnouncement("");
    setPage((previous) => ({
      name: "scan",
      root,
      whole:
        disks.some((drive) => drive.disk?.id === root.id) ||
        (!!lastScan?.partitions && lastScan.root.id === root.id) ||
        (previous.name === "scan" && previous.whole && previous.root.id === root.id),
      drive:
        disks.find((disk) => disk.root.id === root.id) ??
        (lastScan?.root.id === root.id ? lastScan.drive : undefined),
      run: previous.name === "scan" ? previous.run + 1 : 1,
    }));
  }

  function browse(drive: Drive) {
    setPage({
      name: "browse",
      drive: disks.find((disk) => disk.root.id === drive.root.id) ?? drive,
    });
  }

  function showDrives() {
    setPage({ name: "drives" });
  }

  function close(to: OverviewFocus = "heading") {
    setPage({ name: "overview" });
    setFocus(to);
  }

  function openResult(tab?: ResultTab) {
    setAnnouncement("");
    setPage({ name: "result", tab });
  }

  function manage(name: "settings" | "cleanups") {
    setAnnouncement("");
    setPage({ name });
  }

  const sidebar: SidebarProps = {
    page: page.name,
    focus,
    volume:
      page.name === "result" && lastScan?.partitions
        ? undefined
        : page.name === "browse"
          ? page.drive
          : page.name === "drives"
            ? system
            : volume,
    onDrives: showDrives,
    onHome: () => {
      close();
    },
    onCleanups: () => {
      manage("cleanups");
    },
    onSettings: () => {
      manage("settings");
    },
    onResult: lastScan ? openResult : undefined,
  };

  return (
    <TooltipProvider>
      {/*
        Outlives the pages, so that the end of a scan is announced. Progress changes far too often to
        be read out, and a failure appears as an alert.
      */}
      {(page.name === "scan" || page.name === "result") && (
        <p role="status" className="sr-only">
          {announcement}
        </p>
      )}
      {page.name !== "result" && (
        <div className="workspace">
          <Sidebar {...sidebar} />
          {page.name === "drives" && (
            <DrivesPage
              volumes={volumes}
              lastScan={lastScan}
              onBrowse={browse}
              onScan={start}
              onResult={() => {
                openResult();
              }}
              appearanceChoice={appearanceChoice}
            />
          )}
          {page.name === "browse" && (
            <BrowseDisk
              key={page.drive.root.id}
              drive={page.drive}
              drives={disks}
              appearanceChoice={appearanceChoice}
              onDrives={showDrives}
              onBrowse={browse}
              onScan={start}
            />
          )}
          {page.name === "overview" && (
            <OverviewPage
              lastScan={lastScan}
              onScan={start}
              onOpenResult={openResult}
              onOpenCleanups={sidebar.onCleanups}
              volumes={volumes}
              volume={volume}
              appearanceChoice={appearanceChoice}
              focus={focus}
            />
          )}
          {page.name === "scan" && (
            <ScanView
              key={page.run}
              root={page.root}
              disk={!!page.drive || page.whole}
              whole={page.whole}
              onDiskFinished={(report) => {
                setLastScan({
                  root: page.root,
                  scanId: report.scanId,
                  report: report.summary,
                  partitions: report.partitions,
                  finishedAt: new Date(),
                });
                setAnnouncement("Entire disk scan finished.");
                setPage({ name: "result" });
              }}
              onScan={start}
              onFinished={(scanId, report) => {
                setLastScan({
                  scanId,
                  root: page.root,
                  drive: page.drive,
                  report,
                  finishedAt: new Date(),
                });
                setAnnouncement(
                  `Scan finished. ${capitalise(formatSize(report.allocatedBytes, report.complete))} used.`,
                );
                setPage({ name: "result" });
              }}
              onCancelled={() => {
                setAnnouncement("Scan cancelled.");
              }}
              onClose={() => {
                if (page.drive || page.whole) showDrives();
                else close();
              }}
            />
          )}
          {page.name === "cleanups" && (
            <CleanupPage
              onClose={() => {
                close("cleanups");
              }}
            />
          )}
          {page.name === "settings" && (
            <SettingsPage
              appearanceChoice={appearanceChoice}
              onClose={() => {
                close("settings");
              }}
            />
          )}
        </div>
      )}
      {page.name === "result" && lastScan && (
        <ResultPage
          sidebar={sidebar}
          key={lastScan.scanId}
          scan={lastScan}
          drives={disks}
          onBrowse={browse}
          appearanceChoice={appearanceChoice}
          initialTab={page.tab}
          onScan={start}
          onClose={() => {
            close();
          }}
        />
      )}
    </TooltipProvider>
  );
}

function capitalise(text: string): string {
  return text.charAt(0).toUpperCase() + text.slice(1);
}
