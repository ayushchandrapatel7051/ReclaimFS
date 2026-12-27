import { Monitor, Sun, Moon, type LucideIcon } from "lucide-react";
import type { Appearance } from "@/lib/appearance";

const CHOICES: [Appearance, string, LucideIcon][] = [
  ["light", "Light", Sun],
  ["dark", "Dark", Moon],
  ["system", "System", Monitor],
];

export function AppearanceChoice({
  appearance,
  onChange,
}: {
  appearance: Appearance;
  onChange: (appearance: Appearance) => void;
}) {
  return (
    <fieldset className="relative min-w-0">
      <legend className="sr-only">Appearance</legend>
      <div className="inline-flex max-w-full gap-0.5 rounded-xl border bg-muted p-0.5 text-xs">
        {CHOICES.map(([value, label, Icon]) => (
          <label
            key={value}
            className="flex min-h-7 items-center gap-1.5 rounded-[9px] px-2 text-muted-foreground hover:text-foreground has-checked:bg-popover has-checked:font-semibold has-checked:text-secondary-foreground has-checked:shadow-xs has-focus-visible:outline-2 forced-colors:has-checked:outline"
          >
            <input
              type="radio"
              name="appearance"
              value={value}
              checked={appearance === value}
              onChange={() => {
                onChange(value);
              }}
              className="sr-only"
            />
            <Icon aria-hidden className="size-3.5" />
            {label}
          </label>
        ))}
      </div>
    </fieldset>
  );
}
