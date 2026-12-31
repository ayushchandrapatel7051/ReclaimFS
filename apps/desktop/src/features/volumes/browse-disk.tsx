import {
  ArrowLeft,
  ArrowRight,
  ArrowUp,
  ArrowUpRight,
  ChevronDown,
  ChevronRight,
  Eye,
  EyeOff,
  File,
  Folder,
  FolderLock,
  HardDrive,
  Info,
  Link2,
  LockKeyhole,
  RefreshCw,
  ScanLine,
  Search,
} from "lucide-react";
import {
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
} from "react";
import type { BrowseEntry, Drive, ScanRoot, Shortcut } from "@/bindings";
import { Failure } from "@/components/failure";
import { Name } from "@/components/name";
import { Button } from "@/components/ui/button";
import { PathBar } from "@/features/explore/path-bar";
import { formatBytes, formatDate, formatQuantity, visible } from "@/lib/format";
import { useAnswer } from "@/lib/use-answer";
import { browsePage, browseVolume, closeListing } from "./volume";

interface BrowseProps {
  drive: Drive;
  drives: Drive[];
  appearanceChoice: ReactNode;
  onDrives: () => void;
  onBrowse: (drive: Drive) => void;
  onScan: (root: ScanRoot) => void;
}

export function BrowseDisk({
  drive,
  drives,
  appearanceChoice,
  onDrives,
  onBrowse,
  onScan,
}: BrowseProps) {
  const [trail, setTrail] = useState<Shortcut[]>([]);
  const [hidden, setHidden] = useState(false);
  const heading = useRef<HTMLHeadingElement>(null);
  const current = trail.at(-1)?.id ?? 0;
  // Opening a child needs the parent's listing. Close only when leaving the
  // browser, including a listing whose disk read finished after we left.
  const mounted = useRef(false);
  const latest = useRef<number | null>(null);
  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
      if (latest.current !== null) void closeListing(latest.current);
    };
  }, []);
  const open = useCallback(async () => {
    const listing = await browseVolume(drive.root.id, current);
    if (mounted.current) latest.current = Math.max(latest.current ?? 0, listing.id);
    else void closeListing(listing.id);
    return listing;
  }, [drive.root.id, current]);
  const { value, loading, error, retry } = useAnswer(open);
  const root = { id: 0, name: drive.mountPoint };
  const [filter, setFilter] = useState("");
  useEffect(() => {
    heading.current?.focus();
  }, [current]);
  function navigate(to: Shortcut[]) {
    setTrail(to);
    setFilter("");
  }

  function up() {
    navigate(trail.slice(0, -1));
  }

  const openChild = useCallback((child: Shortcut) => {
    setTrail((previous) => [...previous, child]);
    setFilter("");
  }, []);

  return (
    <main
      className="page min-[59rem]:grid min-[59rem]:h-dvh min-[59rem]:grid-rows-[auto_auto_minmax(26rem,1fr)_auto]"
      onKeyDown={(event) => {
        if (
          event.key === "Backspace" &&
          trail.length > 0 &&
          !(event.target instanceof HTMLInputElement)
        ) {
          event.preventDefault();
          up();
        }
      }}
    >
      <div className="context-bar">
        <div className="flex min-w-0 items-center gap-1.5">
          <Button
            size="sm"
            variant="ghost"
            className="-ml-2"
            onClick={onDrives}
            aria-label="Back to Disks & drives"
          >
            <HardDrive aria-hidden /> Disks &amp; drives
          </Button>
          <ChevronRight aria-hidden className="size-4 shrink-0" />
          <span className="truncate font-semibold text-foreground">
            <Name text={drive.mountPoint} />
          </span>
        </div>
        {appearanceChoice}
      </div>
      <header className="mb-(--space) flex flex-wrap items-center justify-between gap-3 py-1">
        <div>
          <h1 ref={heading} tabIndex={-1} className="page-title">
            Browse disk
          </h1>
          <p className="mt-1.5 text-muted-foreground">
            Open folders without waiting for a disk scan.
          </p>
        </div>
        <Button
          onClick={() => {
            onScan(drive.root);
          }}
        >
          <ScanLine aria-hidden /> Scan volume
        </Button>
      </header>
      <section
        aria-label="Disk browser"
        className="@container grid min-w-0 grid-rows-[auto_minmax(0,1fr)_auto] overflow-hidden rounded-2xl border bg-popover"
      >
        <div className="flex flex-wrap items-center gap-2 border-b px-4 py-3">
          <Button
            size="icon-sm"
            variant="ghost"
            disabled={!trail.length}
            onClick={up}
            aria-label="Up one folder"
          >
            <ArrowUp aria-hidden />
          </Button>
          <div className="flex min-w-0 flex-1 basis-44 items-center text-primary">
            <HardDrive aria-hidden className="size-4 shrink-0" />
            <PathBar
              crumbs={[root, ...trail]}
              current={current}
              onOpen={(i) => {
                navigate(trail.slice(0, i));
              }}
            />
          </div>
          <Button
            variant="ghost"
            size="icon-sm"
            aria-label="Refresh folder"
            onClick={retry}
            disabled={loading}
          >
            <RefreshCw aria-hidden />
          </Button>
          <label className="flex h-9 w-full items-center gap-2 rounded-[10px] border px-3 text-[13px] text-muted-foreground focus-within:ring-2 focus-within:ring-ring @min-[34rem]:w-52">
            <Search aria-hidden className="size-4 shrink-0" />
            <input
              type="search"
              aria-label="Filter this folder"
              placeholder="Filter this folder"
              className="w-full min-w-0 text-foreground outline-none placeholder:text-muted-foreground"
              value={filter}
              onChange={(e) => {
                setFilter(e.target.value);
              }}
            />
          </label>
        </div>
        <div className="grid min-h-72 grid-cols-[minmax(0,1fr)] grid-rows-[auto_1fr] @min-[43rem]:grid-cols-[minmax(12rem,21%)_minmax(0,1fr)] @min-[43rem]:grid-rows-1 max-[59rem]:h-[max(18rem,calc(100dvh-26rem))]">
          <nav
            aria-label="Mounted drives"
            onWheel={(event) => {
              event.currentTarget.scrollLeft += event.deltaY;
            }}
            className="relative flex gap-1 overflow-auto border-b bg-background/45 p-3 @max-[43rem]:[scrollbar-width:none] @min-[43rem]:flex-col @min-[43rem]:border-r @min-[43rem]:border-b-0 @min-[43rem]:pr-5.5"
          >
            <p className="nav-label mt-1 hidden @min-[43rem]:block">Drives</p>
            {drives.map((one) => {
              const selected = one.root.id === drive.root.id;
              return (
                <div key={one.root.id}>
                  <button
                    type="button"
                    className="nav-item min-h-9 gap-2 text-[13px] whitespace-nowrap"
                    aria-current={selected && !trail.length ? "location" : undefined}
                    onClick={() => {
                      if (selected) navigate([]);
                      else onBrowse(one);
                    }}
                  >
                    <HardDrive aria-hidden />
                    <span className="flex-1 truncate" title={visible(one.mountPoint)}>
                      <Name text={one.mountPoint === "/" ? "System volume" : one.mountPoint} />
                    </span>
                    {selected ? <ChevronDown aria-hidden /> : <ChevronRight aria-hidden />}
                  </button>
                  {selected && value && (
                    <div className="ml-5 hidden border-l pl-1 @min-[43rem]:block">
                      {value.shortcuts.map((link) => (
                        <button
                          type="button"
                          key={link.id}
                          className="nav-item min-h-8 gap-2 py-1 text-[13px]"
                          aria-current={trail[0]?.id === link.id ? "location" : undefined}
                          onClick={() => {
                            navigate([link]);
                          }}
                        >
                          <Folder aria-hidden />
                          <span className="truncate">
                            <Name text={link.name} />
                          </span>
                        </button>
                      ))}
                    </div>
                  )}
                </div>
              );
            })}
          </nav>
          {error ? (
            <Failure
              what="This folder could not be opened."
              error={error}
              onRetry={retry}
              className="m-4 self-start"
            />
          ) : !value ? (
            <p role="status" className="p-5 text-muted-foreground">
              Opening folder…
            </p>
          ) : (
            <Contents
              key={JSON.stringify([filter, hidden])}
              opening={loading}
              listing={value.id}
              filter={filter}
              drives={drives}
              hidden={hidden}
              onBrowse={onBrowse}
              onOpen={openChild}
            />
          )}
        </div>
        <div className="flex flex-wrap items-center justify-between gap-2 border-t px-5 py-3 text-[13px] text-muted-foreground">
          <span>
            {drive.capacity
              ? `${formatBytes(drive.capacity.availableBytes)} available`
              : "Available space unknown"}
            {drive.readOnly && " · read-only"}
          </span>
          <button
            type="button"
            className="flex items-center gap-2 rounded-sm hover:text-primary focus-visible:outline-2"
            onClick={() => {
              setHidden(!hidden);
            }}
          >
            {hidden ? (
              <EyeOff aria-hidden className="size-4" />
            ) : (
              <Eye aria-hidden className="size-4" />
            )}
            {hidden ? "Hide hidden files" : "Show hidden files"}
          </button>
        </div>
      </section>
      <p className="mt-4 flex items-center gap-2 rounded-xl bg-secondary px-4 py-3 text-[13px] text-secondary-foreground">
        <Info aria-hidden className="size-4 shrink-0" />
        Scan the volume to see folder sizes and a map of disk usage.
      </p>
    </main>
  );
}

