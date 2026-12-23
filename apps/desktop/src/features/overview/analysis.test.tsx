import { mockIPC } from "@tauri-apps/api/mocks";
import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { App } from "@/app";
import type { AnalysisReport, CategoryTotal, Finding } from "@/bindings";
import { installBackend, type BackendOptions } from "@/test/backend";
import { Categories } from "./categories";
import { Suggestions } from "./suggestions";

const GIB = 1024 ** 3;

/** Scans the invented disk and comes back to the overview. */
async function overview(options?: BackendOptions) {
  installBackend(options);
  render(<App />);
  await userEvent.click(screen.getByRole("button", { name: "Scan a folder" }));
  await userEvent.click(await screen.findByRole("button", { name: "Back to overview" }));
}

const items = (list: HTMLElement) => within(list).getAllByRole("listitem");

describe("the analysis on the overview", () => {
  it("shows what the space is used for and what can be freed", async () => {
    await overview();
    const used = await screen.findByRole("list", { name: "What the space is used for" });
    const names = items(used).map((item) => item.querySelector("span")?.textContent);
    expect(names).toContain("Development");
    expect(names.at(-1)).toBe("Other");

    const suggestions = items(screen.getByRole("list", { name: "Largest suggestions" }));
    expect(suggestions).toHaveLength(5);
    for (const item of suggestions) expect(item).not.toHaveTextContent("Protected");
    expect(screen.getByRole("region", { name: "What can be freed" })).toHaveTextContent(
      "Nothing is removed until you have seen a preview and agreed to it.",
    );
  });

  it("opens the result on the projects", async () => {
    await overview();
    await userEvent.click(await screen.findByRole("button", { name: "Show all projects" }));
    expect(screen.getByRole("tab", { name: "Projects" })).toHaveAttribute("aria-selected", "true");
  });

  it("says that it is being worked out, with the rest already there", async () => {
    await overview({ latencyMs: 50 });
    expect(screen.getByRole("button", { name: "Open result" })).toBeInTheDocument();
    expect(screen.getByText(/^Working out what the space is used for/)).toBeInTheDocument();
    expect(await screen.findByRole("list", { name: "Largest suggestions" })).toBeInTheDocument();
    expect(screen.queryByText(/^Working out/)).not.toBeInTheDocument();
  });

  it("keeps the rest usable when it fails, and tries again", async () => {
    await overview({ failing: { get_analysis: { code: "scan_failed", message: "no memory" } } });
    expect(await screen.findByRole("alert")).toHaveTextContent("no memory");
    expect(screen.getByRole("button", { name: "Open result" })).toBeInTheDocument();
    expect(screen.getByRole("list", { name: "Largest items in the folder" })).toBeInTheDocument();

    const answer: AnalysisReport = {
      analysis: {
        projects: [],
        findings: [],
        categories: [],
        versions: [],
        lowRisk: { type: "exact", bytes: 0 },
        reclaimable: { type: "exact", bytes: 0 },
      },
      projectCount: 0,
      findingCount: 0,
    };
    mockIPC(() => answer);
    await userEvent.click(screen.getByRole("button", { name: "Try again" }));
    expect(await screen.findByText(/found nothing that it would suggest/)).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Show all projects" })).not.toBeInTheDocument();
  });
});

function category(over: Partial<CategoryTotal>): CategoryTotal {
  return {
    category: "other",
    allocatedBytes: 4 * GIB,
    complete: true,
    reclaimable: { type: "unknown" },
    ...over,
  };
}

