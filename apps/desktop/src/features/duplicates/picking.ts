import type { Choice, DuplicateFile, DuplicateGroup } from "@/bindings";

export const choiceOf = ({ id }: DuplicateFile): Choice => ({ type: "copy", id });

/**
 * Whether a file can be selected. A protected one stays anyway, and removing one with a name outside of
 * the scan would free nothing.
 */
export function canGo(file: DuplicateFile): boolean {
  return file.protected === null && file.outsideNameCount === 0;
}

/**
 * How many files of the group are selected, and whether only one is left. That one cannot be selected.
 * Files that are not listed always stay, so they count.
 */
export function picked(group: DuplicateGroup, has: (choice: Choice) => boolean) {
  const count = group.files.filter((file) => canGo(file) && has(choiceOf(file))).length;
  return { count, lastLeft: group.fileCount - count === 1 };
}

/** The other listed files that can go if `kept` is the one to keep. */
export function othersThan(group: DuplicateGroup, kept: DuplicateFile): Choice[] {
  return group.files.filter((file) => file.id !== kept.id && canGo(file)).map(choiceOf);
}
