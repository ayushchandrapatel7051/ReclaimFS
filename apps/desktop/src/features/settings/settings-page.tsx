import { ArrowLeft, FolderPlus, X } from "lucide-react";
import { useEffect, useId, useRef, useState, type ReactNode, type Ref } from "react";
import { flushSync } from "react-dom";
import type { SettingsReport } from "@/bindings";
import { Notice } from "@/components/notice";
import { Button } from "@/components/ui/button";
import { toCommandError, type UiError } from "@/lib/command-error";
import { useAnswer } from "@/lib/use-answer";
import {
  excludeFolder,
  excludeName,
  getSettings,
  saveSnapshots,
  stopExcluding,
  stopKeeping,
} from "./settings";

/** What the user left out of scans and wants to keep, and whether scans are remembered. */
export function SettingsPage({
  onClose,
  appearanceChoice,
}: {
  onClose: () => void;
  appearanceChoice: ReactNode;
}) {
  const { value, error, loading, retry } = useAnswer(getSettings);
  /** The settings after the last change. */
  const [changed, setChanged] = useState<SettingsReport | null>(null);
  /** Set when a change found that the file is no longer valid. */
  const [broken, setBroken] = useState<UiError | null>(null);
  const [failure, setFailure] = useState<string | null>(null);
  const [announcement, setAnnouncement] = useState("");
  const heading = useRef<HTMLHeadingElement>(null);

  useEffect(() => {
    heading.current?.focus();
  }, []);

  const settings = changed ?? value;
  const unreadable = broken ?? error;

  /** Runs one change. What it rejects with is said here, unless `onError` takes it. */
  function change(
    run: () => Promise<SettingsReport | null>,
    onDone: (report: SettingsReport) => void,
    onError?: (error: UiError) => boolean,
  ) {
    setFailure(null);
    setAnnouncement("");
    run().then(
      (report) => {
        if (report) onDone(report);
      },
      (reason: unknown) => {
        const problem = toCommandError(reason);
        if (problem.code === "settings_unreadable") setBroken(problem);
        else if (!onError?.(problem)) setFailure(problem.message);
      },
    );
  }

  /** Takes over the new settings at once, so that the focus can move to what they show. */
  function show(report: SettingsReport, said: string) {
    flushSync(() => {
      setChanged(report);
      setAnnouncement(said);
    });
  }

  function tryAgain() {
    setBroken(null);
    setChanged(null);
    retry();
  }

  return (
    <main className="page">
      <div className="context-bar">
        <Button variant="ghost" size="sm" onClick={onClose} className="-ml-2.5">
          <ArrowLeft aria-hidden />
          Back to overview
        </Button>
      </div>
      <h1 ref={heading} tabIndex={-1} className="page-title">
        Settings
      </h1>
      <p className="mt-1.5 text-muted-foreground">Choose what to scan and what to protect.</p>
      <p role="status" className="sr-only">
        {announcement}
      </p>

      <div className="mt-6 grid items-start gap-(--space) min-[59rem]:grid-cols-[minmax(0,1.55fr)_minmax(300px,1fr)]">
        <div className="grid min-w-0 gap-(--space)">
          {unreadable ? (
            <Notice role="alert" className="mt-6">
              <p className="font-semibold">The settings could not be read.</p>
              <p className="text-muted-foreground">The system reported: {unreadable.message}</p>
              <Button variant="outline" size="sm" className="mt-2" onClick={tryAgain}>
                Try again
              </Button>
            </Notice>
          ) : loading || !settings ? (
            <p className="mt-6 text-muted-foreground">Reading the settings…</p>
          ) : (
            <>
              {failure !== null && (
                <Notice role="alert" className="mt-4">
                  <p className="font-semibold">That did not work.</p>
                  <p className="text-muted-foreground">The system reported: {failure}</p>
                </Notice>
              )}
              <Excluded entries={settings.exclude} change={change} show={show} />
              <Kept entries={settings.keep} change={change} show={show} />

              {/* Without a home directory there is no file, and a change fails with a message. */}
              {settings.file !== "" && (
                <div className="text-[13px] text-pretty wrap-anywhere text-muted-foreground">
                  {settings.portableFolder !== null && (
                    <p className="mb-2">
                      ReclaimFS is portable here: settings, remembered scans and the history of
                      cleanups are in {settings.portableFolder}, next to the program.
                    </p>
                  )}
                  <p>These settings are in {settings.file}. You can also edit that file by hand.</p>
                </div>
              )}
            </>
          )}
        </div>
        <div className="grid min-w-0 gap-(--space)">
          {!unreadable && !loading && settings && (
            <Remembered enabled={settings.snapshots} change={change} show={show} />
          )}
          <Section title="Appearance">
            <div className="mt-3">{appearanceChoice}</div>
            <p className="mt-3 text-sm text-muted-foreground">
              Light is the default. System follows your desktop as it changes.
            </p>
          </Section>
        </div>
      </div>
    </main>
  );
}