interface ContentsProps {
  opening: boolean;
  listing: number;
  filter: string;
  hidden: boolean;
  drives: Drive[];
  onBrowse: (drive: Drive) => void;
  onOpen: (folder: Shortcut) => void;
}

function Contents({ opening, listing, filter, hidden, drives, onBrowse, onOpen }: ContentsProps) {
  const [page, setPage] = useState({ listing, offset: 0, step: 0 });
  if (page.listing !== listing) setPage({ listing, offset: 0, step: 0 });
  const { offset } = page;
  const load = useCallback(
    () => browsePage(listing, filter, hidden, offset),
    [listing, filter, hidden, offset],
  );
  const { value, error, loading: reading, retry } = useAnswer(load);
  const loading = opening || reading;
  const end = offset + (value?.entries.length ?? 0);
  const list = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    if (list.current) list.current.scrollTop = 0;
  }, [value]);

  // These rows are stateless. Reuse their DOM slots across folders and pages,
  // hiding the old entries from both clicks and the keyboard until replaced.
  const rows = useMemo(
    () =>
      value?.entries.map((entry, index) => (
        <Row
          key={index}
          entry={entry}
          target={drives.find((d) => d.mountId === entry.mountId)}
          onOpen={onOpen}
          onBrowse={onBrowse}
        />
      )),
    [value, drives, onOpen, onBrowse],
  );
  return (
    <div className="flex min-h-0 min-w-0 flex-col">
      <div className="browse-row border-b bg-background/60 pr-6.5 text-xs font-semibold text-muted-foreground">
        <span className="flex items-center gap-2">
          Name <ArrowUp aria-hidden className="size-3.5" />
        </span>
        <span>Type</span>
        <span className="hidden @min-[33rem]:block">Modified</span>
      </div>
      {error ? (
        <Failure
          className="p-4"
          what="This folder could not be shown."
          error={error}
          onRetry={retry}
        />
      ) : (
        <div
          ref={list}
          inert={loading}
          aria-busy={loading}
          className="relative min-h-0 flex-1 overflow-auto pr-5.5 aria-busy:invisible"
        >
          {rows}
          {!loading && !value?.total && (
            <p className="p-6 text-center text-muted-foreground">
              {filter
                ? "No matching entries in this folder."
                : "No visible entries in this folder."}
            </p>
          )}
        </div>
      )}
      <div className="flex min-h-9 flex-wrap items-center justify-between gap-2 border-t px-5 py-1 text-xs text-muted-foreground">
        <span role="status">
          {opening
            ? "Opening folder…"
            : loading
              ? "Reading folder…"
              : value && formatQuantity(value.total, "item")}
        </span>
        {value && (offset > 0 || end < value.total) && (
          <div className="flex items-center gap-2">
            <Button
              variant="ghost"
              size="xs"
              disabled={loading || !offset}
              onClick={() => {
                setPage({ ...page, offset: offset - page.step });
              }}
            >
              <ArrowLeft aria-hidden />
              Previous
            </Button>
            {offset + 1}–{end}
            <Button
              variant="ghost"
              size="xs"
              disabled={loading || end >= value.total}
              onClick={() => {
                setPage({ listing, offset: end, step: value.entries.length });
              }}
            >
              Next
              <ArrowRight aria-hidden />
            </Button>
          </div>
        )}
      </div>
    </div>
  );
}

