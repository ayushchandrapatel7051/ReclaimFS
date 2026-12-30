import {
  Boxes,
  ChartSpline,
  Copy,
  Files,
  FolderTree,
  HardDrive,
  House,
  Info,
  Settings2,
  Trash2,
} from "lucide-react";
import { useEffect, useRef } from "react";
import type { Volume } from "@/bindings";
import { TabsList, TabsTrigger } from "@/components/ui/tabs";
import type { OverviewFocus } from "@/features/overview/overview-page";
import { formatBytes, formatShare } from "@/lib/format";

export const RESULTS = {
  folders: { title: "Folders", icon: FolderTree },
  changes: { title: "Changes", icon: ChartSpline },
  projects: { title: "Projects", icon: Boxes },
  large: { title: "Large files", icon: Files },
  duplicates: { title: "Duplicates", icon: Copy },
  about: { title: "About this scan", icon: Info },
};
export type ResultTab = keyof typeof RESULTS;

export function Platter() {
  return (
    <>
      <rect width="32" height="32" rx="9" fill="var(--harbor)" />
      <path d="M15 6A10 10 0 1 0 26 17H19A3 3 0 1 1 15 13Z" fill="white" />
      <path d="M17 4A11 11 0 0 1 28 15H21A4 4 0 0 0 17 11Z" fill="var(--sand)" />
    </>
  );
}

export interface SidebarProps {
  page: "overview" | "drives" | "browse" | "scan" | "result" | "settings" | "cleanups";
  focus: OverviewFocus | null;
  volume?: Volume;
  onHome: () => void;
  onDrives: () => void;
  onSettings: () => void;
  onCleanups: () => void;
  onResult?: (tab: ResultTab) => void;
}

export function Sidebar({
  page,
  focus,
  volume,
  onHome,
  onDrives,
  onSettings,
  onCleanups,
  onResult,
}: SidebarProps) {
  const settings = useRef<HTMLButtonElement>(null);
  const cleanups = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    if (page !== "overview") return;
    if (focus === "settings") settings.current?.focus();
    if (focus === "cleanups") cleanups.current?.focus();
  }, [page, focus]);

  const scanning = page === "scan";
  const links = (Object.keys(RESULTS) as ResultTab[]).map((key) => {
    const { title, icon: Icon } = RESULTS[key];
    const content = (
      <>
        <Icon aria-hidden />
        {title}
      </>
    );
    return page === "result" ? (
      <TabsTrigger key={key} value={key} className="nav-item">
        {content}
      </TabsTrigger>
    ) : (
      <button
        type="button"
        key={key}
        className="nav-item"
        disabled={!onResult || scanning}
        onClick={() => onResult?.(key)}
      >
        {content}
      </button>
    );
  });

  return (
    <nav aria-label="Main" className="sidebar">
      <div className="wordmark">
        <svg className="size-[34px]" viewBox="0 0 32 32" aria-hidden>
          <Platter />
        </svg>
        <span>
          Reclaim<span className="text-primary">FS</span>
        </span>
      </div>
      <button
        type="button"
        className="nav-item"
        aria-current={page === "overview" ? "page" : undefined}
        disabled={scanning}
        onClick={onHome}
      >
        <House aria-hidden />
        Home
      </button>
      <button
        type="button"
        className="nav-item"
        aria-current={page === "drives" || page === "browse" ? "page" : undefined}
        disabled={scanning}
        onClick={onDrives}
      >
        <HardDrive aria-hidden />
        Disks &amp; drives
      </button>
      <div className="result-links">
        <p className="nav-label">Last scan</p>
        {page === "result" ? (
          <TabsList
            aria-label="Result"
            className="result-tabs"
            onKeyDown={(event) => {
              // Radix handles the primary axis. Accept the other arrow pair as well.
              const vertical = event.currentTarget.getAttribute("aria-orientation") === "vertical";
              if (
                !(vertical ? ["ArrowLeft", "ArrowRight"] : ["ArrowDown", "ArrowUp"]).includes(
                  event.key,
                )
              )
                return;
              event.preventDefault();
              const tabs = Array.from(
                event.currentTarget.querySelectorAll<HTMLButtonElement>('[role="tab"]'),
              );
              const current = tabs.findIndex((tab) => tab === document.activeElement);
              tabs[
                (current +
                  (event.key === "ArrowDown" || event.key === "ArrowRight" ? 1 : -1) +
                  tabs.length) %
                  tabs.length
              ]?.focus();
            }}
          >
            {links}
          </TabsList>
        ) : (
          <div className="result-tabs">{links}</div>
        )}
      </div>
      <p className="nav-label">Manage</p>
      <button
        type="button"
        ref={cleanups}
        className="nav-item"
        aria-current={page === "cleanups" ? "page" : undefined}
        disabled={scanning}
        onClick={onCleanups}
      >
        <Trash2 aria-hidden />
        Cleanups
      </button>
      <button
        type="button"
        ref={settings}
        className="nav-item"
        aria-current={page === "settings" ? "page" : undefined}
        disabled={scanning}
        onClick={onSettings}
      >
        <Settings2 aria-hidden />
        Settings
      </button>
      {volume?.capacity && <VolumeSummary volume={volume} />}
    </nav>
  );
}

function VolumeSummary({ volume }: { volume: Volume }) {
  const { capacity, mountPoint } = volume;
  if (!capacity?.totalBytes) return null;
  const { usedBytes, reservedBytes, availableBytes, totalBytes } = capacity;
  return (
    <div className="sidebar-volume">
      <div className="flex items-center gap-2">
        <HardDrive aria-hidden className="size-4 shrink-0" />
        <bdi title={mountPoint} className="flex-1 truncate font-semibold text-foreground">
          {mountPoint === "/" ? "System (/)" : mountPoint}
        </bdi>
        {formatShare(usedBytes, totalBytes)}
        <span className="sr-only"> used</span>
      </div>
      <div className="my-2.5 flex h-1.5 gap-0.5 overflow-hidden rounded-full" aria-hidden>
        {usedBytes > 0 && <span className="bg-used" style={{ flexGrow: usedBytes / totalBytes }} />}
        {reservedBytes > 0 && (
          <span className="bg-reserved" style={{ flexGrow: reservedBytes / totalBytes }} />
        )}
        {availableBytes > 0 && (
          <span className="bg-available" style={{ flexGrow: availableBytes / totalBytes }} />
        )}
      </div>
      {formatBytes(availableBytes)} available
    </div>
  );
}
