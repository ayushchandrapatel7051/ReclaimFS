import type { UiError } from "@/lib/command-error";
import { Notice } from "./notice";
import { Button } from "./ui/button";

interface FailureProps {
  error: UiError;
  /** What did not work, as a sentence. */
  what: string;
  onRetry: () => void;
  className: string;
}

/** Why a part of the open result is missing, and what the user can do about it. */
export function Failure({ error, what, onRetry, className }: FailureProps) {
  return (
    <Notice role="alert" className={className}>
      {error.code === "unknown_scan" ? (
        <p>This result is no longer in memory. Use Scan again to make a new one.</p>
      ) : (
        <>
          <p>
            {what} The system reported: {error.message}
          </p>
          <Button variant="outline" size="sm" className="mt-2" onClick={onRetry}>
            Try again
          </Button>
        </>
      )}
    </Notice>
  );
}
