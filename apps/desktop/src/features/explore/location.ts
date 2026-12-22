import type { NodeId } from "@/bindings";

/** The folder that was scanned. */
export const SCANNED_FOLDER: NodeId = 0;

/** The highlighted item. One that was picked on the map can be deep inside the open folder. */
export interface Selection {
  id: NodeId;
  /** The item of the open folder that is the highlighted one or holds it. */
  child: NodeId;
}

/** Where the user is in the result of a scan. The list and the map always show the same place. */
export interface Location {
  /** The open folder. The list shows what is in it, and the map shows everything below it. */
  directory: NodeId;
  selected: Selection | null;
}
