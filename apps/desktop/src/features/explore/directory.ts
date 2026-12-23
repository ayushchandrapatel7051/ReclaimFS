import { invoke } from "@tauri-apps/api/core";
import type { DirectoryPage, NodeId, SnapshotId, Sort } from "@/bindings";

/**
 * Reads one page of a folder: the `limit` items from `offset` on, in the order of `sort`. With `since`,
 * each says how it has changed since that snapshot.
 */
export function getChildren(
  scanId: number,
  directory: NodeId,
  sort: Sort,
  since: SnapshotId | null,
  offset: number,
  limit: number,
): Promise<DirectoryPage> {
  return invoke<DirectoryPage>("get_children", { scanId, directory, sort, since, offset, limit });
}

/** The row of an item in the order of `sort`, counted from 0. `null` if it is not in the folder. */
export function findChild(
  scanId: number,
  directory: NodeId,
  sort: Sort,
  since: SnapshotId | null,
  child: NodeId,
): Promise<number | null> {
  return invoke<number | null>("find_child", { scanId, directory, sort, since, child });
}
