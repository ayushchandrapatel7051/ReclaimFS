/**
 * The app in a normal browser, with an invented disk in place of the Rust side. Start `npm run dev` and
 * open /src/test/index.html. The release build does not contain it.
 *
 * These parameters change what the disk is like, for example `?cached=100000&scan=3000`:
 * - `scan`: how long a scan takes, in milliseconds
 * - `search`: how long a search for duplicates takes, in milliseconds
 * - `latency`: how long every other answer takes, in milliseconds
 * - `cached`: how many files the fullest folder holds
 * - `pairs`: how many more groups of duplicates there are
 * - `keep`: a folder that the user keeps already
 * - `earlier`: how many earlier scans of the folder there are, at most 12
 * - `folders`: how many folders were scanned before, at most 6, in place of the one of the disk
 * - `problem`: why a scan could not be saved for later comparisons
 * - `snapshots`: `off` if the settings say that scans are not saved
 * - `cleanup`: how long a cleanup takes, in milliseconds
 * - `changed`: a path that a cleanup finds changed since its preview
 * - `cleaned`: how many things were cleaned up before
 * - `volumes`: `none` or `error`
 * - `fail`: a command that rejects every call, for example `get_children`
 * - `code`: the error code of that rejection, for example `unknown_scan`
 */
import type { ErrorCode } from "@/bindings";
import { installBackend, SCANNED, VOLUMES, type BackendOptions } from "./backend";
import { inventedDisk } from "./disk";

const parameters = new URLSearchParams(window.location.search);
const number = (name: string, otherwise: number) => Number(parameters.get(name) ?? otherwise);

function volumes(): BackendOptions["volumes"] {
  switch (parameters.get("volumes")) {
    case "none":
      return [];
    case "error":
      return {
        code: "volumes_unreadable",
        message: "could not read /proc/self/mountinfo: Permission denied (os error 13)",
      };
    default:
      return VOLUMES;
  }
}

function failing(): BackendOptions["failing"] {
  const command = parameters.get("fail");
  if (command === null) return {};
  const code = (parameters.get("code") ?? "scan_failed") as ErrorCode;
  return { [command]: { code, message: "Input/output error (os error 5)" } };
}

const kept = parameters.get("keep");
const folders = parameters.get("folders");
const changed = parameters.get("changed");

installBackend({
  settings: {
    exclude: ["/data/backups/old", "*.iso"],
    keep: kept === null ? [] : [kept],
    snapshots: parameters.get("snapshots") !== "off",
  },
  earlier: number("earlier", 12),
  ...(folders !== null && { scanned: SCANNED.slice(0, Number(folders)) }),
  problem: parameters.get("problem"),
  disk: inventedDisk(number("cached", 100_000), number("pairs", 0)),
  volumes: volumes(),
  scanMs: number("scan", 800),
  searchMs: number("search", 2000),
  latencyMs: number("latency", 10),
  cleanupMs: number("cleanup", 1500),
  changed: changed === null ? [] : [changed],
  cleaned: number("cleaned", 0),
  failing: failing(),
});
await import("@/main");
