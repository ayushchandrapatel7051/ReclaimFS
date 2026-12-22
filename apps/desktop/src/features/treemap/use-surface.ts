import { useCallback, useEffect, useState } from "react";

/** The size of the map in CSS pixels, and everything else that asks for drawing it again. */
export interface Surface {
  width: number;
  height: number;
  /** Pixels of the screen for one CSS pixel. */
  ratio: number;
  /** Goes up when the colours or the font have changed. */
  look: number;
}

/** Reads the size of an element. Keeps the old object if nothing changed, so that nothing renders. */
function measured(previous: Surface, element: HTMLElement, changedLook: boolean): Surface {
  const { clientWidth: width, clientHeight: height } = element;
  const ratio = window.devicePixelRatio || 1;
  const same = previous.width === width && previous.height === height && previous.ratio === ratio;
  return same && !changedLook
    ? previous
    : { width, height, ratio, look: previous.look + Number(changedLook) };
}

export function useSurface(): [(element: HTMLElement | null) => void, Surface] {
  const [element, setElement] = useState<HTMLElement | null>(null);
  const [surface, setSurface] = useState<Surface>({ width: 0, height: 0, ratio: 1, look: 0 });

  // The first measurement happens here, so that the first drawing already has the right size.
  const attach = useCallback((attached: HTMLElement | null) => {
    setElement(attached);
    if (attached) setSurface((previous) => measured(previous, attached, false));
  }, []);

  useEffect(() => {
    if (!element) return;
    const stop: (() => void)[] = [];
    const measure = (changedLook: boolean) => {
      setSurface((previous) => measured(previous, element, changedLook));
    };
    const listen = (target: EventTarget, type: string, changedLook: boolean) => {
      const listener = () => {
        measure(changedLook);
      };
      target.addEventListener(type, listener);
      stop.push(() => {
        target.removeEventListener(type, listener);
      });
    };
    // jsdom lacks the next three.
    if (typeof ResizeObserver !== "undefined") {
      const observer = new ResizeObserver(() => {
        measure(false);
      });
      observer.observe(element);
      stop.push(() => {
        observer.disconnect();
      });
    }
    if (typeof window.matchMedia === "function") {
      listen(window.matchMedia("(prefers-color-scheme: dark)"), "change", true);
      listen(window.matchMedia("(forced-colors: active)"), "change", true);
      // A window that moves to another screen keeps its size.
      listen(window.matchMedia(`(resolution: ${String(surface.ratio)}dppx)`), "change", false);
    }
    if ("fonts" in document) listen(document.fonts, "loadingdone", true);

    const appearance = new MutationObserver(() => {
      measure(true);
    });
    appearance.observe(document.documentElement, { attributeFilter: ["data-appearance"] });
    stop.push(() => {
      appearance.disconnect();
    });

    return () => {
      for (const end of stop) end();
    };
  }, [element, surface.ratio]);

  return [attach, surface];
}
