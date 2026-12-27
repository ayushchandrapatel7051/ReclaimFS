import { FolderOpen } from "lucide-react";
import { useState, type MouseEvent } from "react";
import type { Finding, Project } from "@/bindings";
import { Name } from "@/components/name";
import { Notice } from "@/components/notice";
import { Button } from "@/components/ui/button";
import type { Location } from "@/features/explore/location";
import { keepFolder, stopKeeping } from "@/features/settings/settings";
import { toCommandError } from "@/lib/command-error";
import { formatDate, formatQuantity } from "@/lib/format";
import { Command, FindingItem } from "./finding-item";
import { PartsBar } from "./parts-bar";

export interface ProjectDetailsProps {
  scanId: number;
  project: Project;
  findings: Finding[];
  /** Whether the analysis is being read again. */
  loading: boolean;
  /** The settings changed, so the analysis is another one. `button` had the focus. */
  onChanged: (button: HTMLElement) => void;
  onShow: (location: Location) => void;
}

export function ProjectDetails(props: ProjectDetailsProps) {
  const { project, onShow } = props;
  // The history is never offered for removal. All there is to say is whether Git can pack it better.
  const findings = props.findings.filter(({ group }) => group !== "history");
  const packing = props.findings.find(({ group }) => group === "history")?.cleanup;
  return (
    <div className="grid items-start gap-x-6 py-4 sm:px-3 xl:grid-cols-[minmax(0,2fr)_minmax(0,3fr)]">
      <div>
        <PartsBar project={project} />
        <div className="mt-2 max-w-prose space-y-1 wrap-anywhere">
          <p>{describeGit(project)}</p>
          {packing && (
            <p>
              <Command text={packing} /> can make its history smaller.
            </p>
          )}
          {project.issues.length > 0 && (
            <ul aria-label="Issues of the project">
              {project.issues.map(({ kind, detail }) => (
                <li key={`${kind} ${detail}`}>{detail}</li>
              ))}
            </ul>
          )}
        </div>
        <Actions {...props} />
      </div>
      {findings.length > 0 ? (
        <ul
          aria-label={`Found in ${project.name}`}
          className="mt-2 border-t xl:mt-0 xl:border-t-0 xl:border-l xl:pl-5"
        >
          {findings.map((finding) => (
            <FindingItem key={finding.id} finding={finding} project={project} onShow={onShow} />
          ))}
        </ul>
      ) : (
        <p className="mt-2 text-muted-foreground">
          No packages, build output or caches are listed for this project.
        </p>
      )}
    </div>
  );
}

function describeGit({ git, lastCommit }: Project): string {
  if (git === null) return "Not in a Git repository.";
  const commit = lastCommit === null ? "" : ` Last commit on ${formatDate(lastCommit)}.`;
  switch (git.type) {
    case "clean":
      return `Git: no uncommitted changes.${commit}`;
    case "changed": {
      const differ =
        git.count === 1
          ? "differs from the last commit or is"
          : "differ from the last commit or are";
      return `Git: ${formatQuantity(git.count, "file")} ${differ} new.${commit}`;
    }
    case "unknown":
      return `There may be uncommitted changes, because Git could not be asked: ${git.reason}.${commit}`;
  }
}

function Actions({ scanId, project, loading, onChanged, onShow }: ProjectDetailsProps) {
  const [saving, setSaving] = useState(false);
  const [failure, setFailure] = useState<string | null>(null);
  const { id, path, keptBy } = project;
  const keptHere = keptBy === path;
  const busy = saving || loading;

  async function change({ currentTarget }: MouseEvent<HTMLButtonElement>) {
    // The button stays focusable while it waits, so that the focus is not lost.
    if (busy) return;
    setSaving(true);
    setFailure(null);
    try {
      await (keptHere ? stopKeeping(keptBy) : keepFolder(scanId, id));
      onChanged(currentTarget);
    } catch (error) {
      setFailure(toCommandError(error).message);
    }
    setSaving(false);
  }

  return (
    <div className="mt-2">
      {keptBy !== null && (
        <p className="mb-2 max-w-prose wrap-anywhere">
          {keptHere ? (
            "You chose to keep this folder, so nothing in it is suggested."
          ) : (
            <>
              Nothing in it is suggested, because you chose to keep <Name text={keptBy} />.
            </>
          )}
        </p>
      )}
      <div className="flex flex-wrap gap-2">
        <Button
          variant="outline"
          size="sm"
          className="scroll-mt-10"
          aria-label={`Show contents of ${project.name}`}
          onClick={() => {
            onShow({ directory: id, selected: null });
          }}
        >
          <FolderOpen aria-hidden />
          Show contents
        </Button>
        {(keptBy === null || keptHere) && (
          <Button
            variant="outline"
            size="sm"
            className="h-auto min-h-8 scroll-mt-10 py-1 text-left whitespace-normal aria-disabled:opacity-50"
            aria-disabled={busy}
            onClick={(event) => {
              void change(event);
            }}
          >
            {keptHere ? "Allow suggestions again" : "Never suggest anything in it"}
          </Button>
        )}
      </div>
      {failure !== null && (
        <Notice role="alert" className="mt-2">
          <p>The setting was not changed. The system reported: {failure}</p>
        </Notice>
      )}
    </div>
  );
}
