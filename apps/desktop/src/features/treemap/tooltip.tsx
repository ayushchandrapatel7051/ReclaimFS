import { useLayoutEffect, useRef } from "react";
import { createPortal } from "react-dom";
import type { Description } from "./describe";
import type { Rect } from "./layout";

const MARGIN = 8;

/**
 * Where to put a box of this size so that it stays in the window and leaves `avoid` free: to the
 * right of it, else to the left, below or above.
 */
export function placeTooltip(
  avoid: Rect,
  size: { width: number; height: number },
  window: { width: number; height: number },
): { left: number; top: number } {
  const within = (value: number, length: number, limit: number) =>
    Math.max(MARGIN, Math.min(value, limit - length - MARGIN));
  const left = within(avoid.x0, size.width, window.width);
  const top = within(avoid.y0, size.height, window.height);

  if (avoid.x1 + size.width + MARGIN <= window.width) return { left: avoid.x1, top };
  if (avoid.x0 - size.width >= MARGIN) return { left: avoid.x0 - size.width, top };
  if (avoid.y1 + size.height + MARGIN <= window.height) return { left, top: avoid.y1 };
  return { left, top: within(avoid.y0 - size.height, size.height, window.height) };
}

interface TooltipProps {
  description: Description;
  /** What must stay visible: the pointer, or the tile that the keyboard is on. */
  avoid: Rect;
}

/** The details of a tile. A screen reader gets them from the option of the map instead. */
export function MapTooltip({ description, avoid }: TooltipProps) {
  const ref = useRef<HTMLDivElement>(null);
  const { title, size, share, path, detail, change } = description;

  useLayoutEffect(() => {
    const element = ref.current;
    if (!element) return;
    const { offsetWidth: width, offsetHeight: height } = element;
    const { clientWidth, clientHeight } = document.documentElement;
    const { left, top } = placeTooltip(
      avoid,
      { width, height },
      { width: clientWidth, height: clientHeight },
    );
    element.style.left = `${String(left)}px`;
    element.style.top = `${String(top)}px`;
  });

  return createPortal(
    <div
      ref={ref}
      aria-hidden
      data-testid="map-tooltip"
      className="pointer-events-none fixed top-0 left-0 z-50 w-max max-w-[min(20rem,calc(100vw-1rem))] rounded-md border bg-popover px-3 py-2 text-sm wrap-anywhere text-popover-foreground shadow-md"
    >
      <p>
        <span className="font-semibold">{size}</span>
        <span className="text-muted-foreground"> · {share} of the open folder</span>
      </p>
      <p>{title}</p>
      {change !== "" && <p>{change}</p>}
      {path !== "" && <p className="text-muted-foreground">in {path}</p>}
      <p className="text-muted-foreground">{detail}</p>
    </div>,
    document.body,
  );
}
