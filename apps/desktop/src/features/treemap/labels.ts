import type { Tile } from "@/bindings";
import { formatBytes, formatCount, formatQuantity } from "@/lib/format";
import { STRIP_HEIGHT, type Box } from "./layout";

/** The width of a text in the font of the map. */
export type Measure = (text: string, bold: boolean) => number;

export interface Label {
  text: string;
  /** Left end and middle line of the text. */
  x: number;
  y: number;
  bold: boolean;
}

export const FONT_SIZE = 12;
const LINE = 15;
const PAD_X = 5;
const PAD_Y = 2;
/** Fewer letters than this before an ellipsis say nothing about a name. */
const FEWEST_LETTERS = 3;
/** The end of a name that tells it from the names around it: a number, an extension or both. */
const TELLING_END = /\d{0,4}(?:\.[a-z\d]{1,6})?$/i;

const letters = new Intl.Segmenter();

/**
 * The text if it fits, else as much of it as does around an ellipsis, else `null`. Nothing is ever
 * clipped. A telling end stays if a useful start still fits before it.
 */
export function fitText(text: string, width: number, measure: (text: string) => number) {
  if (measure(text) <= width) return text;
  const parts = Array.from(letters.segment(text), ({ segment }) => segment);
  // The pattern matches only one-unit characters, so its length counts letters too.
  const telling = TELLING_END.exec(text)?.[0].length ?? 0;
  for (const end of telling > 0 ? [telling, 0] : [0]) {
    const tail = parts.slice(parts.length - end).join("");
    const shortened = (start: number) => `${parts.slice(0, start).join("")}…${end > 0 ? tail : ""}`;
    let low = 0;
    let high = parts.length - end - 1;
    while (low < high) {
      const middle = Math.ceil((low + high) / 2);
      if (measure(shortened(middle)) <= width) low = middle;
      else high = middle - 1;
    }
    if (low >= FEWEST_LETTERS) return shortened(low);
  }
  return null;
}

/** The text of a tile, and for smaller items a shorter wording, as cutting that one would not help. */
function nameOf(tile: Tile, width: number, measure: (text: string) => number): string | null {
  if (tile.type === "item") return fitText(tile.name, width, measure);
  const wordings = [titleOf(tile), `${formatCount(tile.count)} smaller`];
  return wordings.find((wording) => measure(wording) <= width) ?? null;
}

export function titleOf(tile: Tile): string {
  return tile.type === "item" ? tile.name : formatQuantity(tile.count, "smaller item");
}

function sizeOf(tile: Tile): string {
  const limit = tile.type === "item" && !tile.complete ? "≥ " : "";
  return limit + formatBytes(tile.allocatedBytes);
}

/**
 * What is written on a tile: the name, and the size under or next to it if there is room. A folder
 * with contents on the map is named in its strip only.
 */
export function labelsFor(box: Box, tile: Tile, measure: Measure): Label[] {
  const width = box.x1 - box.x0 - 2 * PAD_X;
  const height = box.y1 - box.y0;
  const folder = tile.type === "item" && tile.kind === "directory";
  if (box.depth === 0 || (box.children.length > 0 && !box.strip)) return [];
  if (!box.strip && height < LINE + 2 * PAD_Y) return [];

  const name = nameOf(tile, width, (text) => measure(text, folder));
  if (name === null) return [];
  const x = box.x0 + PAD_X;
  const stacked = !box.strip && height >= 2 * LINE + 2 * PAD_Y;
  const y = box.y0 + (box.strip ? STRIP_HEIGHT / 2 : PAD_Y + LINE / 2);
  const labels = [{ text: name, x, y, bold: folder }];

  const size = sizeOf(tile);
  if (stacked && measure(size, false) <= width) {
    labels.push({ text: size, x, y: y + LINE, bold: false });
  } else if (!stacked) {
    const after = measure(name, folder) + 2 * PAD_X;
    if (after + measure(size, false) <= width) {
      labels.push({ text: size, x: x + after, y, bold: false });
    }
  }
  return labels;
}
