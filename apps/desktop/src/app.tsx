import { useState } from "react";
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
  | { name: "cleanups" }
  | { name: "settings" };

export function App() {
  const [page, setPage] = useState<Page>({ name: "overview" });
  const [lastScan, setLastScan] = useState<FinishedScan | null>(null);
  /** What the overview focuses when the user comes back to it. */
  const [focus, setFocus] = useState<OverviewFocus | null>(null);
  const [announcement, setAnnouncement] = useState("");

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
      {page.name === "overview" && (
        <OverviewPage
          lastScan={lastScan}
          onScan={start}
          onOpenResult={(tab) => {
            setAnnouncement("");
            setPage({ name: "result", tab });
          }}
          onOpenSettings={() => {
            setAnnouncement("");
            setPage({ name: "settings" });
          }}
          onOpenCleanups={() => {
            setAnnouncement("");
            setPage({ name: "cleanups" });
          }}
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
          onClose={() => {
            close("settings");
          }}
        />
      )}
      {page.name === "result" && lastScan && (
        <ResultPage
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
