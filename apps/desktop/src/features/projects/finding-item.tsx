import { FolderOpen } from "lucide-react";
import { useId } from "react";
import type { Finding, Project } from "@/bindings";
import { Name } from "@/components/name";
import { PathLine } from "@/components/path-line";
import { Button } from "@/components/ui/button";
import { canPick, choiceOf, PickBox } from "@/features/cleanup/pick";
import type { Location } from "@/features/explore/location";
import { formatBytes, formatSize } from "@/lib/format";
import { formatReclaimable } from "./describe";
import { RecoveryPlan } from "./recovery-plan";
import { RiskLabel } from "./risk-label";

interface FindingItemProps {
  finding: Finding;
  /** The project that holds it. */
  project?: Project;
  onShow: (location: Location) => void;
}

/** One directory that a developer tool made. What it is and what it risks comes before the rest. */
export function FindingItem({ finding, project, onShow }: FindingItemProps) {
  const titleId = useId();
  const pathId = useId();
  const { title, path, allocatedBytes, complete, risk, reasons, evidence, cleanup, restoration } =
    finding;
  const freed = freedNote(finding);
  // A reason often repeats an issue word for word.
  const issues = finding.issues.filter(({ detail }) => !reasons.includes(detail));
  const inside =
    project !== undefined && path.startsWith(`${project.path}/`)
      ? path.slice(project.path.length + 1)
      : null;

  return (
    <li className="flex gap-2.5 border-t py-3 first:border-t-0">
      {canPick(finding) ? (
        <PickBox
          choices={[choiceOf(finding)]}
          aria-label={`Select ${title}${project === undefined ? "" : ` in ${project.name}`}`}
          aria-describedby={pathId}
          className="mt-1 scroll-mt-10"
        />
      ) : (
        <span className="w-4 shrink-0" />
      )}
      <div className="min-w-0 flex-1">
        <div className="flex flex-wrap items-baseline justify-between gap-x-4 gap-y-1">
          <div className="min-w-0 flex-1 basis-48">
            <h3 id={titleId} className="font-semibold wrap-anywhere">
              {title}
            </h3>
            {inside === null ? (
              <PathLine id={pathId} path={path} className="text-muted-foreground" />
            ) : (
              <p id={pathId} className="wrap-anywhere text-muted-foreground">
                <Name text={inside} />
              </p>
            )}
          </div>
          <p className="flex flex-wrap items-center gap-x-4">
            <span className="font-semibold whitespace-nowrap tabular-nums">
              {formatSize(allocatedBytes, complete)}
            </span>
            <RiskLabel risk={risk} />
          </p>
        </div>

        <div className="mt-1 max-w-prose space-y-1 wrap-anywhere">
          {freed !== null && <p>{freed}</p>}
          {reasons.length > 0 && <Sentences label="Reasons" sentences={reasons} />}
          {issues.length > 0 && (
            <Sentences label="Issues" sentences={issues.map(({ detail }) => detail)} />
          )}
        </div>

        <div className="mt-2 max-w-prose space-y-1 text-[0.8125rem] wrap-anywhere text-muted-foreground">
          {evidence.length > 0 && <Sentences label="Recognised by" sentences={evidence} />}
          <Restore finding={finding} />
          {cleanup !== null && (
            <p>
              Its tool can remove it with <Command text={cleanup} />
            </p>
          )}
        </div>

        {canPick(finding) && (
          <RecoveryPlan path={path} project={project?.path} restoration={restoration} />
        )}
        <Button
          variant="outline"
          size="sm"
          className="mt-2 scroll-mt-10"
          aria-describedby={`${titleId} ${pathId}`}
          onClick={() => {
            onShow({ directory: finding.id, selected: null });
          }}
        >
          <FolderOpen aria-hidden />
          Show contents
        </Button>
      </div>
    </li>
  );
}

function Sentences({ label, sentences }: { label: string; sentences: string[] }) {
  return (
    <ul aria-label={label}>
      {sentences.map((sentence) => (
        <li key={sentence}>{sentence}</li>
      ))}
    </ul>
  );
}

/** What removing it frees, if that is not simply its size. */
function freedNote({ reclaimable, allocatedBytes }: Finding): string | null {
  if (reclaimable.type === "unknown") return "How much removing it frees is unknown.";
  const { type, bytes } = reclaimable;
  if (bytes >= allocatedBytes) return null;
  if (type === "atLeast") {
    return bytes === 0
      ? "How much removing it frees is unknown."
      : `Frees at least ${formatBytes(bytes)}.`;
  }
  const why = "because other folders use the same files.";
  return `Frees ${formatReclaimable(reclaimable)}, ${why}`;
}

function Restore({ finding: { restoration, group } }: { finding: Finding }) {
  const { command, downloads } = restoration;
  if (command !== null) {
    return (
      <p>
        Get it back with <Command text={command} />
        {downloads ? ", which downloads from the network." : ", which downloads nothing."}
      </p>
    );
  }
  if (group !== "cache") return <p>No single command brings it back.</p>;
  return (
    <p>
      {downloads
        ? "Its tool downloads it again when it needs it."
        : "Its tool fills it again by itself."}
    </p>
  );
}

/** A command to copy by hand. It is never run from here. */
export function Command({ text }: { text: string }) {
  return (
    <code className="rounded-sm bg-muted px-1 font-mono wrap-anywhere text-foreground select-all">
      {text}
    </code>
  );
}
