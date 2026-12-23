import { useEffect } from "react";
import { useAnswer } from "@/lib/use-answer";
import { getCleanupHistory } from "./cleanup";

/**
 * What was cleaned up. It is read again when the window gets the focus, because the trash of the
 * desktop can empty the same folder in the meantime.
 */
export function useCleanupHistory() {
  const answer = useAnswer(getCleanupHistory);
  const { retry } = answer;
  useEffect(() => {
    window.addEventListener("focus", retry);
    return () => {
      window.removeEventListener("focus", retry);
    };
  }, [retry]);
  return answer;
}
