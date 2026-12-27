import { useId, useLayoutEffect, useRef, useState, type KeyboardEvent } from "react";
import type { Snapshot, SnapshotId } from "@/bindings";
import { formatBytes, formatDate, formatSize, formatTime } from "@/lib/format";
import { momentOf } from "./describe";
import type { Pair } from "./pair";
import { sizeAxis } from "./scale";

const HEIGHT = 168;
/** Room for the sizes on the left, the marks on top and the dates below. */
const PADDING = { left: 76, right: 28, top: 20, bottom: 24 };

interface TimelineProps {
  /** Newest first, at least two. */
  snapshots: Snapshot[];
  pair: Pair;
  onChoose: (id: SnapshotId) => void;
}

/** Disk space of the scanned folder over time: one line, with a point for each scan. */
export function Timeline({ snapshots, pair, onChoose }: TimelineProps) {
  const [box, width] = useWidth();
  /** The scan that the pointer or the keyboard is on. */
  const [hovered, setHovered] = useState<SnapshotId | null>(null);
  const [focused, setFocused] = useState<SnapshotId | null>(null);
  const [hasFocus, setHasFocus] = useState(false);
  const prefix = useId();
  const hintId = useId();

  const points = snapshots.toReversed();
  const first = points[0]?.takenAt ?? 0;
  const last = points.at(-1)?.takenAt ?? 0;
  const axis = sizeAxis(points.map(({ allocatedBytes }) => allocatedBytes));
  const right = width - PADDING.right;
  const bottom = HEIGHT - PADDING.bottom;
  const x = (takenAt: number) =>
    PADDING.left + ((takenAt - first) / Math.max(1, last - first)) * (right - PADDING.left);
  const y = (bytes: number) =>
    bottom - ((bytes - axis.min) / Math.max(1, axis.max - axis.min)) * (bottom - PADDING.top);

  // Where the keyboard starts: on the scan that is compared from.
  const active = points.find(({ id }) => id === focused) ?? pair.earlier;
  const shown = points.find(({ id }) => id === hovered) ?? (hasFocus ? active : undefined);

  /** The scan whose moment is closest, so that nobody has to hit a small point. */
  function nearest(clientX: number): SnapshotId | null {
    const at = clientX - (box.current?.getBoundingClientRect().left ?? 0);
    let found: Snapshot | undefined;
    for (const point of points) {
      if (!found || Math.abs(x(point.takenAt) - at) < Math.abs(x(found.takenAt) - at)) {
        found = point;
      }
    }
    return found?.id ?? null;
  }

  function onKeyDown(event: KeyboardEvent) {
    const at = points.findIndex(({ id }) => id === active.id);
    const to: Partial<Record<string, number>> = {
      ArrowLeft: at - 1,
      ArrowRight: at + 1,
      Home: 0,
      End: points.length - 1,
    };
    const next = to[event.key];
    if (next !== undefined) {
      event.preventDefault();
      setHovered(null);
      setFocused(points[Math.min(points.length - 1, Math.max(0, next))]?.id ?? null);
    } else if (event.key === "Enter" || event.key === " ") {
      event.preventDefault();
      setFocused(active.id);
      onChoose(active.id);
    }
  }

  const line = points
    .map(({ takenAt, allocatedBytes }) => `${String(x(takenAt))},${String(y(allocatedBytes))}`)
    .join(" ");
  const sameDay = formatDate(first) === formatDate(last);
  const dates: { at: number; anchor: "start" | "middle" | "end" }[] = [
    { at: first, anchor: "start" },
    { at: last, anchor: "end" },
  ];
  if (width >= 520 && first !== last) dates.push({ at: (first + last) / 2, anchor: "middle" });

  return (
    <div className="relative">
      <p id={hintId} className="sr-only">
        Arrow keys move between scans. Enter compares from the scan.
      </p>
      <div
        ref={box}
        role="listbox"
        tabIndex={0}
        aria-label="Disk space over time"
        aria-orientation="horizontal"
        aria-describedby={hintId}
        aria-activedescendant={`${prefix}${String(active.id)}`}
        className="cursor-pointer rounded-md -outline-offset-2 focus-visible:outline-2"
        onKeyDown={onKeyDown}
        onFocus={() => {
          setHasFocus(true);
        }}
        onBlur={() => {
          setHasFocus(false);
        }}
        onPointerMove={(event) => {
          setHovered(nearest(event.clientX));
        }}
        onPointerLeave={() => {
          setHovered(null);
        }}
        onClick={(event) => {
          const id = nearest(event.clientX);
          if (id === null) return;
          setFocused(id);
          onChoose(id);
        }}
      >
        <svg width={width} height={HEIGHT} className="block text-xs tabular-nums">
          <g aria-hidden className="fill-muted-foreground">
            {axis.ticks.map((tick) => (
              <g key={tick}>
                <line
                  x1={PADDING.left}
                  x2={right}
                  y1={y(tick)}
                  y2={y(tick)}
                  className="stroke-border"
                  strokeDasharray="3 3"
                />
                <text x={PADDING.left - 10} y={y(tick) + 4} textAnchor="end">
                  {formatBytes(tick, axis.unit)}
                </text>
              </g>
            ))}
            {dates.map(({ at, anchor }) => (
              <text
                key={anchor}
                x={first === last && anchor === "end" ? right : x(at)}
                y={HEIGHT - 6}
                textAnchor={anchor}
              >
                {sameDay ? formatTime(new Date(at * 1000)) : formatDate(at)}
              </text>
            ))}
            {/* The two that are compared. "From" stands left of its line and "To" right of its
                own, so that they never cover each other. */}
            {[
              { snapshot: pair.earlier, word: "From", anchor: "end" as const, shift: -4 },
              { snapshot: pair.later, word: "To", anchor: "start" as const, shift: 4 },
            ].map(({ snapshot, word, anchor, shift }) => (
              <g key={word} data-mark={word}>
                <line
                  x1={x(snapshot.takenAt)}
                  x2={x(snapshot.takenAt)}
                  y1={4}
                  y2={bottom}
                  className="stroke-foreground"
                />
                <text
                  x={x(snapshot.takenAt) + shift}
                  y={12}
                  textAnchor={anchor}
                  className="fill-foreground font-semibold"
                >
                  {word}
                </text>
              </g>
            ))}
          </g>
          <defs>
            <linearGradient id={`area-${prefix}`} x1="0" y1="0" x2="0" y2="1">
              <stop stopColor="var(--primary)" stopOpacity=".24" />
              <stop stopColor="var(--primary)" offset="1" stopOpacity=".02" />
            </linearGradient>
          </defs>
          <polygon
            aria-hidden
            className="forced-colors:hidden"
            points={`${String(x(first))},${String(bottom)} ${line} ${String(x(last))},${String(bottom)}`}
            fill={`url(#area-${prefix})`}
          />
          <polyline
            aria-hidden
            points={line}
            fill="none"
            strokeWidth={2}
            strokeLinejoin="round"
            strokeLinecap="round"
            className="stroke-used"
          />
          {points.map((point) => {
            const compared = point.id === pair.earlier.id || point.id === pair.later.id;
            return (
              <g
                key={point.id}
                id={`${prefix}${String(point.id)}`}
                role="option"
                aria-selected={point.id === pair.earlier.id}
                aria-label={`${momentOf(point)}, ${sizeOf(point)}`}
              >
                <circle
                  cx={x(point.takenAt)}
                  cy={y(point.allocatedBytes)}
                  r={compared ? 6 : 4}
                  strokeWidth={2}
                  className="fill-popover stroke-used"
                />
                {point.id === shown?.id && (
                  <circle
                    cx={x(point.takenAt)}
                    cy={y(point.allocatedBytes)}
                    r={8}
                    strokeWidth={2}
                    fill="none"
                    className="stroke-foreground"
                  />
                )}
              </g>
            );
          })}
        </svg>
      </div>
      {shown && (
        <div
          aria-hidden
          data-testid="timeline-tooltip"
          className="pointer-events-none absolute z-10 w-44 rounded-md border bg-popover px-2.5 py-1.5 text-sm text-popover-foreground shadow-md"
          style={{
            left: Math.min(width - 176, Math.max(0, x(shown.takenAt) - 88)),
            // Below a point in the upper half and above one in the lower half.
            ...(y(shown.allocatedBytes) < HEIGHT / 2
              ? { top: y(shown.allocatedBytes) + 14 }
              : { bottom: HEIGHT - y(shown.allocatedBytes) + 14 }),
          }}
        >
          <p className="font-bold tabular-nums">{sizeOf(shown)}</p>
          <p className="text-muted-foreground">{momentOf(shown)}</p>
        </div>
      )}
    </div>
  );
}

/** A size is a lower limit if something could not be read. */
function sizeOf({ allocatedBytes, unreadableCount }: Snapshot): string {
  return formatSize(allocatedBytes, unreadableCount === 0);
}

/** The width of an element, which the chart is drawn to, so that its text is never stretched. */
function useWidth() {
  const box = useRef<HTMLDivElement>(null);
  const [width, setWidth] = useState(640);
  useLayoutEffect(() => {
    const element = box.current;
    if (!element) return;
    // A hidden tab has no width. The last one is kept for when it is shown again.
    const measure = () => {
      if (element.clientWidth > 0) setWidth(element.clientWidth);
    };
    measure();
    if (typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(measure);
    observer.observe(element);
    return () => {
      observer.disconnect();
    };
  }, []);
  return [box, width] as const;
}
