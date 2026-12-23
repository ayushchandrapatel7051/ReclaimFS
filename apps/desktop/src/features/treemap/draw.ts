import { stepOf, type Step } from "./change";
import { FONT_SIZE, labelsFor, type Measure } from "./labels";
import { STRIP_HEIGHT, type Box, type Rect, type TreeMap } from "./layout";

/** The colours and the font of the map, resolved for the current appearance. */
export interface Theme {
  family: string;
  /** Folders by depth. The last one serves every depth below it. */
  folders: string[];
  file: string;
  smaller: string;
  /** The fills while comparing. */
  change: Record<Step, string>;
  /** The second colour of the stripes of a new tile. */
  stripe: string;
  /** Around the contents of a folder while comparing. */
  frame: string;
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

  const steps = (of: (step: Step) => string): Theme["change"] => ({
    shrunkMuch: of("shrunkMuch"),
    shrunk: of("shrunk"),
    same: of("same"),
    grown: of("grown"),
    grownMuch: of("grownMuch"),
    new: of("new"),
    unknown: of("unknown"),
  });

  const forced = window.matchMedia("(forced-colors: active)").matches;
  const theme: Theme = forced
    ? {
        family,
        folders: [color("Canvas")],
        file: color("Canvas"),
        smaller: color("Canvas"),
        change: steps(() => color("Canvas")),
        stripe: color("Canvas"),
        frame: color("Canvas"),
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
        change: steps((step) => color(`var(--change-${step.replace("Much", "-much")})`)),
        stripe: color("var(--change-new-stripe)"),
        frame: color("var(--change-frame)"),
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

/** Slanted lines over the current path, which tell a new tile apart without colour. */
function stripe(context: CanvasRenderingContext2D, { x0, y0, x1, y1 }: Rect, color: string) {
  context.save();
  context.clip();
  context.beginPath();
  for (let x = x0 - (y1 - y0); x < x1; x += 8) {
    context.moveTo(x, y1);
    context.lineTo(x + (y1 - y0), y0);
  }
  context.strokeStyle = color;
  context.lineWidth = 2;
  context.stroke();
  context.restore();
}

/**
 * Fills a tile while comparing. A folder whose contents are on the map keeps a neutral frame and shows
 * its change in the strip only, so that a grown file in a grown folder still stands out.
 */
function fillChange(
  context: CanvasRenderingContext2D,
  map: TreeMap,
  index: number,
  box: Box,
  theme: Theme,
) {
  const tile = map.tiles[index];
  const step =
    tile?.type === "item"
      ? stepOf(tile.change, tile.allocatedBytes, map.tiles[0]?.allocatedBytes ?? 0)
      : "unknown";
  const framed = box.children.length > 0;
  if (framed) {
    context.fillStyle = theme.frame;
    context.fill();
    if (!box.strip) return;
  }
  // The frame also parts the strip from what is under it.
  const area = framed ? { ...box, y1: box.y0 + STRIP_HEIGHT - 2 } : box;
  context.save();
  context.clip();
  context.fillStyle = theme.change[step];
  context.fillRect(area.x0, area.y0, area.x1 - area.x0, area.y1 - area.y0);
  if (step === "new" && !theme.outline) {
    context.beginPath();
    context.rect(area.x0, area.y0, area.x1 - area.x0, area.y1 - area.y0);
    stripe(context, area, theme.stripe);
  }
  context.restore();
}

export function drawMap(
  context: CanvasRenderingContext2D,
  map: TreeMap,
  theme: Theme,
  ratio: number,
  comparing = false,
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
    if (comparing) {
      fillChange(context, map, index, box, theme);
    } else {
      context.fillStyle = fillOf(theme, map, index, box);
      context.fill();
    }
    // Outlines around slivers would fill them with the colour of the outline.
    const side = Math.min(box.x1 - box.x0, box.y1 - box.y0);
    if (theme.outline && side >= 4 && path(context, box, ratio, 0.5)) {
      context.strokeStyle = theme.outline;
      context.lineWidth = 1;
      context.stroke();
    }
    for (const label of labelsFor(box, tile, measure, comparing)) {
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
