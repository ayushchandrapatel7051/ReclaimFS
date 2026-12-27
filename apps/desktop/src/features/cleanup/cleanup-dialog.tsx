import { useEffect, useRef, useState } from "react";
import type { CleanupPreview, RunProgress, RunReport } from "@/bindings";
import { PathLine } from "@/components/path-line";
import { Notice } from "@/components/notice";
import { Button } from "@/components/ui/button";
import { Dialog, DialogContent, DialogDescription, DialogTitle } from "@/components/ui/dialog";
import { toCommandError, type UiError } from "@/lib/command-error";
import { formatCount } from "@/lib/format";
import { cancelCleanup, runCleanup } from "./cleanup";
import { Amounts, PreviewList } from "./dialog-preview";
import { RunResult } from "./dialog-result";
import { actionLabel, countOf, outcome, TITLES } from "./dialog-words";

type Step =
  | { name: "asking" }
  /** `outdated`: it can no longer be approved. */
  | { name: "preview"; preview: CleanupPreview; outdated: boolean }
  | { name: "running"; progress: RunProgress | null; stopping: boolean }
  | { name: "finished"; report: RunReport }
  /** Stopped before the first item. */
  | { name: "cancelled" }
  /** `ran`: something may have been touched. */
  | { name: "failed"; error: UiError; during: "preview" | "run"; ran: boolean };

interface CleanupDialogProps {
  /** Asks for the preview. Called when the dialog opens, and again for a new preview. */
  ask: () => Promise<CleanupPreview>;
  /** `changed` says whether something was tried, so that the figures on the screen are old. */
  onClose: (changed: boolean) => void;
  /** Offered after a run, if the result on the screen can be made new. */
  onScanAgain?: () => void;
}

const OUTDATED = "This preview is no longer valid. Check again to see what is there now.";

const NOT_YET = "Nothing is changed until you agree.";

/** Whether the preview has been approved. */
const isDecided = (step: Step) =>
  step.name === "running" || step.name === "finished" || (step.name === "failed" && step.ran);

/** Before the first item there is nothing to finish. */
function stopLabel(progress: RunProgress | null, stopping: boolean): string {
  if (progress === null) return stopping ? "Stopping…" : "Stop";
  return stopping ? "Stopping after this item…" : "Stop after this item";
}

const expired = ({ expiresAt }: CleanupPreview) => Date.now() >= expiresAt * 1000;

