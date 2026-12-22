import { cn } from "cn";
import { ChevronRight } from "lucide-react";
import { Fragment, useId } from "react";
import type { Finding, NodeId, Project } from "@/bindings";
import { PathLine } from "@/components/path-line";
import { formatDate, formatQuantity, formatSize } from "@/lib/format";
import { formatReclaimable } from "./describe";
import { ProjectDetails, type ProjectDetailsProps } from "./project-details";

interface ProjectTableProps extends Omit<ProjectDetailsProps, "project" | "findings"> {
  projects: Project[];
  findings: Finding[];
  open: ReadonlySet<NodeId>;
  onToggle: (id: NodeId) => void;
  labelledBy: string;
}

/** The projects, in the order in which they came. */
export function ProjectTable({ projects, labelledBy, ...props }: ProjectTableProps) {
  return (
    // The name takes what the other columns leave. A fixed layout cannot do that here, because
    // the details span columns that a narrow window hides.
    <table aria-labelledby={labelledBy} className="w-full text-sm">
      <thead className="sticky top-0 z-10 bg-background text-left text-muted-foreground">
        <tr className="border-b">
          <th scope="col" className="py-1.5 pr-3 font-medium">
            Project
          </th>
          <th scope="col" className="hidden py-1.5 pl-3 text-right font-medium sm:table-cell">
            Size
          </th>
          <th scope="col" className="py-1.5 pl-3 text-right font-medium sm:whitespace-nowrap">
            Can be freed
          </th>
          <th
            scope="col"
            className="hidden py-1.5 pl-4 text-right font-medium whitespace-nowrap sm:table-cell"
          >
            Last change
          </th>
        </tr>
      </thead>
      <tbody>
        {projects.map((project) => (
          <Row key={project.id} project={project} {...props} />
        ))}
      </tbody>
    </table>
  );
}

type RowProps = Omit<ProjectTableProps, "projects" | "labelledBy"> & { project: Project };

function Row({ project, findings, open, onToggle, ...details }: RowProps) {
  const detailsId = useId();
  const { id, name, path, allocatedBytes, complete, reclaimable, lastChange } = project;
  const isOpen = open.has(id);
  const size = formatSize(allocatedBytes, complete);
  const changed = lastChange === null ? "unknown" : formatDate(lastChange);
  const warnings = warningsOf(project);

  return (
    <Fragment>
      <tr className={cn("align-top", !isOpen && "border-b")}>
        <td className="w-full max-w-0 py-1.5 pr-3">
          <button
            type="button"
            aria-expanded={isOpen}
            aria-controls={isOpen ? detailsId : undefined}
            onClick={() => {
              onToggle(id);
            }}
            className="flex w-full scroll-mt-10 items-start gap-1.5 rounded-sm text-left font-semibold -outline-offset-2 hover:underline focus-visible:outline-2"
          >
            <ChevronRight
              aria-hidden
              className={cn("mt-0.5 size-4 shrink-0 text-muted-foreground", isOpen && "rotate-90")}
            />
            <bdi className="min-w-0 wrap-anywhere">{name}</bdi>
          </button>
          <div className="pl-5.5">
            <PathLine path={path} className="text-muted-foreground" />
            <p className="text-muted-foreground sm:hidden">
              {size} in total, changed {changed}
            </p>
            {warnings.length > 0 && (
              <ul aria-label={`Notes on ${name}`} className="flex flex-wrap gap-x-4">
                {warnings.map((warning) => (
                  <li key={warning}>{warning}</li>
                ))}
              </ul>
            )}
          </div>
        </td>
        <td className="hidden py-1.5 pl-3 text-right whitespace-nowrap tabular-nums sm:table-cell">
          {size}
        </td>
        <td className="py-1.5 pl-3 text-right font-semibold whitespace-nowrap tabular-nums">
          {formatReclaimable(reclaimable)}
        </td>
        <td className="hidden py-1.5 pl-4 text-right whitespace-nowrap tabular-nums sm:table-cell">
          {changed}
        </td>
      </tr>
      {isOpen && (
        <tr id={detailsId} className="border-b">
          <td colSpan={4}>
            {/* Without a width of its own, a long path inside would widen the table. */}
            <div className="w-0 min-w-full">
              <ProjectDetails
                project={project}
                findings={findings.filter((finding) => finding.project === id)}
                {...details}
              />
            </div>
          </td>
        </tr>
      )}
    </Fragment>
  );
}

/** What speaks against removing something, visible without opening the row. */
function warningsOf({ git, issues, keptBy }: Project): string[] {
  const warnings: string[] = [];
  if (git?.type === "changed") warnings.push(formatQuantity(git.count, "uncommitted change"));
  if (git?.type === "unknown") warnings.push("Uncommitted changes unknown");
  if (issues.some(({ kind }) => kind === "abandoned")) warnings.push("Possibly abandoned");
  if (keptBy !== null) warnings.push("Kept");
  return warnings;
}
