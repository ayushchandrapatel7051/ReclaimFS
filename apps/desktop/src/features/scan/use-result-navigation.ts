import { useEffect, useEffectEvent, useState } from "react";
import type { ResultTab } from "@/components/sidebar";
import { SCANNED_FOLDER, type Location } from "@/features/explore/location";

interface Visit {
  tab: ResultTab;
  location: Location;
}

const overview: Visit = {
  tab: "folders",
  location: { directory: SCANNED_FOLDER, selected: null },
};

/** Back follows visits, including a jump from a search result or another mount.
 * Selecting an item in the same folder does not add a step. */
export function useResultNavigation(initialTab: ResultTab, disk: boolean, onDrives: () => void) {
  const [visit, setVisit] = useState<Visit>({ ...overview, tab: initialTab });
  const [trail, setTrail] = useState<Visit[]>([]);
  const { tab, location } = visit;
  const atMap = tab === "folders" && location.directory === SCANNED_FOLDER;
  const previous = trail.at(-1);
  const destination = previous
    ? previous.tab === "folders" && previous.location.directory === SCANNED_FOLDER
      ? "Entire disk"
      : null
    : atMap
      ? "Disks & drives"
      : "Entire disk";

  function show(next: ResultTab, to = location) {
    if (disk && (tab !== next || location.directory !== to.directory)) {
      if (tab === "folders" && next === "folders" && to.directory === SCANNED_FOLDER) {
        setTrail([]);
      } else if (previous?.tab === next && previous.location.directory === to.directory) {
        setTrail((past) => past.slice(0, -1));
      } else {
        setTrail((past) => [...past, visit]);
      }
    }
    setVisit({ tab: next, location: to });
  }

  function allPartitions() {
    setTrail([]);
    setVisit(overview);
  }

  function back() {
    if (previous) {
      setVisit(previous);
      setTrail((past) => past.slice(0, -1));
    } else if (atMap) {
      onDrives();
    } else {
      allPartitions();
    }
  }

  const goBack = useEffectEvent(back);
  useEffect(() => {
    if (!disk) return;
    function shortcut(event: KeyboardEvent) {
      if (
        event.defaultPrevented ||
        event.ctrlKey ||
        event.metaKey ||
        event.shiftKey ||
        event.repeat
      )
        return;
      if (
        event.target instanceof HTMLElement &&
        (event.target.isContentEditable ||
          event.target.closest("input, textarea, select, [role=dialog]"))
      )
        return;
      if (
        event.altKey
          ? event.key === "ArrowLeft"
          : event.key === "Backspace" || event.key === "BrowserBack"
      ) {
        event.preventDefault();
        goBack();
      }
    }
    function mouse(event: MouseEvent) {
      if (
        event.button === 3 &&
        !event.defaultPrevented &&
        !document.querySelector('[role="dialog"]')
      ) {
        event.preventDefault();
        goBack();
      }
    }
    window.addEventListener("keydown", shortcut);
    window.addEventListener("mouseup", mouse);
    return () => {
      window.removeEventListener("keydown", shortcut);
      window.removeEventListener("mouseup", mouse);
    };
  }, [disk]);

  return { tab, location, show, back, destination, allPartitions };
}
