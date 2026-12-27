import { useId, type ReactNode } from "react";
import type { Action, CleanupPreview, LeftOut, PreviewItem, Reclaimable } from "@/bindings";
import { Name } from "@/components/name";
import { RecoveryPlan } from "@/features/projects/recovery-plan";
import { Command } from "@/features/projects/finding-item";
import { formatReclaimable } from "@/features/projects/describe";
import { formatBytes, formatQuantity } from "@/lib/format";

/** Every item of a preview, then what stays and why. */
export function PreviewList({ preview }: { preview: CleanupPreview }) {
  const { action, items, leftOut } = preview;
  const review = items.filter(({ risk }) => risk !== "low");
  const low = items.filter(({ risk }) => risk === "low");
  return (
    <>
      {/* Only what is about to go to the trash has a risk that was worked out. */}
      {action !== "trash" ? (
        items.length > 0 && <Items heading="Items" items={items} action={action} />
      ) : (
        <>
          {review.length > 0 && (
            <Items heading="Needs a look first" items={review} action={action} />
          )}
          {low.length > 0 && <Items heading="Low risk" items={low} action={action} compact />}
        </>
      )}
      {leftOut.length > 0 && <Stays leftOut={leftOut} />}
      {action === "trash" && items.length > 0 && (
        // The check for programs in use cannot see everything, and the user has to know.
        <p className="mt-3 text-muted-foreground">
          Only your own programs can be checked for whether they use these.
        </p>
      )}
    </>
  );
}

function Section({ heading, children }: { heading: string; children: ReactNode }) {
  const headingId = useId();
  return (
    <section aria-labelledby={headingId} className="mt-3 first:mt-0">
      <h3 id={headingId} className="font-semibold">
        {heading}
      </h3>
      <ul aria-labelledby={headingId}>{children}</ul>
    </section>
  );
}

function Items({
  heading,
  items,
  action,
  compact = false,
}: {
  heading: string;
  items: PreviewItem[];
  action: Action;
  compact?: boolean;
}) {
  return (
    <Section heading={`${heading} (${String(items.length)})`}>
      {items.map((item) => (
        <Item key={item.path} item={item} action={action} compact={compact} />
      ))}
    </Section>
  );
}

function Item({ item, action, compact }: { item: PreviewItem; action: Action; compact: boolean }) {
  const pathId = useId();
  const { what, path, allocatedBytes, stays, goesTo } = item;
  return (
    <li className="border-t py-3 wrap-anywhere">
      <p className="flex flex-wrap justify-between gap-x-4">
        <span className="font-semibold">{what}</span>
        <span className="tabular-nums">{formatBytes(allocatedBytes)}</span>
      </p>
      <p id={pathId} className="text-muted-foreground">
        <Name text={path} />
      </p>
      {stays !== null && (
        <p>
          The copy that stays: <Name text={stays} />
        </p>
      )}
      {action === "restore" && goesTo !== null && goesTo !== path && (
        <p>
          Its old name is taken, so it becomes <Name text={goesTo} />
        </p>
      )}
      {compact ? (
        <details>
          <summary
            aria-describedby={pathId}
            className="mt-1 w-fit cursor-pointer rounded-sm text-[13px] font-semibold text-primary hover:underline focus-visible:outline-2"
          >
            {item.stays === null ? "Details and recovery" : "Details"}
          </summary>
          <Facts item={item} action={action} />
        </details>
      ) : (
        <Facts item={item} action={action} />
      )}
    </li>
  );
}

/** What is known about an item: what it frees, why it needs a look, and how to get it back. */
function Facts({ item, action }: { item: PreviewItem; action: Action }) {
  const { reclaimable, reasons, evidence, restoration, allocatedBytes } = item;
  const { command, downloads } = restoration;
  const frees = formatReclaimable(reclaimable);
  const sizeIsFreed = reclaimable.type === "exact" && reclaimable.bytes === allocatedBytes;
  return (
    <>
      {action === "trash" && (
        <p>Frees {sizeIsFreed ? "all of it" : frees} once removed for good.</p>
      )}
      {action === "purge" && !sizeIsFreed && frees !== "unknown" && <p>Frees {frees}.</p>}
      {reasons.length > 0 && <Sentences label="Reasons" sentences={reasons} />}
      {evidence.length > 0 && (
        <div className="text-muted-foreground">
          <Sentences label="Recognised by" sentences={evidence} />
        </div>
      )}
      {action === "trash" && item.stays === null && (
        <RecoveryPlan path={item.path} restoration={restoration} />
      )}
      {action === "trash" && (
        <p className="text-muted-foreground">
          {command !== null ? (
            <>
              Get it back with <Command text={command} />
              {downloads ? ", which downloads from the network." : ", which downloads nothing."}
            </>
          ) : downloads ? (
            "It is downloaded again when it is needed."
          ) : (
            "No command that makes it again is known."
          )}
        </p>
      )}
    </>
  );
}

function Sentences({ label, sentences }: { label: string; sentences: string[] }) {
  return (
    <ul aria-label={label}>
      {sentences.map((sentence) => (
        <li key={sentence}>{sentence}</li>
      ))}
    </ul>
  );
}

function Stays({ leftOut }: { leftOut: LeftOut[] }) {
  return (
    <Section heading={`Left out: ${formatQuantity(leftOut.length, "item")}`}>
      {leftOut.map(({ path, allocatedBytes, reasons }, index) => (
        // Two paths can read the same, so the position tells them apart.
        <li key={index} className="border-t py-2 wrap-anywhere">
          <p className="flex flex-wrap justify-between gap-x-4">
            <Name text={path} />
            <span className="tabular-nums">{formatBytes(allocatedBytes)}</span>
          </p>
          <Sentences label="Why it stays" sentences={reasons} />
        </li>
      ))}
    </Section>
  );
}

/** What the action gives back, now and later. */
export function Amounts({ preview }: { preview: CleanupPreview }) {
  const { action, freedNow, freedAfterEmptying } = preview;
  if (action === "restore") return <p>Putting back frees no disk space.</p>;
  if (action === "purge") {
    return (
      <>
        <p className="font-semibold">
          This cannot be undone. What is removed for good cannot be put back.
        </p>
        <Amount name="Freed now" value={formatReclaimable(freedNow)} />
        <UpTo amount={freedNow} />
      </>
    );
  }
  return (
    <>
      <Amount name="Freed now" value={formatReclaimable(freedNow)} />
      <Amount name="After emptying the trash" value={formatReclaimable(freedAfterEmptying)} />
      <UpTo amount={freedAfterEmptying} />
    </>
  );
}

/** Why there is only an upper limit. */
function UpTo({ amount }: { amount: Reclaimable }) {
  return (
    amount.type === "atMost" && (
      <p className="text-sm text-pretty text-muted-foreground">
        This filesystem can compress files and let them share disk space, so less may come back.
      </p>
    )
  );
}

export function Amount({ name, value }: { name: string; value: string }) {
  return (
    <p className="flex flex-wrap justify-between gap-x-4">
      <span>{name}:</span> <span className="font-bold tabular-nums">{value}</span>
    </p>
  );
}
