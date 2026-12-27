import type { ItemResult, RunReport } from "@/bindings";
import { Name } from "@/components/name";
import { formatReclaimable } from "@/features/projects/describe";
import { formatBytes } from "@/lib/format";
import { Amount } from "./dialog-preview";
import { DONE_HEADINGS, NOT_DONE, outcome } from "./dialog-words";

/** What a run has done, what it has not and why, and what that means for the disk space. */
export function RunResult({ report }: { report: RunReport }) {
  const { action, items, stopped, expected, measuredBytes } = report;
  const done = items.filter(({ state }) => state === "done");
  const unsure = items.filter(({ state }) => state === "started");
  const rest = items.filter(({ state }) => state !== "done" && state !== "started");
  // Less came back than was certain.
  const certain = expected.type === "exact" || expected.type === "atLeast" ? expected.bytes : 0;
  const short = measuredBytes !== null && measuredBytes < certain;
  return (
    <>
      <p className="rounded-xl bg-secondary p-4 font-semibold text-secondary-foreground">
        {outcome(action, items)}
      </p>
      {stopped !== null && <p>It stopped early. {stopped}</p>}
      {action === "trash" && done.length > 0 && (
        <p className="mt-2">
          The disk space is free only once the trash is emptied. To remove these for good, or to put
          them back, open Cleanups on the overview.
        </p>
      )}
      {action === "purge" && (
        <div className="mt-2">
          <Amount name="Expected to be freed" value={formatReclaimable(expected)} />
          <Amount
            name="Measured"
            value={measuredBytes === null ? "unknown" : formatBytes(measuredBytes)}
          />
          {short && (
            <p>
              Open files, snapshots or copies that share disk space can keep some of it in use.
              Other programs change the free space too.
            </p>
          )}
        </div>
      )}
      {unsure.length > 0 && <Results heading="Not certain" items={unsure} />}
      {rest.length > 0 && <Results heading={NOT_DONE[action]} items={rest} />}
      {done.length > 0 && <Results heading={DONE_HEADINGS[action]} items={done} />}
    </>
  );
}

function Results({ heading, items }: { heading: string; items: ItemResult[] }) {
  return (
    <>
      <h3 className="mt-3 font-semibold">{heading}</h3>
      <ul aria-label={heading}>
        {items.map(({ item, what, path, allocatedBytes, detail }) => (
          <li key={item} className="border-t py-2 wrap-anywhere">
            <p className="flex flex-wrap justify-between gap-x-4">
              <span>{what}</span>
              <span className="tabular-nums">{formatBytes(allocatedBytes)}</span>
            </p>
            <p className="text-muted-foreground">
              <Name text={path} />
            </p>
            {detail !== null && <p>{detail}</p>}
          </li>
        ))}
      </ul>
    </>
  );
}
