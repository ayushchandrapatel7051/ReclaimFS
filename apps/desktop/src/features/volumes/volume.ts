import { invoke } from "@tauri-apps/api/core";
import type { BrowsePage, Drive, Listing } from "@/bindings";

export function listVolumes(): Promise<Drive[]> {
  return invoke<Drive[]>("list_volumes");
}

export function browseVolume(rootId: number, directory: number): Promise<Listing> {
  return invoke<Listing>("browse_volume", { rootId, directory });
}

export function closeListing(listing: number): Promise<void> {
  return invoke("close_listing", { listing });
}

export function browsePage(
  listing: number,
  filter: string,
  hidden: boolean,
  offset: number,
): Promise<BrowsePage> {
  return invoke<BrowsePage>("browse_page", { listing, filter, hidden, offset });
}
