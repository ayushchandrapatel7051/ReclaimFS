import { useState } from "react";
import { Sidebar, type SidebarProps } from "@/components/sidebar";
import { AppearanceChoice } from "@/features/overview/appearance-choice";
import { useVolumes } from "@/features/volumes/use-volumes";
import { chooseAppearance, readAppearance } from "@/lib/appearance";
import type { ScanRoot } from "@/bindings";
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
  /** `run` tells one scan from the next, also of the same folder. */
  | { name: "scan"; root: ScanRoot; run: number }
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
  const volumes = useVolumes(page.name === "overview");
  const disks = volumes.reading?.volumes ?? [];
  // An exact match is useful when the scan started at a mount point. Otherwise
  // show the system volume by name, without inferring which disk holds the folder.
  const volume =
    disks.find((disk) => disk.mountPoint === lastScan?.report.root) ??
    disks.find((disk) => disk.mountPoint === "/") ??
    disks[0];

  function start(root: ScanRoot) {
    setAnnouncement("");
    setPage((previous) => ({
      name: "scan",
      root,
      run: previous.name === "scan" ? previous.run + 1 : 1,
    }));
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
    volume,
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
              onScan={start}
              onFinished={(scanId, report) => {
                setLastScan({ scanId, root: page.root, report, finishedAt: new Date() });
                setAnnouncement(
                  `Scan finished. ${capitalise(formatSize(report.allocatedBytes, report.complete))} used.`,
                );
                setPage({ name: "result" });
              }}
              onCancelled={() => {
                setAnnouncement("Scan cancelled.");
              }}
              onClose={() => {
                close();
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
