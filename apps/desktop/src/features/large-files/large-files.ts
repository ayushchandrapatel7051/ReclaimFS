import { invoke } from "@tauri-apps/api/core";
import type { LargeFiles } from "@/bindings";

/** Finds the files that use at least `minBytes`, and describes the largest `limit` of them. */
export function listLargeFiles(
  scanId: number,
  minBytes: number,
  limit: number,
): Promise<LargeFiles> {
  return invoke<LargeFiles>("list_large_files", { scanId, minBytes, limit });
}
