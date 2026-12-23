import { mockIPC } from "@tauri-apps/api/mocks";
import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import type { Analysis, AnalysisReport, Finding, Reclaimable } from "@/bindings";
import { SelectionProvider } from "@/features/cleanup/selection";
import type { Location } from "@/features/explore/location";
import { startScan } from "@/features/scan/scan";
import { analysisOf } from "@/test/analysis";
import { installBackend, type BackendOptions } from "@/test/backend";
import { GIB, idOf, inventedDisk, scanned } from "@/test/disk";
import { ProjectsView } from "./projects-view";
import { summarize } from "./summary";

const disk = inventedDisk(20);
const entries = scanned(disk);

/** Renders the view of a finished scan of the invented disk. */
async function show(options: BackendOptions = {}) {
  installBackend({ disk, ...options });
  let scanId = 0;
  await new Promise<void>((resolve) => {
    void startScan(0, (event) => {
      if (event.type !== "finished") return;
      scanId = event.scanId;
      resolve();
    });
  });
  const onShow = vi.fn<(location: Location) => void>();
  render(
    <SelectionProvider>
      <ProjectsView scanId={scanId} onShow={onShow} />
    </SelectionProvider>,
  );
  return { onShow };
}

/** Renders the view of a report that was changed by hand. */
function showReport(change: (report: AnalysisReport) => void) {
  const report = analysisOf(entries, []);
  change(report);
  mockIPC(() => report);
  render(
    <SelectionProvider>
      <ProjectsView scanId={1} onShow={vi.fn()} />
    </SelectionProvider>,
  );
}

const table = () => screen.findByRole("table", { name: "Projects" });
const toggle = (name: string) => screen.getByRole("button", { name });
const open = async (name: string) => {
  await table();
  await userEvent.click(toggle(name));
};

const exact = (bytes: number): Reclaimable => ({ type: "exact", bytes });
const atLeast = (bytes: number): Reclaimable => ({ type: "atLeast", bytes });
const atMost = (bytes: number): Reclaimable => ({ type: "atMost", bytes });
const unknown: Reclaimable = { type: "unknown" };

describe("the summary", () => {
  const some = analysisOf(entries, []).analysis.findings;

  it.each<[string, Reclaimable, Reclaimable, string]>([
    [
      "both amounts",
      exact(9 * GIB),
      exact(12 * GIB),
      "9.0 GiB can be freed at low risk: it can be built or downloaded again. Another 3.0 GiB needs a look first.",
    ],
    [
      "nothing that needs a look",
      exact(GIB),
      exact(GIB),
      "1.0 GiB can be freed at low risk: it can be built or downloaded again.",
    ],
    [
      "nothing at low risk",
      exact(0),
      exact(GIB),
      "Nothing can be freed at low risk. 1.0 GiB can be freed after a look.",
    ],
    [
      "a lower limit of the total",
      exact(GIB),
      atLeast(3 * GIB),
      "1.0 GiB can be freed at low risk: it can be built or downloaded again. At least 2.0 GiB more needs a look first.",
    ],
    [
      "two lower limits",
      atLeast(GIB),
      atLeast(3 * GIB),
      "At least 1.0 GiB can be freed at low risk: it can be built or downloaded again. Together with what needs a look first, at least 3.0 GiB can be freed.",
    ],
    [
      "two upper limits",
      atMost(GIB),
      atMost(3 * GIB),
      "Up to 1.0 GiB can be freed at low risk: it can be built or downloaded again. Together with what needs a look first, up to 3.0 GiB can be freed.",
    ],
    [
      "an upper limit with nothing at low risk",
      exact(0),
      atMost(GIB),
      "Nothing can be freed at low risk. Up to 1.0 GiB can be freed after a look.",
    ],
    [
      "unknown amounts",
      unknown,
      unknown,
      "How much can be freed at low risk is unknown. How much more needs a look first is unknown.",
    ],
    [
      "lower limits of nothing",
      atLeast(0),
      atLeast(0),
      "How much can be freed at low risk is unknown. How much more needs a look first is unknown.",
    ],
    [
      "nothing at all",
      exact(0),
      exact(0),
      "Nothing that was recognised here is suggested for removal.",
    ],
  ])("handles %s", (_, lowRisk, reclaimable, sentences) => {
    const analysis: Analysis = {
      ...analysisOf(entries, []).analysis,
      findings: some,
      lowRisk,
      reclaimable,
    };
    expect(summarize(analysis)).toBe(sentences);
  });

  it("is shown with a note that nothing is removed unasked", async () => {
    await show();
    await table();
    expect(screen.getByRole("status")).toHaveTextContent("can be freed at low risk");
    expect(
      screen.getByText("Nothing is removed until you have seen a preview and agreed to it."),
    ).toBeInTheDocument();
  });
});

