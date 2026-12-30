import { useMedia } from "@/lib/use-media";
import { Columns2, Folder, LayoutGrid, List, CircleAlert } from "lucide-react";
import { useState } from "react";
import type { Crumb, History, SnapshotId, Sort } from "@/bindings";
import { Failure } from "@/components/failure";
import { Notice } from "@/components/notice";
import { Button } from "@/components/ui/button";
import { momentOf } from "@/features/history/describe";
import { Treemap } from "@/features/treemap/treemap";
import { formatQuantity } from "@/lib/format";
import { CompareChoice } from "./compare-choice";
import { FolderList, type MountLinks } from "./folder-list";
import { SCANNED_FOLDER, type Location } from "./location";
import { PathBar } from "./path-bar";
import { useListing } from "./use-listing";

export interface ExploreViewProps {
  mounts?: MountLinks;
  scanId: number;
  location: Location;
  onNavigate: (location: Location) => void;
  /** The earlier scans that this one can be compared with. */
  history: History | null;
  /** The snapshot that every size is compared with. */
  since: SnapshotId | null;
  onSince: (since: SnapshotId | null) => void;
  /** The snapshot does not exist any more, and the user knows. */
  onGone: (snapshot: SnapshotId) => void;
}

type View = "list" | "split" | "map";

const BY_SIZE: Sort = { key: "size", descending: true };
/** Largest growth first. */
const BY_CHANGE: Sort = { key: "change", descending: true };

/** The choice between list and map of the result that was last shown. It outlives the tab. */
let chosen: { scanId: number; view: View } | null = null;

