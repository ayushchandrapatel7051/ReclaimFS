import { invoke } from "@tauri-apps/api/core";
import type { AnalysisReport } from "@/bindings";

/**
 * What developer tools have put into the scanned folder, and what all of its space is for. The first
 * call for a scan takes a while, because Git is asked about every repository.
 */
export function getAnalysis(scanId: number): Promise<AnalysisReport> {
  return invoke<AnalysisReport>("get_analysis", { scanId });
}
