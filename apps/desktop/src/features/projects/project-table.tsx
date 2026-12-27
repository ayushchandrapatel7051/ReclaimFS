import { cn } from "cn";
import { ChevronRight } from "lucide-react";
import { Fragment, useId } from "react";
import type { Finding, NodeId, Project } from "@/bindings";
import { PathLine } from "@/components/path-line";
import { canPick, choiceOf, lowRiskOf, PickBox } from "@/features/cleanup/pick";
import { useSelection } from "@/features/cleanup/selection";
import { formatCount, formatDate, formatQuantity, formatSize } from "@/lib/format";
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
      <thead className="sticky top-0 z-10 bg-popover text-left text-muted-foreground">
        <tr className="border-b">
          <th scope="col" className="py-3 pr-3 font-medium">
            Project
          </th>
          <th scope="col" className="hidden py-3 pl-3 text-right font-medium sm:table-cell">
            Size
          </th>
          <th scope="col" className="py-3 pl-3 text-right font-medium sm:whitespace-nowrap">
            Can be freed
          </th>
          <th
            scope="col"
            className="hidden py-3 pl-4 text-right font-medium whitespace-nowrap sm:table-cell"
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
  const own = findings.filter((finding) => finding.project === id);
  const low = lowRiskOf(own);
  // A closed row has to say what is picked in it.
  const { has } = useSelection();
  const picked = own.filter((finding) => canPick(finding) && has(choiceOf(finding))).length;

  return (
    <Fragment>
      <tr
        className={cn(
          "align-top hover:bg-muted",
          !isOpen && "border-b",
          (isOpen || picked > 0) && "bg-secondary",
        )}
      >
        <td className="w-full max-w-0 py-3 pr-3">
          <div className="flex items-start gap-2.5 pl-1">
            {low.length > 0 ? (
              <PickBox
                choices={low}
                aria-label={`Select everything of low risk in ${name}`}
                className="mt-0.5 scroll-mt-10"
              />
            ) : (
              <span className="w-4 shrink-0" />
            )}
            <div className="min-w-0 flex-1">
              <div className="flex flex-wrap items-start gap-x-3">
                <button
                  type="button"
                  aria-expanded={isOpen}
                  aria-controls={isOpen ? detailsId : undefined}
                  onClick={() => {
                    onToggle(id);
                  }}
                  className="flex min-w-0 flex-1 basis-32 scroll-mt-10 items-start gap-1.5 rounded-sm text-left font-semibold -outline-offset-2 hover:underline focus-visible:outline-2"
                >
                  <ChevronRight
                    aria-hidden
                    className={cn(
                      "mt-0.5 size-4 shrink-0 text-muted-foreground",
                      isOpen && "rotate-90",
                    )}
                  />
                  <bdi className="min-w-0 wrap-anywhere">{name}</bdi>
                </button>
                {/* Next to the name, so that the rows below stay where they are. */}
                {picked > 0 && (
                  <p className="shrink-0 font-semibold text-primary">
                    {formatCount(picked)} of {formatCount(own.filter(canPick).length)} selected
                  </p>
                )}
              </div>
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
            </div>
          </div>
        </td>
        <td className="hidden py-3 pl-3 text-right whitespace-nowrap tabular-nums sm:table-cell">
          {size}
        </td>
        <td className="py-3 pl-3 text-right font-semibold whitespace-nowrap tabular-nums">
          {formatReclaimable(reclaimable)}
        </td>
        <td className="hidden py-3 pl-4 text-right whitespace-nowrap tabular-nums sm:table-cell">
          {changed}
        </td>
      </tr>
      {isOpen && (
        <tr id={detailsId} className="border-b">
          <td colSpan={4}>
            {/* Without a width of its own, a long path inside would widen the table. */}
            <div className="w-0 min-w-full">
              <ProjectDetails project={project} findings={own} {...details} />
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
