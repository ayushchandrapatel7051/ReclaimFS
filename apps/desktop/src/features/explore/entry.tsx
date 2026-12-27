import { File, FileQuestion, Folder, Link, type LucideIcon } from "lucide-react";
import type { EntryInfo, Kind } from "@/bindings";

const KINDS: Record<Kind, { icon: LucideIcon; label: string }> = {
  directory: { icon: Folder, label: "Folder" },
  file: { icon: File, label: "File" },
  symlink: { icon: Link, label: "Link" },
  other: { icon: FileQuestion, label: "Special file" },
};

/** Shows what an entry is, also to a screen reader. */
export function EntryIcon({ kind, color }: { kind: Kind; color?: string }) {
  const { icon: Icon, label } = KINDS[kind];
  return (
    <>
      <Icon
        aria-hidden
        style={{ color }}
        className={
          kind === "directory"
            ? "size-[17px] shrink-0 fill-current text-primary"
            : "size-4 shrink-0 text-muted-foreground"
        }
      />
      <span className="sr-only">{label}: </span>
    </>
  );
}

/** Says why an entry has no size of its own. `null` if it has one. Such an entry never shows `0 B`. */
export function reasonWithoutSize(
  entry: Pick<EntryInfo, "boundary" | "mounted" | "countedElsewhere">,
): string | null {
  switch (entry.boundary) {
    case "mountPoint":
      return entry.mounted
        ? `Another volume: ${entry.mounted.device}, ${entry.mounted.fileSystem}`
        : "Another volume";
    case "otherFileSystem":
      return "Another filesystem";
    case "excluded":
      return "Excluded";
    case null:
      return entry.countedElsewhere ? "Counted at another name" : null;
  }
}
