import { useId, useState } from "react";
import type { CleanedItem, CleanupPreview, ItemId } from "@/bindings";
import { Button } from "@/components/ui/button";
import { Checkbox } from "@/components/ui/checkbox";
import { formatBytes, formatCount } from "@/lib/format";
import { previewPurge, previewRestore } from "./cleanup";
import { ItemText, Parts } from "./cleanup-page-list";

interface TrashProps {
  items: CleanedItem[];
  bytes: number | null;
  /** Opens the dialog with this preview. */
  onAsk: (ask: () => Promise<CleanupPreview>) => void;
}

/** What is still in the trash, to put it back or to remove it for good. */
export function Trash({ items, bytes, onAsk }: TrashProps) {
  const [selected, setSelected] = useState<ReadonlySet<ItemId>>(new Set());
  const [beside, setBeside] = useState(false);
  const [createFolders, setCreateFolders] = useState(false);
  const headingId = useId();
  const hintId = useId();
  // What left the trash since it was selected does not count.
  const ids = items.map(({ item }) => item).filter((id) => selected.has(id));
  const all = items.length > 0 && ids.length === items.length;
  const none = ids.length === 0;

  function select(id: ItemId, on: boolean) {
    const next = new Set(selected);
    if (on) next.add(id);
    else next.delete(id);
    setSelected(next);
  }

  function open(ask: () => Promise<CleanupPreview>) {
    if (!none) onAsk(ask);
  }

  return (
    <section aria-labelledby={headingId} className="surface mt-5">
      <h2 id={headingId} className="section-title">
        In the trash
      </h2>
      <p className="text-pretty">
        {bytes === null ? (
          "The total size is unknown."
        ) : (
          <>
            <span className="text-2xl font-bold tracking-tight tabular-nums">
              {formatBytes(bytes)}
            </span>{" "}
            is in the trash.
          </>
        )}{" "}
        This space is not free yet.
      </p>

      <fieldset className="mt-3 space-y-2">
        <legend className="mb-1 font-semibold">When putting back</legend>
        <Option checked={beside} onChange={setBeside}>
          If the old name is taken, put it next to it under another name
        </Option>
        <Option checked={createFolders} onChange={setCreateFolders}>
          If the folder it was in is gone, create it again
        </Option>
      </fieldset>

      <div className="mt-4 pb-2">
        <Option
          checked={all ? true : none ? false : "indeterminate"}
          onChange={(on) => {
            setSelected(new Set(on ? items.map(({ item }) => item) : []));
          }}
        >
          Select all {items.length > 1 && `${formatCount(items.length)} `}in the trash
        </Option>
      </div>
      <Parts label="In the trash" items={items}>
        {(item) => (
          <TrashedItem
            item={item}
            selected={selected.has(item.item)}
            onSelect={(on) => {
              select(item.item, on);
            }}
          />
        )}
      </Parts>

      <div className="sticky bottom-0 flex flex-wrap items-center gap-x-4 gap-y-2 border-t bg-background py-3">
        <p role="status" className="mr-auto">
          {formatCount(ids.length)} selected
        </p>
        <p id={hintId} className="sr-only">
          {none ? "Select something first." : "You see a preview before anything happens."}
        </p>
        {/* aria-disabled instead of disabled, so that the buttons keep the keyboard focus. */}
        <Button
          size="sm"
          aria-disabled={none}
          aria-describedby={hintId}
          className="aria-disabled:opacity-50"
          onClick={() => {
            open(() => previewRestore(ids, { beside, createFolders }));
          }}
        >
          Put back
        </Button>
        <Button
          variant="outline"
          size="sm"
          aria-disabled={none}
          aria-describedby={hintId}
          className="text-destructive hover:text-destructive aria-disabled:opacity-50"
          onClick={() => {
            open(() => previewPurge(ids));
          }}
        >
          Remove for good
        </Button>
      </div>
    </section>
  );
}

function TrashedItem({
  item,
  selected,
  onSelect,
}: {
  item: CleanedItem;
  selected: boolean;
  onSelect: (on: boolean) => void;
}) {
  const pathId = useId();
  return (
    <>
      <Checkbox
        className="mt-0.5"
        checked={selected}
        aria-label={`Select ${item.what}`}
        aria-describedby={pathId}
        onCheckedChange={(on) => {
          onSelect(on === true);
        }}
      />
      <ItemText item={item} pathId={pathId} />
    </>
  );
}

function Option({
  checked,
  onChange,
  children,
}: {
  checked: boolean | "indeterminate";
  onChange: (on: boolean) => void;
  children: React.ReactNode;
}) {
  const id = useId();
  return (
    <div className="flex items-start gap-3">
      <Checkbox
        id={id}
        className="mt-0.5"
        checked={checked}
        onCheckedChange={(on) => {
          onChange(on === true);
        }}
      />
      <label htmlFor={id}>{children}</label>
    </div>
  );
}
