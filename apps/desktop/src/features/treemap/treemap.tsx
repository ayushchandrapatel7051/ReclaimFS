import {
  useCallback,
  useEffect,
  useId,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type KeyboardEvent,
  type MouseEvent,
  type PointerEvent,
} from "react";
import type { SnapshotId, Tile } from "@/bindings";
import { Failure } from "@/components/failure";
import type { Location } from "@/features/explore/location";
import { useAnswer } from "@/lib/use-answer";
import { describeTile } from "./describe";
import { Legend } from "./legend";
import { drawHighlight, drawMap, fontOf, prepare, readTheme, type Theme } from "./draw";
import { buildMap, hitTest, topItem, type Rect, type TreeMap } from "./layout";
import { neighbour, type Direction } from "./neighbour";
import { folderPalette } from "./palette";
import { getTreemap } from "./tiles";
import { MapTooltip } from "./tooltip";
import { useSurface } from "./use-surface";
import { zoom } from "./zoom";

export interface TreemapProps {
  scanId: number;
  onPalette?: (palette: ReadonlyMap<number, number>) => void;
  location: Location;
  /** The snapshot that the sizes are compared with. */
  since: SnapshotId | null;
  /** When the scan of a snapshot was made, in words. */
  momentFor?: (snapshot: SnapshotId) => string;
  /** The snapshot that was to be compared with is gone. */
  onGone?: (snapshot: SnapshotId) => void;
  /** Name of the open folder. */
  name: string;
  /** Highlights another item, or opens another folder. */
  onNavigate: (location: Location) => void;
  /** Opens the folder above. Missing for the scanned folder. */
  onUp?: (() => void) | undefined;
}

const ARROWS: Partial<Record<string, Direction>> = {
  ArrowLeft: "left",
  ArrowRight: "right",
  ArrowUp: "up",
  ArrowDown: "down",
};

/** The space around the pointer that its own picture can take. */
const POINTER = { before: 12, after: 16, below: 24 };

/** The tile under the pointer, on the map that it was found on. */
interface Hover {
  map: TreeMap;
  index: number;
  x: number;
  y: number;
}

/** The tile that the keyboard went to, and where it is in the window. */
interface Reached {
  map: TreeMap;
  index: number;
  rect: Rect;
}

