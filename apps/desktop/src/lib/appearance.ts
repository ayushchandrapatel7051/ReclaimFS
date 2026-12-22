/** `system` follows the desktop. The others overrule it. */
export type Appearance = "system" | "light" | "dark";

const KEY = "reclaimfs.appearance";

/** The stored choice. A storage that is unavailable or holds something else counts as no choice. */
export function readAppearance(): Appearance {
  try {
    const stored = window.localStorage.getItem(KEY);
    return stored === "light" || stored === "dark" ? stored : "system";
  } catch {
    return "system";
  }
}

export function applyAppearance(appearance: Appearance): void {
  const { dataset } = document.documentElement;
  if (appearance === "system") delete dataset.appearance;
  else dataset.appearance = appearance;
}

export function chooseAppearance(appearance: Appearance): void {
  applyAppearance(appearance);
  try {
    window.localStorage.setItem(KEY, appearance);
  } catch {
    // The choice then lasts until the app is closed.
  }
}