/** The way from a selection to its end: preview, approval, progress and result. For all three actions. */
export function CleanupDialog({ ask, onClose, onScanAgain }: CleanupDialogProps) {
  const [step, setStep] = useState<Step>({ name: "asking" });
  /** Counts the previews that were asked for. */
  const [round, setRound] = useState(0);
  // The title does not change when the preview is gone, during and after a run.
  const [title, setTitle] = useState("Cleanup");
  const question = useRef(ask);
  const [opener] = useState(() => document.activeElement);
  const heading = useRef<HTMLHeadingElement>(null);
  const cancel = useRef<HTMLButtonElement>(null);

  useEffect(() => {
    let old = false;
    question.current().then(
      (preview) => {
        if (old) return;
        setTitle(TITLES[preview.action]);
        setStep({ name: "preview", preview, outdated: expired(preview) });
      },
      (error: unknown) => {
        if (old) return;
        setStep({ name: "failed", error: toCommandError(error), during: "preview", ran: false });
      },
    );
    return () => {
      old = true;
    };
  }, [round]);

  useEffect(() => {
    if (step.name !== "preview" || step.outdated) return;
    const timer = setTimeout(
      () => {
        setStep({ ...step, outdated: true });
      },
      step.preview.expiresAt * 1000 - Date.now(),
    );
    return () => {
      clearTimeout(timer);
    };
  }, [step]);

  // What had the focus is often gone with the last step. Cancel is the safe place for it.
  useEffect(() => {
    (cancel.current ?? heading.current)?.focus();
  }, [step.name]);

  function again() {
    setStep({ name: "asking" });
    setRound((previous) => previous + 1);
  }

  function approve(preview: CleanupPreview) {
    // A timer can be late, for example after the computer slept.
    if (expired(preview)) {
      setStep({ name: "preview", preview, outdated: true });
      return;
    }
    setStep({ name: "running", progress: null, stopping: false });
    runCleanup(preview.code, (event) => {
      if (event.type === "progress") {
        setStep((previous) => ({
          name: "running",
          progress: event,
          stopping: previous.name === "running" && previous.stopping,
        }));
      } else if (event.type === "finished") {
        setStep({ name: "finished", report: event.report });
      } else {
        const { error } = event;
        setStep((previous) =>
          // Stopping during the check before the first item ends like this, and is what was asked for.
          previous.name === "running" &&
          previous.stopping &&
          previous.progress === null &&
          error.code === "cleanup_failed"
            ? { name: "cancelled" }
            : { name: "failed", error, during: "run", ran: true },
        );
      }
    }).catch((error: unknown) => {
      // A rejected call has touched nothing.
      const known = toCommandError(error);
      if (known.code === "preview_outdated") {
        setStep({ name: "preview", preview, outdated: true });
      } else {
        setStep({ name: "failed", error: known, during: "run", ran: false });
      }
    });
  }

  const changed = step.name === "finished" || (step.name === "failed" && step.ran);

  function close() {
    if (step.name === "running") return;
    // Stops a preview that is being made, and makes one that waits void.
    if (!changed) void cancelCleanup();
    onClose(changed);
  }

  return (
    <Dialog open onOpenChange={close}>
      <DialogContent
        className="max-w-3xl p-4 text-sm sm:p-6"
        // Without a trigger of its own, the dialog does not know where the focus came from.
        onCloseAutoFocus={(event) => {
          event.preventDefault();
          const focused = document.activeElement;
          if (focused && focused !== document.body) return;
          const back =
            opener?.isConnected && opener !== document.body
              ? opener
              : document.querySelector("main h1");
          if (back instanceof HTMLElement) back.focus();
        }}
      >
        <DialogTitle ref={heading} tabIndex={-1}>
          {title}
        </DialogTitle>
        <DialogDescription className="text-muted-foreground">
          {isDecided(step) ? "What you agreed to in the preview." : NOT_YET}
        </DialogDescription>
        {/* Says the steps, not every item. */}
        <p role="status" className="sr-only">
          {announcement(step)}
        </p>

        {step.name === "asking" && <p className="mt-3">Looking at what is there…</p>}
        {step.name === "preview" && (
          <>
            {step.preview.items.length === 0 && (
              <p className="mt-3 font-semibold">Nothing can be done. The reasons are below.</p>
            )}
            <div
              role="region"
              aria-label="What would happen"
              tabIndex={0}
              // WebKitGTK lays the scroll bar over the content.
              className="relative mt-3 min-h-40 shrink overflow-y-auto pr-5.5 focus-visible:outline-2"
            >
              <PreviewList preview={step.preview} />
            </div>
            {step.preview.items.length > 0 && (
              <div className="mt-3 space-y-1 rounded-xl bg-secondary p-4 text-secondary-foreground">
                <Amounts preview={step.preview} />
              </div>
            )}
            {step.outdated && (
              <Notice role="alert" className="mt-3">
                <p>{OUTDATED}</p>
              </Notice>
            )}
          </>
        )}
        {step.name === "running" && (
          <div className="mt-3">
            <Progress progress={step.progress} />
          </div>
        )}
        {step.name === "finished" && (
          <div
            role="region"
            aria-label="Result of the cleanup"
            tabIndex={0}
            className="relative mt-3 min-h-40 shrink overflow-y-auto pr-5.5 focus-visible:outline-2"
          >
            <RunResult report={step.report} />
          </div>
        )}
        {step.name === "cancelled" && (
          <p className="mt-3 font-semibold">Cancelled. Nothing was changed.</p>
        )}
        {step.name === "failed" && step.error.code === "preview_outdated" && (
          <Notice role="alert" className="mt-3">
            <p>{OUTDATED}</p>
          </Notice>
        )}
        {step.name === "failed" && step.error.code !== "preview_outdated" && (
          <Notice role="alert" className="mt-3">
            <p>
              {step.during === "preview"
                ? "What is there could not be checked."
                : step.ran
                  ? "The cleanup did not finish. Open Cleanups to see what was done."
                  : "Nothing was changed."}{" "}
              The system reported: {step.error.message}
            </p>
          </Notice>
        )}

        <div className="mt-4 flex shrink-0 flex-wrap justify-end gap-2">
          {(step.name === "asking" || step.name === "preview") && (
            <Button ref={cancel} variant="outline" onClick={close}>
              {step.name === "preview" && step.preview.items.length === 0 ? "Close" : "Cancel"}
            </Button>
          )}
          {step.name === "preview" && step.outdated && (
            <Button className={ACT} onClick={again}>
              Check again
            </Button>
          )}
          {step.name === "preview" && !step.outdated && step.preview.items.length > 0 && (
            <Button
              // Moving to the trash can be undone, removing for good cannot.
              variant={step.preview.action === "purge" ? "destructive" : "default"}
              className={ACT}
              onClick={() => {
                approve(step.preview);
              }}
            >
              {actionLabel(step.preview.action, step.preview.items)}
            </Button>
          )}
          {step.name === "running" && (
            <Button
              variant="outline"
              className={`${ACT} aria-disabled:opacity-50`}
              aria-disabled={step.stopping}
              onClick={() => {
                setStep({ ...step, stopping: true });
                void cancelCleanup();
              }}
            >
              {stopLabel(step.progress, step.stopping)}
            </Button>
          )}
          {step.name === "failed" && step.during === "preview" && (
            <Button variant="outline" onClick={again}>
              {step.error.code === "preview_outdated" ? "Check again" : "Try again"}
            </Button>
          )}
          {changed && onScanAgain && (
            <Button
              variant="outline"
              onClick={() => {
                onClose(true);
                onScanAgain();
              }}
            >
              Scan again
            </Button>
          )}
          {(step.name === "finished" || step.name === "cancelled" || step.name === "failed") && (
            <Button onClick={close}>Close</Button>
          )}
        </div>
      </DialogContent>
    </Dialog>
  );
}

/** A long label wraps in a narrow window or with large text. */
const ACT = "h-auto min-h-9 max-w-full shrink whitespace-normal";

function Progress({ progress }: { progress: RunProgress | null }) {
  if (!progress) return <p>Checking everything again…</p>;
  const { done, total, current } = progress;
  if (done >= total) return <p>Finishing…</p>;
  return (
    <>
      <p className="font-semibold tabular-nums">
        Item {formatCount(done + 1)} of {formatCount(total)}
      </p>
      <PathLine path={current} className="text-muted-foreground" />
    </>
  );
}

function announcement(step: Step): string {
  switch (step.name) {
    case "asking":
      return "Looking at what is there.";
    case "preview":
      if (step.outdated) return "";
      return step.preview.items.length === 0
        ? "Nothing can be done."
        : `Preview ready: ${countOf(step.preview.items)}.`;
    case "running":
      return step.stopping ? "Stopping." : "Working.";
    case "finished":
      return outcome(step.report.action, step.report.items);
    case "cancelled":
      return "Cancelled. Nothing was changed.";
    case "failed":
      // It appears as an alert.
      return "";
  }
}
