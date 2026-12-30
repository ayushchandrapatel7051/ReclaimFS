import { useCallback, useEffect, useId, useLayoutEffect, useRef, useState } from "react";
import type { Analysis, AnalysisReport, NodeId, ToolVersions, Finding } from "@/bindings";
import { Failure } from "@/components/failure";
import { PathLine } from "@/components/path-line";
import { choiceOf, lowRiskOf, PickBox } from "@/features/cleanup/pick";
import { useSelection } from "@/features/cleanup/selection";
import type { Location } from "@/features/explore/location";
import { formatQuantity } from "@/lib/format";
import { useAnswer } from "@/lib/use-answer";
import { getAnalysis } from "./analysis";
import { formatReclaimable } from "./describe";
import { FindingItem } from "./finding-item";
import { ProjectTable } from "./project-table";
import { summarize } from "./summary";

export interface ProjectsViewProps {
  scanId: number;
  /** Shows a folder with its contents. */
  onShow: (location: Location) => void;
}

/** What developer tools have put into the scanned folder, by project. */
export function ProjectsView({ scanId, onShow }: ProjectsViewProps) {
  const ask = useCallback(() => getAnalysis(scanId), [scanId]);
  const { value, error, loading, retry } = useAnswer(ask);
  const [open, setOpen] = useState<ReadonlySet<NodeId>>(new Set());
  const refocus = useRef<HTMLElement | null>(null);

  // A new analysis can move the row that was worked on. The focus goes with it, into view.
  useLayoutEffect(() => {
    const button = refocus.current;
    if (loading || !button) return;
    refocus.current = null;
    const focused = document.activeElement;
    if (!button.isConnected || (focused !== button && focused !== document.body)) return;
    button.blur();
    button.focus();
  }, [loading]);

  // What became protected, because the user chose to keep it, is not picked any more.
  const { set } = useSelection();
  useEffect(() => {
    const kept = value?.analysis.findings.filter(({ risk }) => risk === "protected") ?? [];
    set(kept.map(choiceOf), false);
  }, [value, set]);

  if (error) {
    return (
      <Failure
        error={error}
        what="The projects could not be listed."
        onRetry={retry}
        className=""
      />
    );
  }
  if (!value) {
    return (
      <p role="status" className="max-w-prose text-muted-foreground">
        Looking for projects… This can take a few seconds, because Git is asked about every
        repository.
      </p>
    );
  }
  return (
    // WebKitGTK lays the scroll bar over the content, where it would take the clicks on the buttons.
    // So it goes into the margin of the page.
    <div
      aria-busy={loading}
      className="relative -mr-4 min-h-0 flex-1 overflow-y-auto pr-5.5 sm:-mr-6 sm:pr-6"
    >
      <Report
        report={value}
        scanId={scanId}
        loading={loading}
        onShow={onShow}
        open={open}
        onToggle={(id) => {
          setOpen((previous) => {
            const next = new Set(previous);
            if (!next.delete(id)) next.add(id);
            return next;
          });
        }}
        onChanged={(button) => {
          refocus.current = button;
          retry();
        }}
      />
    </div>
  );
}

interface ReportProps extends ProjectsViewProps {
  report: AnalysisReport;
  loading: boolean;
  open: ReadonlySet<NodeId>;
  onToggle: (id: NodeId) => void;
  onChanged: (button: HTMLElement) => void;
}

