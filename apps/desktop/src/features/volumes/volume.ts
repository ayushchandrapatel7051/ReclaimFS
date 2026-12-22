import { invoke } from "@tauri-apps/api/core";
import type { Volume } from "@/bindings";

export function listVolumes(): Promise<Volume[]> {
  return invoke<Volume[]>("list_volumes");
}
