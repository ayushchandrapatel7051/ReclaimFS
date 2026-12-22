import type { CommandError } from "@/bindings";

/** What went wrong with a command. */
export interface UiError {
  /** What the UI reacts to. `unknown` if Tauri itself failed, before it reached the command. */
  code: CommandError["code"] | "unknown";
  /** For people. */
  message: string;
}

/** Turns a rejection into a `UiError`, also when Tauri itself rejected with a string. */
export function toCommandError(error: unknown): UiError {
  if (typeof error === "object" && error !== null && "code" in error && "message" in error) {
    const { code, message } = error;
    // Every command rejects with a `CommandError`, so the code is one of the known ones.
    if (typeof code === "string" && typeof message === "string") return error as CommandError;
  }
  return { code: "unknown", message: error instanceof Error ? error.message : String(error) };
}
