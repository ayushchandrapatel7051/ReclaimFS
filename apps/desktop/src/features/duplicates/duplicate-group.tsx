import { FolderOpen } from "lucide-react";
import { memo, useId, useState } from "react";
import type { DuplicateFile, DuplicateGroup } from "@/bindings";
import { PathLine } from "@/components/path-line";
import { Button } from "@/components/ui/button";
import type { Location } from "@/features/explore/location";
import { formatBytes, formatDate, formatQuantity, lastPart } from "@/lib/format";
import { comesBack, PROTECTIONS, whyNothing } from "./describe";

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
  const { files, fileCount, apparentBytes } = group;
  const folded = files.length > SHOWN_FILES + 1;
  const shown = folded && !all ? files.slice(0, SHOWN_FILES) : files;
  const amount = comesBack(group.reclaimable);
  const why = whyNothing(group);
  const unlisted = fileCount - files.length;

  return (
    <li className="border-t py-4">
      {/* Takes the focus when it is the first of the groups that were just added. */}
      <h2
        id={headingId}
        tabIndex={-1}
        className="flex scroll-mt-4 flex-wrap items-baseline gap-x-3 rounded-sm focus-visible:outline-2"
      >
        <span className="text-base font-bold tabular-nums">
          {amount === null ? "Unknown how much comes back" : `${amount} comes back`}
        </span>{" "}
        <span className="text-muted-foreground tabular-nums">
          {formatQuantity(fileCount, "file")}, {formatBytes(apparentBytes)} each
        </span>
      </h2>
      {why !== null && <p className="max-w-prose text-pretty text-muted-foreground">{why}</p>}

      <ul id={listId} aria-labelledby={headingId} className="mt-1">
        {shown.map((file) => (
          <FileItem key={file.id} file={file} onShow={onShow} />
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

function FileItem({ file, onShow }: { file: DuplicateFile; onShow: (to: Location) => void }) {
  const folderId = useId();
  const name = lastPart(file.path);
  const folder = file.path.slice(0, -name.length - 1) || "/";
  const changed = formatDate(file.modified);

  return (
    <li className="-mx-2 flex items-start gap-3 rounded-md px-2 py-1 hover:bg-muted">
      <div className="min-w-0 flex-1">
        <p title={name} className="truncate font-medium">
          <bdi>{name}</bdi>
        </p>
        <PathLine id={folderId} path={folder} className="text-muted-foreground" />
        <p className="text-muted-foreground sm:hidden">Changed {changed}</p>
        <Notes file={file} />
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
