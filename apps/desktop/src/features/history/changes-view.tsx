import { ChevronDown } from "lucide-react";
import { useState } from "react";
import type { History, Snapshot, SnapshotId } from "@/bindings";
import { Failure } from "@/components/failure";
import { Notice } from "@/components/notice";
import type { Location } from "@/features/explore/location";
import type { UiError } from "@/lib/command-error";
import { ComparisonView } from "./comparison-view";
import { momentOf } from "./describe";
import { EarlierScans } from "./earlier-scans";
import { compareFrom, pairOf, type Choice, type Pair } from "./pair";
import { Timeline } from "./timeline";

export interface ChangesViewProps {
  disk?: boolean;
  scanId: number;
  /** `null` while it is read, and after a failure. */
  history: History | null;
  error: UiError | null;
  onRetry: () => void;
  /** Takes what pinning or removing a snapshot has answered. */
  onHistory: (history: History) => void;
  /** Shows an item in its folder. */
  onShow: (location: Location) => void;
}

/** How the folder has grown over time, and what explains the change between two scans. */
export function ChangesView({
  disk,
  scanId,
  history,
  error,
  onRetry,
  onHistory,
  onShow,
}: ChangesViewProps) {
  const [choice, setChoice] = useState<Choice>({ earlier: null, later: null });

  if (error) {
    return (
      <Failure
        error={error}
        what="The earlier scans could not be read."
        onRetry={onRetry}
        className=""
      />
    );
  }
  if (!history) {
    return (
      <p role="status" className="text-sm text-muted-foreground">
        Reading earlier scans…
      </p>
    );
  }

  const { enabled, current, snapshots, problem } = history;
  const pair = pairOf(snapshots, current, choice);

  return (
    // WebKitGTK lays the scroll bar over the content, where it would take the clicks on the buttons.
    // So it goes into the margin of the page.
    <div className="relative -mr-4 min-h-0 flex-1 overflow-y-auto pr-5.5 pb-1 text-sm sm:-mr-6 sm:pr-6">
      {problem !== null && (
        <Notice className="mb-3">
          <p>There is a problem with the earlier scans: {problem}</p>
        </Notice>
      )}
      {!enabled && (
        <p className="mb-3 max-w-prose text-pretty">
          Scans are not being saved, so this one is not among them. You can turn saving on in
          Settings.
        </p>
      )}

      {pair ? (
        <>
          <div className="surface">
            <h2 className="section-title mb-3">Space over time</h2>
            <Timeline
              snapshots={snapshots}
              pair={pair}
              onChoose={(id) => {
                setChoice(compareFrom(snapshots, pair, id));
              }}
            />
            <Selects snapshots={snapshots} current={current} pair={pair} onChoose={setChoice} />
          </div>
          <ComparisonView
            scanId={scanId}
            earlier={pair.earlier.id}
            later={pair.later.id}
            current={current}
            onShow={onShow}
          />
        </>
      ) : (
        // Without a problem and with saving on, there is nothing to say but this.
        enabled &&
        problem === null && (
          <p className="max-w-prose text-pretty">
            {disk ? (
              "Scan this disk again with the same mounted partitions and exclusions to see what changed."
            ) : (
              <>
                {snapshots.length === 0 ? "" : "This is the only saved scan of this folder. "}
                The next scan will show what has changed.
              </>
            )}
          </p>
        )
      )}

      {/* Always in the same place, so that the focus stays when the last comparison goes. */}
      <EarlierScans scanId={scanId} history={history} onHistory={onHistory} />
    </div>
  );
}

/**
 * The two scans to compare. Neither choice can be wrong: the newest scan is not offered as the earlier
 * one, nor the oldest as the later one, and the other select moves where it has to.
 */
function Selects({
  snapshots,
  current,
  pair,
  onChoose,
}: {
  snapshots: Snapshot[];
  current: SnapshotId | null;
  pair: Pair;
  onChoose: (choice: Choice) => void;
}) {
  return (
    <div className="mt-3 flex flex-wrap items-center gap-x-4 gap-y-2">
      <Select
        label="Compare"
        hidden="the earlier scan"
        value={pair.earlier.id}
        options={snapshots.slice(1)}
        current={current}
        onChange={(id) => {
          onChoose(compareFrom(snapshots, pair, id));
        }}
      />
      <Select
        label="with"
        hidden="the later scan"
        value={pair.later.id}
        options={snapshots.slice(0, -1)}
        current={current}
        onChange={(id) => {
          // The earlier one stays if it is still older. Otherwise the usual one takes its place.
          onChoose({ earlier: pair.earlier.id, later: id });
        }}
      />
    </div>
  );
}

function Select({
  label,
  hidden,
  value,
  options,
  current,
  onChange,
}: {
  label: string;
  /** The rest of the name, for screen readers. */
  hidden: string;
  value: SnapshotId;
  options: Snapshot[];
  current: SnapshotId | null;
  onChange: (id: SnapshotId) => void;
}) {
  return (
    <label className="relative flex items-center gap-2">
      <span className="text-muted-foreground">
        {label} <span className="sr-only">{hidden}</span>
      </span>
      {/* The look of WebKitGTK ignores the colours of the page. */}
      <span className="relative">
        <select
          value={value}
          onChange={(event) => {
            onChange(Number(event.target.value));
          }}
          className="h-8 appearance-none rounded-md border border-input bg-popover pr-8 pl-2.5 text-popover-foreground tabular-nums focus-visible:outline-2"
        >
          {options.map((snapshot) => (
            <option key={snapshot.id} value={snapshot.id}>
              {momentOf(snapshot)}
              {snapshot.id === current ? " (this scan)" : ""}
            </option>
          ))}
        </select>
        <ChevronDown
          aria-hidden
          className="pointer-events-none absolute top-2 right-2 size-4 text-muted-foreground"
        />
      </span>
    </label>
  );
}
