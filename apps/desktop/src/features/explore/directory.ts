import { invoke } from "@tauri-apps/api/core";
import type { DirectoryPage, NodeId, Sort } from "@/bindings";

/** Reads one page of a folder: the `limit` items from `offset` on, in the order of `sort`. */
export function getChildren(
  scanId: number,
  directory: NodeId,
  sort: Sort,
  offset: number,
  limit: number,
): Promise<DirectoryPage> {
  return invoke<DirectoryPage>("get_children", { scanId, directory, sort, offset, limit });
}

/** The row of an item in the order of `sort`, counted from 0. `null` if it is not in the folder. */
export function findChild(
  scanId: number,
  directory: NodeId,
  sort: Sort,
  child: NodeId,
): Promise<number | null> {
  return invoke<number | null>("find_child", { scanId, directory, sort, child });
}
