import type { Step } from "./change";

const SWATCHES: Record<Step, string> = {
  shrunkMuch: "bg-(--change-shrunk-much)",
  shrunk: "bg-(--change-shrunk)",
  same: "bg-(--change-same)",
  grown: "bg-(--change-grown)",
  grownMuch: "bg-(--change-grown-much)",
  new: "bg-[repeating-linear-gradient(135deg,var(--change-new)_0_3px,var(--change-new-stripe)_3px_5px)]",
  unknown: "bg-(--change-unknown)",
};

const ENTRIES: { label: string; steps: Step[] }[] = [
  { label: "Shrunk", steps: ["shrunkMuch", "shrunk"] },
  { label: "Same", steps: ["same"] },
  { label: "Grown", steps: ["grown", "grownMuch"] },
  { label: "New or small before", steps: ["new"] },
  { label: "Not compared", steps: ["unknown"] },
];

/** What the colours of a map mean while it is compared. In forced colours there are none. */
export function Legend({ moment }: { moment: string }) {
  return (
    <div className="flex flex-wrap items-center gap-x-4 gap-y-1 px-1 pt-1.5 text-xs forced-colors:hidden">
      <p className="basis-full text-muted-foreground">
        Since {moment}. Stronger colour, bigger change.
      </p>
      <ul aria-label="Colours of the map" className="contents">
        {ENTRIES.map(({ label, steps }) => (
          <li key={label} className="flex items-center gap-1.5">
            <span aria-hidden className="flex gap-0.5">
              {steps.map((step) => (
                <span
                  key={step}
                  className={`size-3 rounded-xs border border-foreground/30 ${SWATCHES[step]}`}
                />
              ))}
            </span>
            {label}
          </li>
        ))}
      </ul>
    </div>
  );
}