describe("projects", () => {
  it("says what happens while it waits", async () => {
    await show({ latencyMs: 20 });
    expect(screen.getByRole("status")).toHaveTextContent("Git is asked about every repository");
    await table();
  });

  it("shows what speaks against removing something without opening a row", async () => {
    await show({ settings: { exclude: [], keep: ["/data/cli-tool"] } });
    await table();
    const notes = (name: string) => screen.getByRole("list", { name: `Notes on ${name}` });
    expect(notes("ml-lab")).toHaveTextContent("3 uncommitted changes");
    expect(notes("old-shop")).toHaveTextContent("Possibly abandoned");
    expect(notes("game-engine")).toHaveTextContent("Uncommitted changes unknown");
    expect(notes("cli-tool")).toHaveTextContent("Kept");
    expect(screen.queryByRole("list", { name: "Notes on web-app" })).not.toBeInTheDocument();
  });

  it("opens and closes the details with the keyboard", async () => {
    const { onShow } = await show();
    await table();
    const button = toggle("web-app");
    expect(button).toHaveAttribute("aria-expanded", "false");
    button.focus();
    await userEvent.keyboard("{Enter}");
    expect(button).toHaveAttribute("aria-expanded", "true");

    const parts = screen.getByRole("list", { name: "Parts of the project" });
    for (const part of ["Source", "Git history", "Packages", "Build output"]) {
      expect(parts).toHaveTextContent(part);
    }
    expect(screen.getByText(/Git: no uncommitted changes/)).toBeInTheDocument();
    const found = screen.getByRole("list", { name: "Found in web-app" });
    const titles = within(found)
      .getAllByRole("heading")
      .map((title) => title.textContent);
    expect(titles).toContain("npm packages");
    expect(titles).not.toContain("Git history");
    expect(found).toHaveTextContent("Get it back with npm ci, which downloads from the network.");

    await userEvent.click(screen.getByRole("button", { name: "Show contents of web-app" }));
    expect(onShow).toHaveBeenCalledWith({
      directory: idOf(entries, "/data/web-app"),
      selected: null,
    });

    button.focus();
    await userEvent.keyboard(" ");
    expect(button).toHaveAttribute("aria-expanded", "false");
    expect(screen.queryByRole("list", { name: "Found in web-app" })).not.toBeInTheDocument();
  });

  it("says that Git can pack a history better, only where it can", async () => {
    await show();
    await open("old-shop");
    expect(screen.getByText(/can make its history smaller/)).toHaveTextContent(
      "git gc can make its history smaller.",
    );
    expect(screen.getByRole("list", { name: "Found in old-shop" })).not.toHaveTextContent(
      "Git history",
    );

    await userEvent.click(toggle("old-shop"));
    await open("web-app");
    expect(screen.queryByText(/can make its history smaller/)).not.toBeInTheDocument();
  });

  it("gives the reasons of a protected finding", async () => {
    await show();
    await open("ml-lab");
    const found = screen.getByRole("list", { name: "Found in ml-lab" });
    expect(found).toHaveTextContent("Protected");
    expect(within(found).getByRole("list", { name: "Reasons" })).toHaveTextContent(
      "The repository around it has 3 uncommitted changes.",
    );
  });

  it("keeps a project and allows suggestions again, with the focus staying", async () => {
    await show();
    await open("web-app");
    await userEvent.click(toggle("Never suggest anything in it"));
    const allow = await screen.findByRole("button", { name: "Allow suggestions again" });
    await waitFor(() => {
      expect(allow).toHaveAttribute("aria-disabled", "false");
    });
    expect(allow).toHaveFocus();
    expect(toggle("web-app")).toHaveAttribute("aria-expanded", "true");
    expect(screen.getByRole("list", { name: "Notes on web-app" })).toHaveTextContent("Kept");

    await userEvent.click(allow);
    const keep = await screen.findByRole("button", { name: "Never suggest anything in it" });
    await waitFor(() => {
      expect(keep).toHaveAttribute("aria-disabled", "false");
    });
    expect(keep).toHaveFocus();
  });

  it("names the kept folder around a project instead of offering a button", async () => {
    await show({ settings: { exclude: [], keep: ["/data"] } });
    await open("web-app");
    expect(screen.getByText(/because you chose to keep/)).toHaveTextContent("/data");
    expect(screen.queryByRole("button", { name: /suggest/i })).not.toBeInTheDocument();
  });

  it("says next to the button that keeping failed", async () => {
    await show({ failing: { keep_folder: { code: "invalid_entry", message: "disk full" } } });
    await open("web-app");
    await userEvent.click(toggle("Never suggest anything in it"));
    expect(await screen.findByRole("alert")).toHaveTextContent("The system reported: disk full");
  });
});