describe("categories", () => {
  it("gives sizes, shares and amounts in words, and never 0 for an unknown one", () => {
    render(
      <Categories
        categories={[
          category({
            category: "aiModels",
            allocatedBytes: 6 * GIB,
            complete: false,
            reclaimable: { type: "atLeast", bytes: 3 * GIB },
          }),
          category({ category: "caches", reclaimable: { type: "exact", bytes: 0 } }),
          category({ category: "media", allocatedBytes: 2 * GIB }),
          category({ reclaimable: { type: "atLeast", bytes: 0 } }),
        ]}
      />,
    );
    const [models, caches, media, other] = items(screen.getByRole("list"));
    expect(models).toHaveTextContent("AI models at least 6.0 GiB");
    expect(models).toHaveTextContent("38% of the total");
    expect(models).toHaveTextContent("At least 3.0 GiB can be freed");
    // The bars share one scale: the largest fills it.
    expect(models?.querySelector("[aria-hidden]")).toHaveStyle({ width: "100%" });
    expect(models?.querySelector('[data-part="freeable"]')).toHaveStyle({ flexGrow: "0.5" });
    expect(caches).toHaveTextContent("Nothing suggested for removal");
    for (const unknown of [media, other]) {
      expect(unknown).toHaveTextContent("Freeable amount unknown");
      expect(unknown).not.toHaveTextContent("0 B");
      expect(unknown?.querySelector('[data-part="freeable"]')).toBeNull();
    }
  });
});

function finding(id: number, over: Partial<Finding>): Finding {
  return {
    id,
    path: `/data/tools/item-${String(id)}`,
    detector: "cargo-registry",
    title: `Item ${String(id)}`,
    group: "cache",
    ecosystem: "rust",
    project: null,
    allocatedBytes: GIB,
    complete: true,
    modified: 0,
    reclaimable: { type: "exact", bytes: GIB },
    confidence: "confirmed",
    risk: "low",
    reasons: [],
    evidence: [],
    issues: [],
    restoration: { command: null, downloads: true },
    cleanup: null,
    ...over,
  };
}

describe("suggestions", () => {
  it("calls a lower limit of nothing unknown", () => {
    const nothing = { type: "atLeast", bytes: 0 } as const;
    const report: AnalysisReport = {
      analysis: {
        projects: [],
        findings: [finding(1, { reclaimable: nothing })],
        categories: [],
        versions: [],
        lowRisk: nothing,
        reclaimable: nothing,
      },
      projectCount: 0,
      findingCount: 1,
    };
    render(<Suggestions report={report} onShowProjects={vi.fn()} />);
    expect(screen.getByRole("region")).toHaveTextContent("Unknown at low risk");
    expect(screen.getByRole("region")).toHaveTextContent("With what needs a look first: unknown.");
    expect(screen.getByRole("listitem")).toHaveTextContent("Item 1 unknown");
    expect(screen.getByRole("region")).not.toHaveTextContent("0 B");
  });

  it("leaves out what is protected or frees nothing, and does not call unknown 0", () => {
    const report: AnalysisReport = {
      analysis: {
        projects: [],
        findings: [
          finding(1, { risk: "protected", title: "Kept" }),
          finding(2, { reclaimable: { type: "exact", bytes: 0 }, title: "Empty" }),
          finding(3, { reclaimable: { type: "unknown" }, risk: "review" }),
          finding(4, {}),
        ],
        categories: [],
        versions: [],
        lowRisk: { type: "unknown" },
        reclaimable: { type: "atLeast", bytes: GIB },
      },
      projectCount: 0,
      findingCount: 4,
    };
    const onShowProjects = vi.fn<() => void>();
    render(<Suggestions report={report} onShowProjects={onShowProjects} />);
    const [first, second, ...rest] = items(screen.getByRole("list"));
    expect(rest).toHaveLength(0);
    expect(first).toHaveTextContent("Item 4 1.0 GiB");
    expect(first).toHaveTextContent("/data/tools/item-4");
    expect(first).toHaveTextContent("Low risk");
    expect(second).toHaveTextContent("Item 3 unknown");
    expect(second).toHaveTextContent("Needs a look");
    expect(screen.getByRole("region")).toHaveTextContent("Unknown at low risk");
    expect(screen.getByRole("region")).toHaveTextContent("at least 1.0 GiB.");
  });
});