/** The folder explorer: the path, the list of the open folder, and the map next to it. */
export function ExploreView(props: ExploreViewProps) {
  const { scanId, location, onNavigate, history, since, onSince, onGone } = props;
  const [sort, setSort] = useState(since === null ? BY_SIZE : BY_CHANGE);
  /** What `since` was, and the order to go back to when comparing ends. */
  const [compared, setCompared] = useState({ since, before: BY_SIZE });
  if (compared.since !== since) {
    setCompared({ since, before: compared.since === null ? sort : compared.before });
    if (compared.since === null) setSort(BY_CHANGE);
    else if (since === null) setSort(compared.before);
  }
  const { listing, current, error, load, retry } = useListing(
    scanId,
    location.directory,
    sort,
    since,
  );
  /** The snapshot that the map found to be gone. */
  const [goneForMap, setGoneForMap] = useState<SnapshotId | null>(null);
  const gone = since !== null && (error?.code === "unknown_snapshot" || goneForMap === since);
  const momentFor = (id: SnapshotId) => {
    const snapshot = history?.snapshots.find((one) => one.id === id);
    return snapshot ? momentOf(snapshot) : "the earlier scan";
  };
  const [palette, setPalette] = useState<ReadonlyMap<number, number>>(new Map());
  const wide = useMedia("(min-width: 48rem)");
  const [preferred, setView] = useState<View>(() =>
    chosen?.scanId === scanId ? chosen.view : "split",
  );
  const view = preferred === "split" && !wide ? "list" : preferred;
  const split = view === "split";
  const [start] = useState(location.directory);
  const [moved, setMoved] = useState(false);
  if (!moved && location.directory !== start) setMoved(true);

  // The path of the folder that is shown, which is the last one while the next one loads.
  const crumbs: Crumb[] = listing
    ? [...listing.ancestors, { id: listing.directory.id, name: listing.directory.name }]
    : [];
  const open = listing?.directory;
  const isOpen = open?.id === location.directory;

  /** Opens a folder of the path and highlights the one on the way back. */
  function openCrumb(index: number) {
    const crumb = crumbs[index];
    const came = crumbs[index + 1];
    if (crumb) {
      onNavigate({ directory: crumb.id, selected: came ? { id: came.id, child: came.id } : null });
    }
  }
  const above = listing?.ancestors.length ?? 0;
  const up =
    location.directory !== SCANNED_FOLDER && isOpen && above > 0
      ? () => {
          openCrumb(above - 1);
        }
      : undefined;

  return (
    <div className="@container flex h-full min-h-72 min-w-0 flex-col">
      {/* A narrow view has no room for the choice next to the path, so it gets its own line. */}
      <div className="mb-3 flex min-h-10 flex-wrap items-center gap-x-2 text-secondary-foreground">
        <Folder aria-hidden className="size-4 shrink-0" />
        <PathBar
          crumbs={crumbs}
          // After a failure the last folder is not the open one, and has to stay a way back.
          current={error === null && open ? open.id : location.directory}
          onOpen={openCrumb}
        />
        <CompareChoice
          history={history}
          since={since}
          onSince={onSince}
          className="order-last flex basis-full py-1 @min-[45rem]:order-none @min-[45rem]:basis-auto"
        />
        <div
          role="group"
          aria-label="View"
          className="flex shrink-0 rounded-xl border bg-muted p-0.5 text-xs font-semibold text-muted-foreground"
        >
          {(["list", "split", "map"] as const)
            .filter((option) => wide || option !== "split")
            .map((option) => (
              <label
                key={option}
                className="flex cursor-pointer items-center gap-1.5 rounded-[9px] px-2.5 py-2 has-checked:bg-popover has-checked:text-secondary-foreground has-checked:shadow-xs has-focus-visible:outline-2 has-focus-visible:outline-offset-2 forced-colors:has-checked:underline"
              >
                <input
                  type="radio"
                  name="explore-view"
                  className="sr-only"
                  checked={view === option}
                  onChange={() => {
                    chosen = { scanId, view: option };
                    setView(option);
                  }}
                />
                {option === "list" ? (
                  <>
                    <List aria-hidden className="size-3.5" />
                    List
                  </>
                ) : option === "split" ? (
                  <>
                    <Columns2 aria-hidden className="size-3.5" />
                    Split
                  </>
                ) : (
                  <>
                    <LayoutGrid aria-hidden className="size-3.5" />
                    Map
                  </>
                )}
              </label>
            ))}
        </div>
      </div>

      <p role="status" className="sr-only">
        {moved && isOpen && listing
          ? `Opened ${listing.directory.name}, ${formatQuantity(listing.total, "item")}`
          : ""}
      </p>

      {gone && (
        <Notice role="alert" className="border-b p-3">
          <p>This earlier scan was removed, so there is nothing to compare with.</p>
          <Button
            variant="outline"
            size="sm"
            className="mt-2"
            onClick={() => {
              onGone(since);
            }}
          >
            Stop comparing
          </Button>
        </Notice>
      )}

      {error !== null && !current && error.code !== "unknown_snapshot" ? (
        <Failure
          error={error}
          what="The folder could not be shown."
          onRetry={retry}
          className="p-3"
        />
      ) : !listing ? (
        !gone && <p className="p-3 text-muted-foreground">Reading the folder…</p>
      ) : (
        // In a narrow view both lie on top of each other, so that each keeps its size and scroll
        // position while it is hidden.
        <div
          className={`grid min-h-0 flex-1 grid-rows-[minmax(0,1fr)] gap-(--space) ${split ? "grid-cols-[clamp(21rem,46%,48rem)_minmax(0,1fr)]" : "grid-cols-[minmax(0,1fr)]"}`}
        >
          <div
            className={`col-start-1 row-start-1 flex min-h-0 min-w-0 flex-col overflow-hidden rounded-2xl border bg-popover ${view === "map" ? "invisible" : ""}`}
          >
            <h2 className="section-title px-3 pt-3 pb-1 max-[700px]:hidden">Contents</h2>
            {current && !listing.directory.complete && (
              <p className="flex gap-2 border-b px-3 py-2 text-sm">
                <CircleAlert aria-hidden className="mt-0.5 size-4 shrink-0 text-destructive" />
                Not everything in this folder could be read, so sizes are lower limits.
              </p>
            )}
            <FolderList
              mounts={props.mounts}
              palette={palette}
              listing={listing}
              current={current}
              busy={!current && !gone}
              comparedWith={listing.since === null ? null : momentFor(listing.since)}
              sort={sort}
              onSort={setSort}
              load={load}
              location={location}
              onNavigate={onNavigate}
              onUp={up}
            />
            {error !== null && error.code !== "unknown_snapshot" && (
              <Failure
                error={error}
                what="The rest could not be shown."
                onRetry={retry}
                className="border-t p-3"
              />
            )}
          </div>
          <div
            className={`row-start-1 flex min-h-0 min-w-0 flex-col rounded-2xl border bg-popover p-2 ${split ? "col-start-2" : "col-start-1"} ${view === "list" ? "invisible" : ""}`}
          >
            <h2 className="section-title px-1 pt-1 pb-2 max-[700px]:hidden">Disk usage map</h2>
            <Treemap
              onPalette={setPalette}
              scanId={scanId}
              location={location}
              since={since}
              momentFor={momentFor}
              onGone={setGoneForMap}
              name={listing.directory.name}
              onNavigate={onNavigate}
              onUp={up}
            />
          </div>
        </div>
      )}
      {since === null && history?.snapshots.some(({ id }) => id !== history.current) && (
        <p className="mt-3 hidden shrink-0 rounded-xl bg-secondary px-4 py-3 text-[13px] text-secondary-foreground [@media(min-height:52rem)_and_(min-width:48rem)]:block">
          <strong>Compare with</strong> an earlier scan of this folder to see which files and
          folders grew or shrank.
        </p>
      )}
    </div>
  );
}
