import { CircleAlert } from "lucide-react";
import { useState } from "react";
import type { Crumb, Sort } from "@/bindings";
import { Failure } from "@/components/failure";
import { Treemap } from "@/features/treemap/treemap";
import { formatQuantity } from "@/lib/format";
import { FolderList } from "./folder-list";
import { SCANNED_FOLDER, type Location } from "./location";
import { PathBar } from "./path-bar";
import { useListing } from "./use-listing";

export interface ExploreViewProps {
  scanId: number;
  location: Location;
  onNavigate: (location: Location) => void;
}

type View = "list" | "map";

/** The choice between list and map of the result that was last shown. It outlives the tab. */
let chosen: { scanId: number; view: View } | null = null;

/** The folder explorer: the path, the list of the open folder, and the map next to it. */
export function ExploreView({ scanId, location, onNavigate }: ExploreViewProps) {
  const [sort, setSort] = useState<Sort>({ key: "size", descending: true });
  const { listing, current, error, load, retry } = useListing(scanId, location.directory, sort);
  const [view, setView] = useState<View>(() => (chosen?.scanId === scanId ? chosen.view : "list"));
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
      <div className="flex min-h-10 items-center gap-3 border-b">
        <PathBar
          crumbs={crumbs}
          // After a failure the last folder is not the open one, and has to stay a way back.
          current={error === null && open ? open.id : location.directory}
          onOpen={openCrumb}
        />
        <div
          role="group"
          aria-label="View"
          className="flex shrink-0 rounded-md border border-input p-0.5 text-sm @min-[45rem]:hidden"
        >
          {(["list", "map"] as const).map((option) => (
            <label
              key={option}
              className="cursor-pointer rounded-sm px-2.5 py-0.5 has-checked:bg-primary has-checked:text-primary-foreground has-focus-visible:outline-2 has-focus-visible:outline-offset-2 forced-colors:has-checked:underline"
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
              {option === "list" ? "List" : "Map"}
            </label>
          ))}
        </div>
      </div>

      <p role="status" className="sr-only">
        {moved && isOpen && listing
          ? `Opened ${listing.directory.name}, ${formatQuantity(listing.total, "item")}`
          : ""}
      </p>

      {error !== null && !current ? (
        <Failure
          error={error}
          what="The folder could not be shown."
          onRetry={retry}
          className="p-3"
        />
      ) : !listing ? (
        <p className="p-3 text-muted-foreground">Reading the folder…</p>
      ) : (
        // In a narrow view both lie on top of each other, so that each keeps its size and scroll
        // position while it is hidden.
        <div className="grid min-h-0 flex-1 grid-cols-[minmax(0,1fr)] grid-rows-[minmax(0,1fr)] @min-[45rem]:grid-cols-[clamp(21rem,42%,46rem)_minmax(0,1fr)]">
          <div
            className={`col-start-1 row-start-1 flex min-h-0 min-w-0 flex-col @min-[45rem]:visible @min-[45rem]:border-r ${view === "list" ? "" : "invisible"}`}
          >
            {current && !listing.directory.complete && (
              <p className="flex gap-2 border-b px-3 py-2 text-sm">
                <CircleAlert aria-hidden className="mt-0.5 size-4 shrink-0 text-destructive" />
                Not everything in this folder could be read, so sizes are lower limits.
              </p>
            )}
            <FolderList
              listing={listing}
              current={current}
              sort={sort}
              onSort={setSort}
              load={load}
              location={location}
              onNavigate={onNavigate}
              onUp={up}
            />
            {error !== null && (
              <Failure
                error={error}
                what="The rest could not be shown."
                onRetry={retry}
                className="border-t p-3"
              />
            )}
          </div>
          <div
            className={`col-start-1 row-start-1 flex min-h-0 min-w-0 flex-col @min-[45rem]:visible @min-[45rem]:col-start-2 ${view === "map" ? "" : "invisible"}`}
          >
            <Treemap
              scanId={scanId}
              location={location}
              name={listing.directory.name}
              onNavigate={onNavigate}
              onUp={up}
            />
          </div>
        </div>
      )}
    </div>
  );
}