/** A map of everything below the open folder. The area of a tile is the space it uses. */
export function Treemap(props: TreemapProps) {
  const { scanId, location, since, momentFor, onGone, name, onNavigate, onUp } = props;
  const { directory } = location;
  const { onPalette } = props;
  // The answer says what it was compared with, as the old map stays while the next one is read.
  const ask = useCallback(
    async () => ({ tiles: await getTreemap(scanId, directory, since), since }),
    [scanId, directory, since],
  );
  const answer = useAnswer(ask);
  const { loading, retry } = answer;
  const [last, setLast] = useState(answer.value);
  if (answer.value !== null && answer.value !== last) setLast(answer.value);
  // Without its earlier scan the last map stays, and the view around it says what happened.
  const gone = answer.error?.code === "unknown_snapshot";
  const error = gone ? null : answer.error;
  const shown = gone ? last : answer.value;
  const tiles = shown?.tiles ?? null;
  const comparing = shown !== null && shown.since !== null;
  const moment = comparing ? (momentFor?.(shown.since ?? 0) ?? "the earlier scan") : null;

  useEffect(() => {
    if (gone && since !== null) onGone?.(since);
  }, [gone, since, onGone]);

  const palette = useMemo(() => folderPalette(tiles ?? []), [tiles]);
  useEffect(() => {
    onPalette?.(palette);
  }, [onPalette, palette]);

  const [ref, surface] = useSurface();
  const { width, height, ratio, look } = surface;
  const map = useMemo(
    () => (tiles ? buildMap(tiles, width, height) : null),
    [tiles, width, height],
  );
  const canvas = useRef<HTMLCanvasElement>(null);
  const overlay = useRef<HTMLCanvasElement>(null);
  const layers = useRef<HTMLDivElement>(null);
  const theme = useRef<Theme | null>(null);
  const drawn = useRef<TreeMap | null>(null);
  const [hover, setHover] = useState<Hover | null>(null);
  /** A tile for smaller items has no id, so the location cannot say that it is highlighted. */
  const [rest, setRest] = useState<{ tiles: Tile[]; index: number } | null>(null);
  /** Set while the details of the keyboard are to be shown. */
  const [reached, setReached] = useState<Reached | null>(null);
  const id = useId();

  const empty = map !== null && !loading && map.tiles.length <= 1;
  const legend = map !== null && !empty && error === null ? moment : null;
  // The map of the folder before stays visible, but it can no longer be used.
  const usable = loading || empty || gone ? null : map;
  const hovered = usable !== null && hover?.map === usable ? hover : null;
  const active = usable ? activeTile(usable.tiles, location, rest) : null;
  const activeText = usable && active !== null ? describeTile(usable.tiles, active, moment) : null;

  useLayoutEffect(() => {
    const element = canvas.current;
    if (!element || !map) return;
    const context = prepare(element, width, height, ratio);
    if (context) {
      theme.current = readTheme(element.parentElement ?? element);
      // Canvas does not ask for a font by itself. Loading it brings another drawing.
      void document.fonts.load(fontOf(theme.current, false));
      void document.fonts.load(fontOf(theme.current, true));
      drawMap(context, map, theme.current, ratio, palette, comparing);
    }
    const before = drawn.current;
    drawn.current = map;
    if (before && layers.current) zoom(layers.current, before, map);
  }, [map, palette, comparing, width, height, ratio, look]);

  const hoveredIndex = hovered?.index ?? null;
  useLayoutEffect(() => {
    const element = overlay.current;
    if (!element) return;
    const context = prepare(element, width, height, ratio);
    if (!context || !usable || !theme.current) return;
    const mark = (index: number | null, selected: boolean) => {
      const box = index === null ? undefined : usable.boxes[index];
      if (box && theme.current) drawHighlight(context, box, theme.current, ratio, selected);
    };
    mark(active, true);
    if (hoveredIndex !== active) mark(hoveredIndex, false);
  }, [usable, active, hoveredIndex, width, height, ratio, look]);

  // Scrolling or resizing moves the tile away from its details.
  useEffect(() => {
    if (!reached) return;
    const hide = () => {
      setReached(null);
    };
    window.addEventListener("scroll", hide, true);
    window.addEventListener("resize", hide);
    return () => {
      window.removeEventListener("scroll", hide, true);
      window.removeEventListener("resize", hide);
    };
  }, [reached]);

  function pointed(event: MouseEvent<HTMLElement>): number | null {
    if (!usable) return null;
    const bounds = event.currentTarget.getBoundingClientRect();
    return hitTest(usable, event.clientX - bounds.left, event.clientY - bounds.top);
  }

  function point(event: PointerEvent<HTMLElement>) {
    const index = pointed(event);
    setReached(null);
    setHover(
      usable && index !== null ? { map: usable, index, x: event.clientX, y: event.clientY } : null,
    );
  }

  function highlight(map: TreeMap, index: number) {
    const tile = map.tiles[index];
    const child = map.tiles[topItem(map, index)];
    if (tile?.type === "item" && child?.type === "item") {
      setRest(null);
      onNavigate({ directory, selected: { id: tile.id, child: child.id } });
    } else {
      setRest({ tiles: map.tiles, index });
      if (location.selected) onNavigate({ directory, selected: null });
    }
  }

  /** Opens a folder, or the folder that holds anything else. */
  function open(map: TreeMap, index: number) {
    const tile = map.tiles[index];
    if (tile?.type === "item" && tile.kind === "directory") {
      onNavigate({ directory: tile.id, selected: null });
      return;
    }
    const holder = map.tiles[tile?.parent ?? 0];
    // What is directly in the open folder has nowhere else to be shown.
    if (!tile?.parent || holder?.type !== "item") return;
    onNavigate({
      directory: holder.id,
      selected: tile.type === "item" ? { id: tile.id, child: tile.id } : null,
    });
  }

  /** The tile that a key leads to, among the items of the open folder. */
  function target(map: TreeMap, key: string): number | null {
    const items = map.boxes[0]?.children ?? [];
    const real = items.filter((index) => map.tiles[index]?.type === "item");
    const largest = real[0] ?? items[0] ?? null;
    if (key === "Home") return largest;
    if (key === "End") return real.at(-1) ?? largest;
    const direction = ARROWS[key];
    if (!direction) return null;
    return active === null ? largest : neighbour(map.cells, topItem(map, active), direction);
  }

  function press(event: KeyboardEvent<HTMLElement>) {
    if (event.altKey || event.ctrlKey || event.metaKey) return;
    const { key, currentTarget } = event;
    if (key === "Escape" || key === "Backspace") {
      event.preventDefault();
      setHover(null);
      onUp?.();
      return;
    }
    if (key === "Enter") {
      event.preventDefault();
      if (usable && active !== null) open(usable, active);
      return;
    }
    if (!(key in ARROWS) && key !== "Home" && key !== "End") return;
    event.preventDefault();
    setHover(null);
    if (!usable) return;
    const next = target(usable, key);
    if (next === null) return;
    highlight(usable, next);
    setReached(reach(currentTarget, usable, next));
  }

  const tooltip =
    usable && hovered
      ? {
          description: describeTile(usable.tiles, hovered.index, moment),
          avoid: {
            x0: hovered.x - POINTER.before,
            y0: hovered.y - POINTER.before,
            x1: hovered.x + POINTER.after,
            y1: hovered.y + POINTER.below,
          },
        }
      : reached?.map === usable && reached.index === active
        ? { description: activeText, avoid: reached.rect }
        : null;

  const optionId = `${id}-${String(active)}-${String(directory)}`;

  return (
    <div className="relative flex h-full min-h-20 w-full min-w-0 flex-1 flex-col p-1">
      <div
        ref={ref}
        role="listbox"
        aria-label={`Map of ${name}`}
        aria-activedescendant={activeText ? optionId : undefined}
        aria-busy={loading}
        tabIndex={0}
        hidden={error !== null}
        onKeyDown={press}
        onPointerMove={point}
        onPointerLeave={() => {
          setHover(null);
        }}
        onClick={(event) => {
          const index = pointed(event);
          if (usable && index !== null) highlight(usable, index);
        }}
        onDoubleClick={(event) => {
          const index = pointed(event);
          if (usable && index !== null) open(usable, index);
        }}
        onFocus={(event) => {
          if (usable && active !== null && event.currentTarget.matches(":focus-visible")) {
            setReached(reach(event.currentTarget, usable, active));
          }
        }}
        onBlur={() => {
          setReached(null);
        }}
        className="relative min-h-0 min-w-0 flex-1 overflow-hidden rounded-sm outline-offset-2 select-none focus-visible:outline-2"
      >
        {activeText && (
          <div
            id={optionId}
            role="option"
            aria-selected
            aria-posinset={position(usable, active)}
            aria-setsize={usable?.boxes[0]?.children.length}
            className="sr-only"
          >
            {activeText.spoken}
          </div>
        )}
        <div
          ref={layers}
          aria-hidden
          className={`absolute inset-0 origin-top-left transition-opacity motion-reduce:transition-none ${
            // The delay keeps a quick answer from flickering.
            loading ? "opacity-50 delay-150" : ""
          } ${map && !empty ? "" : "invisible"}`}
        >
          <canvas ref={canvas} className="absolute inset-0 size-full" />
          <canvas ref={overlay} className="absolute inset-0 size-full" />
        </div>
      </div>
      {legend !== null && <Legend moment={legend} />}
      {error ? (
        <Failure
          error={error}
          what="The map could not be read."
          onRetry={retry}
          className="absolute inset-0 overflow-auto p-3"
        />
      ) : empty ? (
        <Message>{emptyReason(map.tiles[0])}</Message>
      ) : (
        !map && <Message>Drawing the map…</Message>
      )}
      {tooltip?.description && (
        <MapTooltip description={tooltip.description} avoid={tooltip.avoid} />
      )}
    </div>
  );
}

