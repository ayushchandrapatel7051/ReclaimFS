import { FolderOpen } from "lucide-react";
import { memo, useId, useState } from "react";
import type { DuplicateFile, DuplicateGroup } from "@/bindings";
import { Name } from "@/components/name";
import { PathLine } from "@/components/path-line";
import { Button } from "@/components/ui/button";
import { Checkbox } from "@/components/ui/checkbox";
import { useSelection } from "@/features/cleanup/selection";
import type { Location } from "@/features/explore/location";
import { formatBytes, formatDate, formatQuantity, lastPart } from "@/lib/format";
import { comesBack, PROTECTIONS, whyNothing } from "./describe";
import { canGo, choiceOf, othersThan, picked } from "./picking";

/** A group with up to one file more than this is shown whole: a button for one file is no help. */
const SHOWN_FILES = 5;
/** How many other names of a file are written out. */
const SHOWN_NAMES = 3;

interface GroupProps {
  group: DuplicateGroup;
  onShow: (location: Location) => void;
}

/** Files with the same content. They are equal: nothing here says which one is the original. */
export const Group = memo(function Group({ group, onShow }: GroupProps) {
  const [all, setAll] = useState(false);
  const headingId = useId();
  const listId = useId();
  const selection = useSelection();
  const { files, fileCount, apparentBytes } = group;
  const folded = files.length > SHOWN_FILES + 1;
  const shown = folded && !all ? files.slice(0, SHOWN_FILES) : files;
  const amount = comesBack(group.reclaimable);
  const why = whyNothing(group);
  const unlisted = fileCount - files.length;
  const { count, lastLeft } = picked(group, selection.has);
  const stay = fileCount - count;

  function keepOnly(file: DuplicateFile) {
    selection.set(othersThan(group, file), true);
    selection.set([choiceOf(file)], false);
    // Nothing is selected that is not shown.
    setAll(true);
  }

  return (
    <li className="surface">
      {/* Takes the focus when it is the first of the groups that were just added. */}
      <h2
        id={headingId}
        tabIndex={-1}
        className="flex scroll-mt-4 flex-wrap items-baseline gap-x-3 rounded-sm focus-visible:outline-2"
      >
        <span className="text-base font-bold tabular-nums">
          {amount === null ? "Reclaimable space unknown" : `${amount} can be freed`}
        </span>{" "}
        <span className="text-muted-foreground tabular-nums">
          {formatQuantity(fileCount, "file")}, {formatBytes(apparentBytes)} each
        </span>
      </h2>
      {why !== null && <p className="max-w-prose text-pretty text-muted-foreground">{why}</p>}

      {count > 0 && (
        <p className="font-medium">
          {formatQuantity(count, "file")} {count === 1 ? "goes" : "go"} to the trash, {stay}{" "}
          {stay === 1 ? "stays" : "stay"}.
        </p>
      )}

      <ul id={listId} aria-labelledby={headingId} className="mt-1">
        {shown.map((file) => (
          <FileItem
            key={file.id}
            file={file}
            selected={canGo(file) && selection.has(choiceOf(file))}
            last={lastLeft && !selection.has(choiceOf(file))}
            onSelect={(on) => {
              selection.set([choiceOf(file)], on);
            }}
            onKeepOnly={
              !selection.readOnly && othersThan(group, file).length > 0
                ? () => {
                    keepOnly(file);
                  }
                : null
            }
            onShow={onShow}
          />
        ))}
      </ul>
      {(all || !folded) && unlisted > 0 && (
        <p className="text-muted-foreground">
          {formatQuantity(unlisted, "more file")} {unlisted === 1 ? "is" : "are"} not listed.
        </p>
      )}
      {folded && (
        <Button
          variant="link"
          size="sm"
          aria-expanded={all}
          aria-controls={listId}
          aria-describedby={headingId}
          className="-ml-2.5 scroll-my-2"
          onClick={() => {
            setAll(!all);
          }}
        >
          {all
            ? "Show fewer files"
            : `Show ${formatQuantity(files.length - SHOWN_FILES, "more file")}`}
        </Button>
      )}
    </li>
  );
});

