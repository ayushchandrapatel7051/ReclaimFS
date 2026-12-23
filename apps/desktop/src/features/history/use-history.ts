import { useCallback, useState } from "react";
import type { History } from "@/bindings";
import { useAnswer } from "@/lib/use-answer";
import { getHistory } from "./history";

/** The history of a result, shared by everything that shows a part of it. */
export function useHistory(scanId: number) {
  const ask = useCallback(() => getHistory(scanId), [scanId]);
  const { value, error, loading, retry } = useAnswer(ask);
  /** What pinning or removing a snapshot has answered since. */
  const [changed, setChanged] = useState<History | null>(null);
  return { history: changed ?? value, error, loading, retry, onChange: setChanged };
}
