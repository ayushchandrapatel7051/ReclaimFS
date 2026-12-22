import { useEffect, useState } from "react";
import { toCommandError, type UiError } from "./command-error";

interface Answer<T> {
  ask: () => Promise<T>;
  attempt: number;
  value: T | null;
  error: UiError | null;
}

/**
 * Runs `ask`, and again whenever it is another function, so wrap it in `useCallback`. While it runs,
 * `value` is still the last answer. An answer to an older question is dropped.
 */
export function useAnswer<T>(ask: () => Promise<T>) {
  const [attempt, setAttempt] = useState(0);
  const [answer, setAnswer] = useState<Answer<T> | null>(null);

  useEffect(() => {
    let old = false;
    ask().then(
      (value) => {
        if (!old) setAnswer({ ask, attempt, value, error: null });
      },
      (error: unknown) => {
        if (!old) setAnswer({ ask, attempt, value: null, error: toCommandError(error) });
      },
    );
    return () => {
      old = true;
    };
  }, [ask, attempt]);

  const loading = answer?.ask !== ask || answer.attempt !== attempt;
  return {
    value: answer?.value ?? null,
    error: loading ? null : answer.error,
    loading,
    retry: () => {
      setAttempt((previous) => previous + 1);
    },
  };
}
