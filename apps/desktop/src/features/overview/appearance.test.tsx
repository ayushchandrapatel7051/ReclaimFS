import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it, vi } from "vitest";
import { App } from "@/app";
import { applyAppearance, readAppearance } from "@/lib/appearance";
import { installBackend } from "@/test/backend";

const root = document.documentElement;

afterEach(() => {
  vi.restoreAllMocks();
  vi.resetModules();
  window.localStorage.clear();
  delete root.dataset.appearance;
});

function open() {
  installBackend();
  render(<App />);
  const group = screen.getByRole("group", { name: "Appearance" });
  return (name: string) => within(group).getByRole("radio", { name });
}

describe("appearance", () => {
  it("defaults to light, remembers explicit dark and system choices", async () => {
    const radio = open();
    expect(radio("Light")).toBeChecked();
    expect(readAppearance()).toBe("light");

    await userEvent.click(radio("Dark"));
    expect(radio("Dark")).toBeChecked();
    expect(root).toHaveAttribute("data-appearance", "dark");
    expect(readAppearance()).toBe("dark");

    await userEvent.click(radio("System"));
    expect(root).not.toHaveAttribute("data-appearance");
    expect(readAppearance()).toBe("system");
  });

  it("applies the stored choice before the app is drawn", async () => {
    window.localStorage.setItem("reclaimfs.appearance", "light");
    installBackend();
    document.body.innerHTML = '<div id="root"></div>';
    // The first render must already find the attribute.
    let atFirstRender: string | undefined;
    vi.doMock("@/app", () => ({
      App: () => {
        atFirstRender ??= root.dataset.appearance;
        return null;
      },
    }));
    await import("@/main");
    await vi.waitFor(() => {
      expect(atFirstRender).toBe("light");
    });
    vi.doUnmock("@/app");
    document.body.innerHTML = "";
  });

  it("ignores a stored value that means nothing", () => {
    window.localStorage.setItem("reclaimfs.appearance", "purple");
    applyAppearance(readAppearance());
    expect(root).toHaveAttribute("data-appearance", "light");
    expect(open()("Light")).toBeChecked();
  });

  it("works without storage", async () => {
    const unavailable = () => {
      throw new DOMException("denied", "SecurityError");
    };
    vi.spyOn(Storage.prototype, "getItem").mockImplementation(unavailable);
    vi.spyOn(Storage.prototype, "setItem").mockImplementation(unavailable);
    const radio = open();
    expect(radio("Light")).toBeChecked();
    await userEvent.click(radio("Dark"));
    expect(radio("Dark")).toBeChecked();
    expect(root).toHaveAttribute("data-appearance", "dark");
    await userEvent.click(screen.getByRole("button", { name: "Settings" }));
    expect(screen.getByRole("radio", { name: "Dark" })).toBeChecked();
  });
});