interface FileProps {
  file: DuplicateFile;
  selected: boolean;
  /** Whether it is the only one of its group that is not selected. */
  last: boolean;
  onSelect: (on: boolean) => void;
  /** `null` if no other file of the group could go. */
  onKeepOnly: (() => void) | null;
  onShow: (to: Location) => void;
}

function FileItem({ file, selected, last, onSelect, onKeepOnly, onShow }: FileProps) {
  const folderId = useId();
  const lastId = useId();
  const { readOnly } = useSelection();
  const name = lastPart(file.path);
  const folder = file.path.slice(0, -name.length - 1) || "/";
  const changed = formatDate(file.modified);

  return (
    <li className="-mx-2 flex items-start gap-3 rounded-md px-2 py-1 hover:bg-muted">
      {!readOnly && canGo(file) ? (
        // aria-disabled instead of disabled, so that it keeps the focus and says why.
        <Checkbox
          className="mt-0.5"
          checked={selected}
          aria-disabled={last}
          aria-label={`Select ${name}`}
          aria-describedby={last ? `${folderId} ${lastId}` : folderId}
          onCheckedChange={(on) => {
            if (!last) onSelect(on === true);
          }}
        />
      ) : (
        <span className="size-4 shrink-0" />
      )}
      <div className="min-w-0 flex-1">
        <p title={name} className="truncate font-medium">
          <Name text={name} />
        </p>
        <PathLine id={folderId} path={folder} className="text-muted-foreground" />
        <p className="text-muted-foreground sm:hidden">Changed {changed}</p>
        <Notes file={file} />
        {last && canGo(file) && (
          <p id={lastId}>This one stays: at least one file of a group has to.</p>
        )}
        {onKeepOnly && (
          <Button
            variant="link"
            size="xs"
            className="-ml-2 scroll-my-2"
            aria-describedby={folderId}
            onClick={onKeepOnly}
          >
            Keep only this one
          </Button>
        )}
      </div>
      <p className="hidden shrink-0 text-right whitespace-nowrap text-muted-foreground tabular-nums sm:block">
        <span className="sr-only">Changed </span>
        {changed}
      </p>
      <Button
        variant="ghost"
        size="icon-sm"
        className="-mt-1"
        aria-label={`Show ${name} in its folder`}
        aria-describedby={folderId}
        title="Show in folder"
        onClick={() => {
          onShow({ directory: file.directory, selected: { id: file.id, child: file.id } });
        }}
      >
        <FolderOpen aria-hidden />
      </Button>
    </li>
  );
}

/** What matters about this one file, if anything does. */
function Notes({ file }: { file: DuplicateFile }) {
  const { otherNames, otherNameCount, outsideNameCount, sharesSpace } = file;
  const unwritten = otherNameCount - Math.min(otherNames.length, SHOWN_NAMES);

  return (
    <div className="max-w-prose wrap-anywhere">
      {otherNameCount > 0 && (
        <>
          <p>The same file also has {otherNameCount === 1 ? "this name" : "these names"}:</p>
          {otherNames.slice(0, SHOWN_NAMES).map((path, index) => (
            // Two names can read the same, so the position tells them apart.
            <PathLine key={index} path={path} className="pl-3 text-muted-foreground" />
          ))}
          {unwritten > 0 && <p className="pl-3 text-muted-foreground">and {unwritten} more</p>}
        </>
      )}
      {outsideNameCount > 0 && (
        <p>
          Has {formatQuantity(outsideNameCount, "more name")} outside of the scanned folder, so
          removing it here frees nothing.
        </p>
      )}
      {sharesSpace && <p>Shares disk space with another file.</p>}
      {file.protected !== null && <p>{PROTECTIONS[file.protected]}</p>}
    </div>
  );
}
