import { render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import type { ScanReport } from "@/bindings";
import { AboutScan } from "./about-scan";

const GIB = 1024 ** 3;

function about(over: Partial<ScanReport> = {}) {
  const report: ScanReport = {
    root: "/data",
    allocatedBytes: 4 * GIB,
    apparentBytes: 3 * GIB,
    fileCount: 10,
    directoryCount: 2,
    complete: true,
    unreadableCount: 0,
    unreadable: [],
    volume: null,
    excludedCount: 0,
    vanishedCount: 0,
    largest: [],
    elapsedMs: 4200,
    ...over,
  };
  const scan = {
    scanId: 1,
    root: { id: 1, path: "/data" },
    report,
    finishedAt: new Date(2026, 11, 22, 14, 5),
  };
  const { container } = render(<AboutScan scan={scan} />);
  return container;
}

const heading = (name: string) => screen.queryByRole("heading", { name });

describe("about a scan", () => {
  it("says when it ran, how long, and what the sizes mean", () => {
    const text = about();
    expect(text).toHaveTextContent("Finished22 Dec 2026, 14:05");
    expect(text).toHaveTextContent("Took4.2 seconds");
    expect(text).toHaveTextContent("Space used on disk4.0 GiB");
    expect(text).toHaveTextContent("Length of all files added up3.0 GiB");
    expect(text).not.toHaveTextContent("disappeared");
    expect(heading("Compared with the volume")).not.toBeInTheDocument();
    expect(heading("Folders that could not be read")).not.toBeInTheDocument();
  });

  it("lists what could not be read and gives lower limits", () => {
    const text = about({
      complete: false,
      unreadableCount: 1234,
      unreadable: Array.from({ length: 100 }, (_, index) => ({
        path: `/data/private-${String(index)}`,
        reason: "Permission denied (os error 13)",
      })),
      vanishedCount: 2,
    });
    expect(text).toHaveTextContent("Space used on diskat least 4.0 GiB");
    expect(text).toHaveTextContent("added upat least 3.0 GiB");
    expect(screen.getByRole("list", { name: "Unreadable folders" }).children).toHaveLength(100);
    expect(text).toHaveTextContent("And 1,134 more.");
    expect(text).toHaveTextContent("2 items disappeared while the scan ran.");
  });

  it("separates what is known from what is possible about space that was not found", () => {
    const text = about({
      complete: false,
      unreadableCount: 1,
      volume: { usedBytes: 9 * GIB, missingBytes: 5 * GIB },
    });
    expect(text).toHaveTextContent("The volume has 9.0 GiB in use.");
    expect(text).toHaveTextContent("The scan did not find 5.0 GiB of it.");
    expect(text).toHaveTextContent("What is known1 folder could not be read.");
    expect(text).toHaveTextContent("Other possible reasonsReclaimFS has not checked these.");
    expect(text).toHaveTextContent("still has open");
    expect(text).toHaveTextContent("Snapshots");
    expect(text).toHaveTextContent("another disk is now mounted");
  });

  it("does not blame folders that could not be read if there are none", () => {
    const text = about({ volume: { usedBytes: 9 * GIB, missingBytes: 5 * GIB } });
    expect(text).toHaveTextContent("Every folder could be read.");
  });

  it("explains finding more than is in use", () => {
    const text = about({ volume: { usedBytes: GIB, missingBytes: null } });
    expect(text).toHaveTextContent("copies of a file share their space");
    expect(text).not.toHaveTextContent("possible reasons");
  });

  it("says when everything was found", () => {
    const text = about({ volume: { usedBytes: 4 * GIB, missingBytes: 0 } });
    expect(text).toHaveTextContent("The scan found all of it.");
  });

  it("says what the settings left out, and that its size is not known", () => {
    const text = about({ excludedCount: 3, volume: { usedBytes: 9 * GIB, missingBytes: 5 * GIB } });
    expect(text).toHaveTextContent(
      "3 files and folders were left out because of the settings. Their size is not known.",
    );
    expect(text).toHaveTextContent("Every folder that was scanned could be read.");
    expect(text).toHaveTextContent("it can be part of this space");
  });
});
