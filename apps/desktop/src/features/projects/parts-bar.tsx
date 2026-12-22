import type { Project } from "@/bindings";
import { formatSize } from "@/lib/format";

/** In the order of the bar. Neighbours differ in lightness as well as hue. */
const PARTS = [
  { key: "sourceBytes", name: "Source", color: "bg-part-source" },
  { key: "historyBytes", name: "Git history", color: "bg-part-history" },
  { key: "dependencyBytes", name: "Packages", color: "bg-part-packages" },
  { key: "buildBytes", name: "Build output", color: "bg-part-build" },
] as const;

/** What the space of a project is used for. The list below the bar says the same in numbers. */
export function PartsBar({ project }: { project: Project }) {
  const parts = PARTS.filter(({ key }) => project[key] > 0);
  return (
    <div>
      <div aria-hidden className="flex h-2.5 gap-0.5 overflow-hidden rounded-full">
        {parts.map(({ key, color }) => (
          <div
            key={key}
            style={{ flexGrow: project[key] }}
            className={`min-w-1 basis-0 forced-color-adjust-none ${color}`}
          />
        ))}
      </div>
      <ul aria-label="Parts of the project" className="mt-1.5 flex flex-wrap gap-x-5 gap-y-1">
        {parts.map(({ key, name, color }) => (
          <li key={key} className="flex items-center gap-1.5">
            <span
              aria-hidden
              className={`size-2.5 rounded-[3px] forced-color-adjust-none ${color}`}
            />
            <span className="text-muted-foreground">{name}</span>
            <span className="tabular-nums">{formatSize(project[key], project.complete)}</span>
          </li>
        ))}
      </ul>
    </div>
  );
}
