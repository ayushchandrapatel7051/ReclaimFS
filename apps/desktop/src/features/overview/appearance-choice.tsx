import { useState } from "react";
import { chooseAppearance, readAppearance, type Appearance } from "@/lib/appearance";

const CHOICES: [Appearance, string][] = [
  ["system", "System"],
  ["light", "Light"],
  ["dark", "Dark"],
];

export function AppearanceChoice() {
  const [appearance, setAppearance] = useState(readAppearance);

  return (
    <fieldset className="flex items-center gap-2 text-sm">
      {/* A legend cannot be laid out beside the radios, so the visible label is a copy. */}
      <legend className="sr-only">Appearance</legend>
      <span aria-hidden className="text-muted-foreground">
        Appearance
      </span>
      <div className="flex gap-0.5 rounded-lg border p-0.5">
        {CHOICES.map(([value, label]) => (
          <label
            key={value}
            className="rounded-md px-2.5 py-0.5 text-muted-foreground hover:text-foreground has-checked:bg-secondary has-checked:font-semibold has-checked:text-foreground has-focus-visible:outline-2 forced-colors:has-checked:bg-[Highlight] forced-colors:has-checked:text-[HighlightText] forced-colors:has-checked:forced-color-adjust-none"
          >
            <input
              type="radio"
              name="appearance"
              value={value}
              checked={appearance === value}
              onChange={() => {
                chooseAppearance(value);
                setAppearance(value);
              }}
              className="sr-only"
            />
            {label}
          </label>
        ))}
      </div>
    </fieldset>
  );
}