interface ListProps {
  entries: string[];
  change: (
    run: () => Promise<SettingsReport | null>,
    onDone: (report: SettingsReport) => void,
    onError?: (error: UiError) => boolean,
  ) => void;
  show: (report: SettingsReport, said: string) => void;
}

function Excluded({ entries, change, show }: ListProps) {
  const [name, setName] = useState("");
  const [invalid, setInvalid] = useState<string | null>(null);
  const addFolder = useRef<HTMLButtonElement>(null);
  const field = useRef<HTMLInputElement>(null);
  const choosing = useRef(false);
  const fieldId = useId();
  const hintId = useId();
  const errorId = useId();

  function pick() {
    if (choosing.current) return;
    choosing.current = true;
    change(
      () => excludeFolder().finally(() => (choosing.current = false)),
      (report) => {
        show(report, "The folder is left out from the next scan on.");
      },
    );
  }

  function add(event: { preventDefault: () => void }) {
    event.preventDefault();
    setInvalid(null);
    change(
      () => excludeName(name),
      (report) => {
        setName("");
        show(report, `${name} is left out from the next scan on.`);
      },
      ({ code, message }) => {
        if (code !== "invalid_entry") return false;
        setInvalid(`${message.charAt(0).toUpperCase()}${message.slice(1)}.`);
        field.current?.focus();
        return true;
      },
    );
  }

  return (
    <Section
      title="Left out of scans"
      intro="Scans do not look at these, so their size is not known. A change counts from the next scan on."
    >
      <Entries
        label="Left out of scans"
        entries={entries}
        describe={(entry) => (entry.startsWith("/") ? null : "Every file or folder with this name")}
        empty="Nothing is left out."
        onRemove={(entry, focusNext) => {
          change(
            () => stopExcluding(entry),
            (report) => {
              show(report, `${entry} is no longer left out.`);
              focusNext(addFolder.current);
            },
          );
        }}
      />
      <Button ref={addFolder} variant="outline" className="mt-3" onClick={pick}>
        <FolderPlus aria-hidden />
        Add a folder…
      </Button>

      <form onSubmit={add} className="mt-5">
        <label htmlFor={fieldId} className="block font-semibold">
          Leave out by name
        </label>
        <p id={hintId} className="text-sm text-pretty text-muted-foreground">
          For example *.iso. In a name, * stands for any characters and ? for one.
        </p>
        <div className="mt-1 flex flex-wrap gap-2">
          <input
            ref={field}
            id={fieldId}
            value={name}
            onChange={(event) => {
              setName(event.target.value);
              setInvalid(null);
            }}
            aria-invalid={invalid !== null}
            aria-describedby={invalid === null ? hintId : `${errorId} ${hintId}`}
            autoCapitalize="off"
            autoComplete="off"
            spellCheck={false}
            className="h-9 min-w-0 flex-1 rounded-md border border-input bg-popover px-3 text-popover-foreground focus-visible:outline-2 aria-invalid:border-destructive sm:max-w-80"
          />
          <Button type="submit" variant="outline">
            Leave out
          </Button>
        </div>
        {invalid !== null && (
          <p id={errorId} role="alert" className="mt-1 text-sm text-destructive">
            {invalid}
          </p>
        )}
      </form>
    </Section>
  );
}

