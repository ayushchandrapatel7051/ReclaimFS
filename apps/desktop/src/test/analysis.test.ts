import { describe, expect, it } from "vitest";
import { analysisOf } from "./analysis";
import { inventedDisk, scanned } from "./disk";

const entries = scanned(inventedDisk(20));
const { analysis } = analysisOf(entries, ["/data/cli-tool"]);

describe("the analysis of the invented disk", () => {
  it("has every byte in one category", () => {
    const sum = analysis.categories.reduce(
      (total, { allocatedBytes }) => total + allocatedBytes,
      0,
    );
    expect(sum).toBe(entries[0]?.item.allocatedBytes);
    expect(analysis.categories.at(-1)?.category).toBe("other");
  });

  it("splits every project into parts that add up", () => {
    for (const project of analysis.projects) {
      const { sourceBytes, historyBytes, dependencyBytes, buildBytes } = project;
      expect(sourceBytes).toBeGreaterThan(0);
      expect(sourceBytes + historyBytes + dependencyBytes + buildBytes).toBe(
        project.allocatedBytes,
      );
    }
  });

  it("gives a reason for every risk that is not low", () => {
    for (const { risk, reasons } of analysis.findings) {
      expect(reasons.length > 0).toBe(risk !== "low");
    }
  });

  it("protects what is kept", () => {
    const kept = analysis.projects.find(({ name }) => name === "cli-tool");
    expect(kept?.keptBy).toBe("/data/cli-tool");
    expect(kept?.reclaimable).toEqual({ type: "exact", bytes: 0 });
  });
});
