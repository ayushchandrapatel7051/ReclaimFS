/**
 * The arithmetic of a list that draws only the rows in view. Every row has the same height.
 *
 * Positions in the list are `offset`, in pixels from the top of the first row. The scroll position of
 * the element is `scrollTop`. They are the same, except in a list that is taller than a browser lets
 * an element be. There the scroll bar covers the whole list in bigger steps.
 */

/** Height of a row and of the header, in pixels. The classes `h-9` must match it. */
export const ROW_HEIGHT = 36;

/** WebKit and Chromium stop at about 33 million pixels, so this leaves room to spare. */
export const MAX_HEIGHT = 15_000_000;

/** How many rows one request reads. */
export const PAGE_SIZE = 200;

/** Rows drawn beyond each edge, so that they are there before they are seen. */
const AHEAD = 8;

/** A list of `total` rows seen through `viewport` pixels. */
export interface Frame {
  total: number;
  viewport: number;
}

/** Height of the element that holds the rows. */
export function scrollHeight(total: number): number {
  return Math.min(total * ROW_HEIGHT, MAX_HEIGHT);
}

/** How many pixels of the list one pixel of scrolling moves. */
function ratio({ total, viewport }: Frame): number {
  const content = total * ROW_HEIGHT;
  if (content <= MAX_HEIGHT) return 1;
  return (content - viewport) / (MAX_HEIGHT - viewport);
}

export function toOffset(scrollTop: number, frame: Frame): number {
  return clamp(scrollTop * ratio(frame), frame);
}

export function toScrollTop(offset: number, frame: Frame): number {
  return offset / ratio(frame);
}

function clamp(offset: number, { total, viewport }: Frame): number {
  return Math.max(0, Math.min(offset, total * ROW_HEIGHT - viewport));
}

/** The rows to draw: from `first` up to, but not including, `end`. */
export function rowsInView(offset: number, { total, viewport }: Frame) {
  const first = Math.max(0, Math.floor(offset / ROW_HEIGHT) - AHEAD);
  const end = Math.min(total, Math.ceil((offset + viewport) / ROW_HEIGHT) + AHEAD);
  return { first: Math.min(first, end), end };
}

/** The offset that brings a row into view by the shortest way. */
export function offsetToShow(index: number, offset: number, frame: Frame): number {
  const top = index * ROW_HEIGHT;
  if (top < offset) return top;
  const lowest = top + ROW_HEIGHT - frame.viewport;
  return offset < lowest ? clamp(lowest, frame) : offset;
}

/** How far PageUp and PageDown go. One row stays in view, to keep the place. */
export function rowsPerPage(viewport: number): number {
  return Math.max(1, Math.floor(viewport / ROW_HEIGHT) - 1);
}