function Kept({ entries, change, show }: ListProps) {
  const heading = useRef<HTMLHeadingElement>(null);

  return (
    <Section
      title="Kept folders"
      headingRef={heading}
      intro="Scans still measure these, but ReclaimFS never suggests to remove anything in them."
    >
      <Entries
        label="Kept folders"
        entries={entries}
        empty="No folder is kept. To keep one, open the result of a scan and choose it in the Projects tab."
        onRemove={(entry, focusNext) => {
          change(
            () => stopKeeping(entry),
            (report) => {
              show(report, `${entry} is no longer kept.`);
              focusNext(heading.current);
            },
          );
        }}
      />
    </Section>
  );
}

/** The box shows what is saved, so it changes only once the answer is there. */
function Remembered({
  enabled,
  change,
  show,
}: { enabled: boolean } & Pick<ListProps, "change" | "show">) {
  const saving = useRef(false);
  const hintId = useId();

  function save(next: boolean) {
    if (saving.current) return;
    saving.current = true;
    change(
      () => saveSnapshots(next).finally(() => (saving.current = false)),
      (report) => {
        show(report, next ? "Scans are remembered." : "Scans are no longer remembered.");
      },
    );
  }

  return (
    <Section title="Earlier scans">
      <label className="mt-1 flex items-start gap-2 font-semibold">
        <input
          type="checkbox"
          checked={enabled}
          onChange={(event) => {
            save(event.target.checked);
          }}
          aria-describedby={hintId}
          className="mt-1 size-4 shrink-0 accent-primary"
        />
        Remember scans to see later what has grown
      </label>
      <p id={hintId} className="mt-1 max-w-prose text-sm text-pretty text-muted-foreground">
        Stored are sizes, dates and the names of folders from 1 MiB and files from 16 MiB, never
        what is in them. All of it stays on this computer. Turning this off keeps what is already
        there.
      </p>
    </Section>
  );
}

function Section({
  title,
  intro,
  headingRef,
  children,
}: {
  title: string;
  intro?: string;
  headingRef?: Ref<HTMLHeadingElement>;
  children: ReactNode;
}) {
  const id = useId();
  return (
    <section aria-labelledby={id} className="surface">
      <h2 ref={headingRef} id={id} tabIndex={-1} className="section-title mb-2 outline-none">
        {title}
      </h2>
      {intro !== undefined && (
        <p className="mb-2 max-w-prose text-pretty text-muted-foreground">{intro}</p>
      )}
      {children}
    </section>
  );
}

interface EntriesProps {
  label: string;
  entries: string[];
  describe?: (entry: string) => string | null;
  empty: string;
  /** `focusNext` moves the focus to the entry that took the place, or to `otherwise`. */
  onRemove: (entry: string, focusNext: (otherwise: HTMLElement | null) => void) => void;
}

function Entries({ label, entries, describe, empty, onRemove }: EntriesProps) {
  const list = useRef<HTMLUListElement>(null);

  if (entries.length === 0) return <p className="mt-2 max-w-prose text-pretty">{empty}</p>;

  return (
    <ul ref={list} role="list" aria-label={label} className="mt-2 divide-y border-y">
      {entries.map((entry, index) => {
        const note = describe?.(entry);
        return (
          // A file edited by hand can name an entry twice.
          <li key={`${String(index)} ${entry}`} className="flex items-center gap-3 py-1.5">
            <div className="min-w-0 flex-1 wrap-anywhere">
              <p>{entry}</p>
              {note && <p className="text-sm text-muted-foreground">{note}</p>}
            </div>
            <Button
              variant="ghost"
              size="sm"
              aria-label={`Remove ${entry}`}
              onClick={() => {
                const parent = list.current?.parentElement;
                onRemove(entry, (otherwise) => {
                  // The list is gone once it is empty.
                  const buttons = parent?.querySelectorAll<HTMLElement>("li button") ?? [];
                  (buttons[Math.min(index, buttons.length - 1)] ?? otherwise)?.focus();
                });
              }}
            >
              <X aria-hidden />
              Remove
            </Button>
          </li>
        );
      })}
    </ul>
  );
}
