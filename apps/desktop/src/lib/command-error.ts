/** What every command rejects with. Mirrors the error type of the desktop shell. */
export interface CommandError {
  /** What the UI reacts to, such as `scan_already_running`. */
  code: string;
  /** For people. */
  message: string;
}

/** Turns a rejection into a `CommandError`, also when Tauri itself rejected with a string. */
export function toCommandError(error: unknown): CommandError {
  if (typeof error === "object" && error !== null && "code" in error && "message" in error) {
    const { code, message } = error;
    if (typeof code === "string" && typeof message === "string") return { code, message };
  }
  return { code: "unknown", message: error instanceof Error ? error.message : String(error) };
}
