import { invoke } from "@tauri-apps/api/core";

/**
 * A mounted, device-backed filesystem. Mirrors `reclaimfs_core::volumes::Volume`.
 *
 * `totalBytes` always equals `usedBytes + reservedBytes + availableBytes`.
 */
export interface Volume {
  /** For display only. Bytes that are not valid UTF-8 are already replaced. */
  mountPoint: string;
  device: string;
  fileSystem: string;
  totalBytes: number;
  usedBytes: number;
  availableBytes: number;
  /** Free space that the filesystem holds back. */
  reservedBytes: number;
  readOnly: boolean;
}

export function listVolumes(): Promise<Volume[]> {
  return invoke<Volume[]>("list_volumes");
}
