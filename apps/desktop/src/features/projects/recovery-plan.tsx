import { Copy } from "lucide-react";
import { useState } from "react";
import type { Restoration } from "@/bindings";
import { Name } from "@/components/name";
import { Button } from "@/components/ui/button";
import { visible } from "@/lib/format";

/** A rebuild suggestion is not a backup. Paths here are display strings only. */
export function RecoveryPlan({
  path,
  project,
  restoration,
}: {
  path: string;
  project?: string;
  restoration: Restoration;
}) {
  const { command, downloads } = restoration;
  const [open, setOpen] = useState(false);
  const [message, setMessage] = useState("");

  async function copy(text: string) {
    try {
      await navigator.clipboard.writeText(text);
      setMessage("Command copied.");
    } catch {
      setMessage("Select the command above and use your desktop’s Copy action.");
    }
  }

  return (
    <details
      onToggle={(event) => {
        setOpen(event.currentTarget.open);
        setMessage("");
      }}
      className="mt-2 rounded-xl border bg-popover text-[13px] text-foreground"
    >
      <summary className="cursor-pointer rounded-xl px-3 py-2 font-semibold text-secondary-foreground focus-visible:outline-2">
        Recovery plan
      </summary>
      {open && (
        <div className="space-y-3 px-3 pb-3 wrap-anywhere">
          <dl className="divide-y">
            <div className="py-2">
              <dt className="font-semibold">Original location</dt>
              <dd className="font-path">
                <Name text={path} />
              </dd>
            </div>
            {project && (
              <div className="py-2">
                <dt className="font-semibold">Project</dt>
                <dd className="font-path">
                  <Name text={project} />
                </dd>
              </div>
            )}
            <div className="py-2">
              <dt className="font-semibold">Network access</dt>
              <dd>
                {downloads
                  ? "Downloads may be required."
                  : command
                    ? "No downloads expected."
                    : "No download information available."}
              </dd>
            </div>
          </dl>
          {command && (
            <div className="space-y-2">
              <strong>Rebuild command</strong>
              <p>Review the command first. Run it only in a project you trust.</p>
              <code className="block rounded-lg bg-muted p-3 font-mono whitespace-pre-wrap select-all">
                {visible(command)}
              </code>
              <Button
                variant="outline"
                size="sm"
                onClick={() => {
                  void copy(visible(command));
                }}
              >
                <Copy aria-hidden />
                Copy command
              </Button>
              <p role="status" className="text-muted-foreground empty:hidden">
                {message}
              </p>
            </div>
          )}
          <p className="rounded-lg bg-secondary p-3 text-secondary-foreground">
            <strong>Keep manual changes.</strong> Rebuilding cannot recover files you added or
            edited by hand. Save them separately before cleanup.
          </p>
          <p>
            To restore the original after cleanup, choose <strong>Put back</strong> in Cleanups
            while the item is still in the trash.
          </p>
        </div>
      )}
    </details>
  );
}
