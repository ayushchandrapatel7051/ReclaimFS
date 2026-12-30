import { Channel, invoke } from "@tauri-apps/api/core";
import type { PartitionReport, Drive, ScanEvent, ScanReport, ScanRoot } from "@/bindings";

/** The last scan that finished. Rust keeps exactly this one in memory. */
export interface FinishedScan {
  drive?: Drive;
  partitions?: PartitionReport[];
  scanId: number;
  /** The folder that was picked, to scan it again. */
  root: ScanRoot;
  report: ScanReport;
  finishedAt: Date;
}

/** Opens the folder dialog. Resolves with `null` when it was closed. */
export function pickRoot(): Promise<ScanRoot | null> {
  return invoke<ScanRoot | null>("pick_root");
}

/** Resolves with the scan id. Events can arrive before it does. */
export function startScan(rootId: number, onEvent: (event: ScanEvent) => void): Promise<number> {
  const channel = new Channel<ScanEvent>();
  channel.onmessage = onEvent;
  return invoke<number>("start_scan", { rootId, onEvent: channel });
}

export function cancelScan(scanId: number): Promise<void> {
  return invoke("cancel_scan", { scanId });
}