function Report({ report, ...props }: ReportProps) {
  const { readOnly } = useSelection();
  const { analysis, projectCount, findingCount } = report;
  const { projects, findings, versions } = analysis;
  const projectsId = useId();
  const sharedId = useId();
  const shared = findings.filter(({ project, group }) => project === null && group !== "history");
  const missingProjects = projectCount - projects.length;
  const missingFindings = findingCount - findings.length;

  return (
    <>
      <div className="rounded-xl bg-secondary p-4 text-secondary-foreground">
        <p role="status" className="font-semibold text-pretty">
          {summarize(analysis)}
        </p>
        <p className="mt-1 text-sm text-pretty">
          {readOnly
            ? "Scan a volume separately to select items for cleanup."
            : "Nothing is removed until you have seen a preview and agreed to it."}
        </p>
        {missingFindings > 0 && (
          <p className="mt-1 mt-1 text-sm text-pretty">
            {missing(missingFindings, "finding")} Those that free the most are listed.
          </p>
        )}
      </div>
      <div className="surface mt-4">
        {!readOnly && <PickAllLowRisk analysis={analysis} complete={missingFindings <= 0} />}

        <h2 id={projectsId} className="section-title mt-4">
          Projects
        </h2>
        {projects.length > 0 ? (
          <ProjectTable
            projects={projects}
            findings={findings}
            labelledBy={projectsId}
            {...props}
          />
        ) : (
          <p className="text-sm text-muted-foreground">
            No folder with source code was found here.
          </p>
        )}
        {missingProjects > 0 && (
          <p className="mt-1 text-sm text-muted-foreground">
            {missing(missingProjects, "project")} Those that free the most are listed.
          </p>
        )}
      </div>
      {shared.length > 0 && (
        <section aria-labelledby={sharedId} className="surface mt-4 text-sm">
          <h2 id={sharedId} className="text-base font-semibold">
            Caches and tools
          </h2>
          <p className="max-w-prose text-muted-foreground">These belong to no single project.</p>
          <ul aria-labelledby={sharedId} className="mt-1">
            {shared.map((finding) => (
              <FindingItem key={finding.id} finding={finding} onShow={props.onShow} />
            ))}
          </ul>
        </section>
      )}

      {versions.length > 0 && <Versions versions={versions} findings={findings} />}
    </>
  );
}

/** Picks all that can go without a look. Its amount is that of all of them, so all must be listed. */
function PickAllLowRisk({ analysis, complete }: { analysis: Analysis; complete: boolean }) {
  const boxId = useId();
  const noteId = useId();
  const low = lowRiskOf(analysis.findings);
  if (low.length === 0) return null;
  const amount = formatReclaimable(analysis.lowRisk);
  return (
    <div className="mt-3 flex items-start gap-2.5">
      <PickBox id={boxId} choices={low} aria-describedby={noteId} className="mt-1" />
      <div className="max-w-prose">
        <label htmlFor={boxId} className="font-semibold">
          {complete ? "Select everything of low risk" : "Select all listed findings of low risk"}
          {complete && amount !== "nothing" && `: ${amount}`}
        </label>
        <p id={noteId} className="text-sm text-muted-foreground">
          What needs a look first is picked one by one.
        </p>
      </div>
    </div>
  );
}

function missing(count: number, noun: string): string {
  return `${formatQuantity(count, `more ${noun}`)} ${count === 1 ? "is" : "are"} not listed.`;
}

function Versions({ versions, findings }: { versions: ToolVersions[]; findings: Finding[] }) {
  const headingId = useId();
  const paths = new Map(findings.map(({ id, path }) => [id, path]));
  return (
    <section aria-labelledby={headingId} className="surface mt-4 text-sm">
      <h2 id={headingId} className="text-base font-semibold">
        Installed more than once
      </h2>
      {versions.map(({ name, installed }) => (
        <div key={name} className="mt-2">
          <h3 className="font-semibold wrap-anywhere">{name}</h3>
          <ul aria-label={`Versions of ${name}`}>
            {installed.map(({ version, finding }) => {
              const path = paths.get(finding);
              return (
                <li key={`${version} ${String(finding)}`} className="flex gap-3">
                  <span className="w-24 shrink-0 wrap-anywhere tabular-nums">{version}</span>
                  {path === undefined ? (
                    <span className="text-muted-foreground">Its place is not listed.</span>
                  ) : (
                    <PathLine path={path} className="min-w-0 flex-1 text-muted-foreground" />
                  )}
                </li>
              );
            })}
          </ul>
        </div>
      ))}
    </section>
  );
}
