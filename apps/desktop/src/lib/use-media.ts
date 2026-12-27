import { useMemo, useSyncExternalStore } from "react";

/** For controls whose available choices or keyboard direction change with the layout. */
export function useMedia(query: string) {
  const media = useMemo(() => window.matchMedia(query), [query]);
  return useSyncExternalStore(
    (update) => {
      media.addEventListener("change", update);
      return () => {
        media.removeEventListener("change", update);
      };
    },
    () => media.matches,
  );
}