/** The highlighted tile: the selected one, or else the item of the open folder that holds it. */
function activeTile(
  tiles: Tile[],
  { selected }: Location,
  rest: { tiles: Tile[]; index: number } | null,
): number | null {
  if (!selected) return rest?.tiles === tiles ? rest.index : null;
  const find = (id: number) =>
    tiles.findIndex((tile, index) => index > 0 && tile.type === "item" && tile.id === id);
  const exact = find(selected.id);
  const index = exact === -1 ? find(selected.child) : exact;
  return index === -1 ? null : index;
}

/** The place of a tile among its neighbours, counted from 1. */
function position(map: TreeMap | null, index: number | null): number | undefined {
  if (!map || index === null) return undefined;
  const parent = map.boxes[index]?.parent ?? 0;
  return (map.boxes[parent]?.children.indexOf(index) ?? 0) + 1;
}

/** A tile with its place in the window. */
function reach(element: HTMLElement, map: TreeMap, index: number): Reached | null {
  const box = map.boxes[index];
  if (!box) return null;
  const { left, top } = element.getBoundingClientRect();
  const rect = { x0: left + box.x0, y0: top + box.y0, x1: left + box.x1, y1: top + box.y1 };
  return { map, index, rect };
}

/** Why there is nothing to draw, as far as the folder itself can tell. */
function emptyReason(folder: Tile | undefined): string {
  if (folder?.type !== "item") return "Nothing to draw.";
  if (!folder.complete) return "Nothing to draw. Not everything in this folder could be read.";
  return folder.fileCount === 0
    ? "Nothing to draw. The folder is empty, or nothing in it was measured."
    : "Nothing to draw. Nothing in this folder has a size of its own.";
}

function Message({ children }: { children: string }) {
  return (
    <p
      role="status"
      className="pointer-events-none absolute inset-0 m-auto h-fit max-h-full overflow-hidden p-3 text-center text-sm text-muted-foreground"
    >
      {children}
    </p>
  );
}