function entryType(entry: BrowseEntry, target?: Drive) {
  if (entry.mountId !== null) return { Icon: HardDrive, label: target ? "Volume" : "Other mount" };
  switch (entry.kind) {
    case "directory":
      return entry.accessible
        ? { Icon: Folder, label: "Folder" }
        : { Icon: FolderLock, label: "Restricted" };
    case "symlink":
      return { Icon: Link2, label: "Symbolic link" };
    case "file":
      return { Icon: File, label: "File" };
    case "other":
      return { Icon: File, label: "Special file" };
    case null:
      return { Icon: File, label: "Unavailable" };
  }
}

function Row({
  entry,
  target,
  onOpen,
  onBrowse,
}: { entry: BrowseEntry; target?: Drive } & Pick<ContentsProps, "onOpen" | "onBrowse">) {
  const { name, kind, accessible, modified, mountId } = entry;
  const restricted = kind === "directory" && !accessible;
  const { Icon, label } = entryType(entry, target);
  const content = (
    <>
      <span className="flex min-w-0 items-center gap-3 text-left font-path text-base font-semibold">
        <Icon
          aria-hidden
          className={
            accessible
              ? "size-[18px] shrink-0 text-primary"
              : "size-[18px] shrink-0 text-muted-foreground"
          }
        />
        <span className="truncate" title={visible(name)}>
          <Name text={name} />
        </span>
      </span>
      <span
        className={
          restricted || mountId !== null
            ? "w-fit rounded-md bg-muted px-2 py-1 text-xs text-muted-foreground"
            : "text-muted-foreground"
        }
      >
        {label}
      </span>
      <span className="hidden text-muted-foreground @min-[33rem]:block">
        {modified !== null && Math.abs(modified) <= 8640000000000
          ? formatDate(modified)
          : "Unknown"}
      </span>
      <span className="text-muted-foreground [&>svg]:size-4">
        {target ? (
          <ArrowUpRight aria-hidden />
        ) : accessible ? (
          <ChevronRight aria-hidden />
        ) : restricted ? (
          <LockKeyhole aria-hidden />
        ) : null}
      </span>
    </>
  );
  return target || accessible ? (
    <button
      type="button"
      className="browse-row hover:bg-muted focus-visible:outline-2 focus-visible:-outline-offset-2"
      onClick={() => {
        if (target) onBrowse(target);
        else onOpen({ id: entry.id, name });
      }}
    >
      {content}
    </button>
  ) : (
    <div className="browse-row">{content}</div>
  );
}