describe("the other lists", () => {
  it("lists caches and what is installed more than once", async () => {
    await show();
    await table();
    const shared = screen.getByRole("list", { name: "Caches and tools" });
    expect(shared).toHaveTextContent("pnpm store");
    expect(shared).toHaveTextContent("because other folders use the same files.");
    expect(shared).toHaveTextContent("Its tool can remove it with pnpm store prune");
    const rust = screen.getByRole("list", { name: "Versions of Rust" });
    expect(within(rust).getAllByRole("listitem")).toHaveLength(2);
    expect(rust).toHaveTextContent("/data/tools/rustup/toolchains/1.85.0-x86_64");
  });

  it("says when an amount is unknown or a lower limit", async () => {
    showReport(({ analysis }) => {
      const [first, second] = analysis.projects;
      if (first) first.reclaimable = unknown;
      if (second) Object.assign(second, { reclaimable: atLeast(GIB), complete: false });
      for (const finding of analysis.findings) finding.reclaimable = unknown;
    });
    const rows = within(await table()).getAllByRole("row");
    expect(rows[1]).toHaveTextContent("unknown");
    expect(rows[2]).toHaveTextContent("at least 1.0 GiB");
    expect(screen.getAllByText("How much removing it frees is unknown.")[0]).toBeInTheDocument();
  });

  it("says how many projects and findings are missing", async () => {
    showReport((report) => {
      report.projectCount += 3;
      report.findingCount += 1;
    });
    await table();
    expect(screen.getByText(/3 more projects are not listed\./)).toBeInTheDocument();
    expect(screen.getByText(/1 more finding is not listed\./)).toBeInTheDocument();
  });

  it("says when there is nothing", async () => {
    showReport((report) => {
      const findings: Finding[] = [];
      Object.assign(report.analysis, { projects: [], findings, versions: [] });
      Object.assign(report, { projectCount: 0, findingCount: 0 });
    });
    expect(
      await screen.findByText("Nothing that developer tools made was recognised here."),
    ).toBeInTheDocument();
    expect(screen.getByText("No folder with source code was found here.")).toBeInTheDocument();
    expect(screen.queryByRole("table")).not.toBeInTheDocument();
  });

  it("shows a failing analysis and tries again", async () => {
    let calls = 0;
    mockIPC(() => {
      calls += 1;
      if (calls === 1) {
        // eslint-disable-next-line @typescript-eslint/only-throw-error -- What Tauri rejects with.
        throw { code: "scan_failed", message: "out of memory" };
      }
      return analysisOf(entries, []);
    });
    render(
      <SelectionProvider>
        <ProjectsView scanId={1} onShow={vi.fn()} />
      </SelectionProvider>,
    );
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "The system reported: out of memory",
    );
    await userEvent.click(toggle("Try again"));
    await table();
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
  });
});
