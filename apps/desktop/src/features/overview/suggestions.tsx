import { useId } from "react";
import type { AnalysisReport, Finding, Reclaimable } from "@/bindings";
import { PathLine } from "@/components/path-line";
import { Button } from "@/components/ui/button";
import { bytesOf, formatReclaimable } from "@/features/projects/describe";
import { RiskLabel } from "@/features/projects/risk-label";

const SHOWN = 5;

/** What can be freed: the amount at low risk, and the findings with the most to gain. */
export function Suggestions({
  report,
  onShowProjects,
}: {
  report: AnalysisReport;
  onShowProjects: () => void;
}) {
  const id = useId();
  const { analysis, projectCount, findingCount } = report;
  const { lowRisk, reclaimable } = analysis;
  const projects = new Map(analysis.projects.map((project) => [project.id, project.name]));
  const best = analysis.findings
    .filter((finding) => finding.risk !== "protected" && mayGain(finding.reclaimable))
    .toSorted((a, b) => bytesOf(b.reclaimable) - bytesOf(a.reclaimable))
    .slice(0, SHOWN);

  return (
    <section aria-labelledby={id} className="surface">
      <h2 id={id} className="section-title mb-2">
        What can be freed
      </h2>
      {best.length === 0 ? (
        <p className="text-pretty">ReclaimFS found nothing that it would suggest to remove.</p>
      ) : (
        <>
          <p>
            <span className="text-2xl font-bold tracking-tight">{headline(lowRisk)}</span> at low
            risk
          </p>
          <p className="text-sm text-muted-foreground">
            With what needs a look first: {formatReclaimable(reclaimable)}.
          </p>
          <ul role="list" aria-label="Largest suggestions" className="mt-2 divide-y">
            {best.map((finding) => (
              <Suggestion
                key={finding.id}
                finding={finding}
                project={finding.project === null ? undefined : projects.get(finding.project)}
              />
            ))}
          </ul>
        </>
      )}
      <p className="mt-2 text-sm text-muted-foreground">
        Nothing is removed until you have seen a preview and agreed to it.
      </p>
      {(projectCount > 0 || findingCount > 0) && (
        <Button variant="outline" className="mt-3" onClick={onShowProjects}>
          Show all projects
        </Button>
      )}
    </section>
  );
}

/** An unknown amount may be large, so only a known nothing is left out. */
function mayGain(amount: Reclaimable): boolean {
  return !(amount.type === "exact" && amount.bytes === 0);
}

function headline(amount: Reclaimable): string {
  const words = formatReclaimable(amount);
  return words.charAt(0).toUpperCase() + words.slice(1);
}

function Suggestion({ finding, project }: { finding: Finding; project: string | undefined }) {
  return (
    <li className="py-2">
      <p className="flex justify-between gap-x-4">
        <span className="min-w-0 font-semibold wrap-anywhere">{finding.title}</span>{" "}
        <span className="whitespace-nowrap tabular-nums">
          {formatReclaimable(finding.reclaimable)}
        </span>
      </p>
      <div className="flex justify-between gap-x-4 text-sm">
        {project === undefined ? (
          <PathLine path={finding.path} className="min-w-0 text-muted-foreground" />
        ) : (
          <p title={finding.path} className="min-w-0 truncate text-muted-foreground">
            {project}
          </p>
        )}{" "}
        <RiskLabel risk={finding.risk} />
      </div>
    </li>
  );
}
