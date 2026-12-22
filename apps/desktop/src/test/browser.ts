/**
 * The app in a normal browser, with an invented disk in place of the Rust side. Start `npm run dev` and
 * open /src/test/index.html. The release build does not contain it.
 *
 * These parameters change what the disk is like, for example `?cached=100000&scan=3000`:
 * - `scan`: how long a scan takes, in milliseconds
 * - `latency`: how long every other answer takes, in milliseconds
 * - `cached`: how many files the fullest folder holds
 * - `volumes`: `none` or `error`
 * - `fail`: a command that rejects every call, for example `get_children`
 * - `code`: the error code of that rejection, for example `unknown_scan`
 */
import type { ErrorCode } from "@/bindings";
import { installBackend, VOLUMES, type BackendOptions } from "./backend";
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

installBackend({
  disk: inventedDisk(number("cached", 100_000)),
  volumes: volumes(),
  scanMs: number("scan", 800),
  latencyMs: number("latency", 10),
  failing: failing(),
});
await import("@/main");
