import { FONT_SIZE, labelsFor, type Measure } from "./labels";
import { STRIP_HEIGHT, type Box, type Rect, type TreeMap } from "./layout";

/** The colours and the font of the map, resolved for the current appearance. */
export interface Theme {
  family: string;
  /** Folders by depth. The last one serves every depth below it. */
  folders: string[];
  file: string;
  smaller: string;
  text: string;
  smallerText: string;
  highlight: string;
  halo: string;
  /** Set in forced colours, where only outlines tell the tiles apart. */
  outline: string | null;
}

export function readTheme(element: HTMLElement): Theme {
  const probe = element.appendChild(document.createElement("span"));
  // Forced colours would otherwise replace every colour that is asked for.
  probe.style.forcedColorAdjust = "none";
  const color = (value: string) => {
    probe.style.color = value;
    return getComputedStyle(probe).color;
  };
  const family = getComputedStyle(element).fontFamily || "sans-serif";

  const forced = window.matchMedia("(forced-colors: active)").matches;
  const theme: Theme = forced
    ? {
        family,
        folders: [color("Canvas")],
        file: color("Canvas"),
        smaller: color("Canvas"),
        text: color("CanvasText"),
        smallerText: color("CanvasText"),
        highlight: color("Highlight"),
        halo: color("Canvas"),
        outline: color("CanvasText"),
      }
    : {
        family,
        folders: [1, 2, 3, 4].map((depth) => color(`var(--tile-folder-${String(depth)})`)),
        file: color("var(--tile-file)"),
        smaller: color("var(--tile-smaller)"),
        text: color("var(--foreground)"),
        smallerText: color("var(--muted-foreground)"),
        highlight: color("var(--foreground)"),
        halo: color("var(--background)"),
        outline: null,
      };
  probe.remove();
  return theme;
}

export function fontOf(theme: Theme, bold: boolean): string {
  return `${bold ? "600" : "400"} ${String(FONT_SIZE)}px ${theme.family}`;
}

/** Sizes a canvas for the pixels of the screen and clears it. */
export function prepare(
  canvas: HTMLCanvasElement,
  width: number,
  height: number,
  ratio: number,
): CanvasRenderingContext2D | null {
  // jsdom has no canvas.
  if (typeof CanvasRenderingContext2D === "undefined") return null;
  canvas.width = Math.round(width * ratio);
  canvas.height = Math.round(height * ratio);
  const context = canvas.getContext("2d");
  context?.setTransform(ratio, 0, 0, ratio, 0, 0);
  return context;
}

/** The rectangle with its edges on whole pixels of the screen, so that nothing is blurred. */
function snap({ x0, y0, x1, y1 }: Rect, ratio: number) {
  const at = (value: number) => Math.round(value * ratio) / ratio;
  return { x: at(x0), y: at(y0), width: at(x1) - at(x0), height: at(y1) - at(y0) };
}

function radiusOf({ width, height }: { width: number; height: number }): number {
  const side = Math.min(width, height);
  return side >= 48 ? 4 : side >= 24 ? 2 : 0;
}

function path(context: CanvasRenderingContext2D, rect: Rect, ratio: number, inset = 0): boolean {
  const { x, y, width, height } = snap(rect, ratio);
  if (width <= 2 * inset || height <= 2 * inset) return false;
  context.beginPath();
  context.roundRect(
    x + inset,
    y + inset,
    width - 2 * inset,
    height - 2 * inset,
    Math.max(0, radiusOf({ width, height }) - inset),
  );
  return true;
}

function fillOf(theme: Theme, map: TreeMap, index: number, box: Box): string {
  const tile = map.tiles[index];
  if (tile?.type !== "item") return theme.smaller;
  if (tile.kind !== "directory") return theme.file;
  return theme.folders[Math.min(box.depth, theme.folders.length) - 1] ?? theme.file;
}

export function drawMap(
  context: CanvasRenderingContext2D,
  map: TreeMap,
  theme: Theme,
  ratio: number,
): void {
  const measure: Measure = (text, bold) => {
    context.font = fontOf(theme, bold);
    return context.measureText(text).width;
  };
  context.textBaseline = "middle";

  // Folders come before their contents, so what is inside is drawn on top.
  map.boxes.forEach((box, index) => {
    const tile = map.tiles[index];
    if (!tile || box.depth === 0 || !path(context, box, ratio)) return;
    context.fillStyle = fillOf(theme, map, index, box);
    context.fill();
    // Outlines around slivers would fill them with the colour of the outline.
    const side = Math.min(box.x1 - box.x0, box.y1 - box.y0);
    if (theme.outline && side >= 4 && path(context, box, ratio, 0.5)) {
      context.strokeStyle = theme.outline;
      context.lineWidth = 1;
      context.stroke();
    }
    for (const label of labelsFor(box, tile, measure)) {
      context.font = fontOf(theme, label.bold);
      context.fillStyle = tile.type === "item" ? theme.text : theme.smallerText;
      context.fillText(label.text, label.x, label.y);
    }
  });
}

/** Marks a tile: a ring in the strongest colour, with a light one inside that parts it from dark tiles. */
export function drawHighlight(
  context: CanvasRenderingContext2D,
  box: Box,
  theme: Theme,
  ratio: number,
  selected: boolean,
): void {
  const ring = selected ? 3 : 1.5;
  if (!selected && !theme.outline && path(context, box, ratio)) {
    context.globalAlpha = 0.12;
    context.fillStyle = theme.highlight;
    // Only the strip of a folder, so that its contents keep their colours.
    if (box.strip) context.fillRect(box.x0, box.y0, box.x1 - box.x0, STRIP_HEIGHT);
    else context.fill();
    context.globalAlpha = 1;
  }
  if (path(context, box, ratio, ring / 2)) {
    context.strokeStyle = theme.highlight;
    context.lineWidth = ring;
    context.stroke();
  }
  if (path(context, box, ratio, ring + 0.5)) {
    context.strokeStyle = theme.halo;
    context.lineWidth = 1;
    context.stroke();
  }
}
