import { mockIPC } from "@tauri-apps/api/mocks";
import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";
import { App } from "@/app";
import { installBackend, type BackendOptions } from "@/test/backend";

const button = (name: string) => screen.getByRole("button", { name });
const excluded = () => screen.getByRole("list", { name: "Left out of scans" });
const field = () => screen.getByRole("textbox", { name: "Leave out by name" });

async function open(options?: BackendOptions) {
  installBackend(options);
  render(<App />);
  await userEvent.click(button("Settings"));
}

async function loaded(options?: BackendOptions) {
  await open(options);
  await screen.findByRole("region", { name: "Left out of scans" });
}

describe("settings", () => {
  it("is a page of its own, with the focus on its heading and back on the button", async () => {
    await loaded();
    expect(screen.getByRole("heading", { level: 1, name: "Settings" })).toHaveFocus();
    expect(excluded()).toHaveTextContent("/data/backups/old");
    expect(excluded()).toHaveTextContent("*.isoEvery file or folder with this name");
    expect(screen.getByRole("main")).toHaveTextContent("/home/user/.config/reclaimfs/config.toml");
    expect(screen.getByRole("main")).toHaveTextContent("choose it in the Projects tab");

    await userEvent.click(button("Back to overview"));
    expect(button("Settings")).toHaveFocus();
  });

  it("removes entries, announces it and keeps the focus nearby", async () => {
    await loaded({ settings: { exclude: ["/data/a", "/data/b"], keep: ["/data/web-app"] } });
    await userEvent.click(button("Remove /data/a"));
    expect(screen.getByRole("status")).toHaveTextContent("/data/a is no longer left out.");
    expect(button("Remove /data/b")).toHaveFocus();

    await userEvent.click(button("Remove /data/b"));
    expect(screen.getByRole("main")).toHaveTextContent("Nothing is left out.");
    expect(button("Add a folder…")).toHaveFocus();

    await userEvent.click(button("Remove /data/web-app"));
    expect(screen.getByRole("status")).toHaveTextContent("/data/web-app is no longer kept.");
    expect(screen.getByRole("heading", { name: "Kept folders" })).toHaveFocus();
  });

  it("adds a folder and a name", async () => {
    await loaded();
    await userEvent.click(button("Add a folder…"));
    expect(await within(excluded()).findByText("/data/photos")).toBeInTheDocument();

    await userEvent.type(field(), "node_modules{Enter}");
    expect(within(excluded()).getByText("node_modules")).toBeInTheDocument();
    expect(field()).toHaveValue("");
  });

  it("changes nothing when the dialog is closed", async () => {
    await loaded({ excludedFolder: null });
    await userEvent.click(button("Add a folder…"));
    expect(within(excluded()).getAllByRole("listitem")).toHaveLength(2);
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
    expect(button("Add a folder…")).toHaveFocus();
  });

  it("says at the field why a name cannot be left out", async () => {
    await loaded();
    await userEvent.type(field(), "a/b{Enter}");
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "This name cannot be left out of scans: a name cannot contain a slash.",
    );
    expect(field()).toBeInvalid();
    expect(field()).toHaveValue("a/b");
    expect(field()).toHaveFocus();

    await userEvent.type(field(), "c");
    expect(field()).toBeValid();
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
  });

  it("says that a change was not saved", async () => {
    const message = "the disk is full";
    await loaded({ failing: { stop_excluding: { code: "settings_not_saved", message } } });
    await userEvent.click(button("Remove *.iso"));
    expect(await screen.findByRole("alert")).toHaveTextContent(message);
    expect(within(excluded()).getAllByRole("listitem")).toHaveLength(2);
  });

  const message = "/home/user/.config/reclaimfs/config.toml, line 3: expected a string";
  const unreadable = { code: "settings_unreadable", message } as const;

  it("offers no changes while the file is not valid", async () => {
    await open({ failing: { get_settings: unreadable } });
    expect(await screen.findByRole("alert")).toHaveTextContent(message);
    expect(
      within(screen.getByRole("main"))
        .getAllByRole("button")
        .map((found) => found.textContent),
    ).toEqual(["Back to overview", "Try again"]);
    expect(screen.queryByRole("textbox")).not.toBeInTheDocument();

    mockIPC(() => ({
      file: "/home/user/config.toml",
      exclude: [],
      keep: [],
      portableFolder: null,
    }));
    await userEvent.click(button("Try again"));
    expect(await screen.findByText("Nothing is left out.")).toBeInTheDocument();
  });

  it("names no file when there is no home directory", async () => {
    installBackend();
    render(<App />);
    await screen.findByRole("list", { name: "Volumes" });
    mockIPC(() => ({ file: "", exclude: [], keep: [], portableFolder: null }));
    await userEvent.click(button("Settings"));
    await screen.findByText("Nothing is left out.");
    expect(screen.queryByText(/These settings are in/)).not.toBeInTheDocument();
  });

  it("says that the app is portable and where its data is", async () => {
    installBackend();
    render(<App />);
    await screen.findByRole("list", { name: "Volumes" });
    mockIPC(() => ({
      file: "/data/reclaimfs-data/config.toml",
      portableFolder: "/data/reclaimfs-data",
      exclude: [],
      keep: [],
    }));
    await userEvent.click(button("Settings"));
    expect(await screen.findByText(/is portable here/)).toHaveTextContent(
      "are in /data/reclaimfs-data, next to the program",
    );
  });

  it("stops offering changes when one finds the file invalid", async () => {
    await loaded({ failing: { stop_excluding: unreadable } });
    await userEvent.click(button("Remove *.iso"));
    expect(await screen.findByRole("alert")).toHaveTextContent("line 3");
    expect(screen.queryByRole("textbox")).not.toBeInTheDocument();
  });

  const remember = () =>
    screen.getByRole("checkbox", { name: "Remember scans to see later what has grown" });

  it("says what is stored and saves the choice, keeping the focus", async () => {
    await loaded();
    expect(remember()).toBeChecked();
    expect(remember()).toHaveAccessibleDescription(/folders from 1 MiB and files from 16 MiB/);
    expect(remember()).toHaveAccessibleDescription(/Turning this off keeps what is already there/);

    await userEvent.click(remember());
    expect(remember()).not.toBeChecked();
    expect(remember()).toHaveFocus();
    expect(screen.getByRole("status")).toHaveTextContent("Scans are no longer remembered.");

    await userEvent.keyboard(" ");
    expect(remember()).toBeChecked();
    expect(screen.getByRole("status")).toHaveTextContent("Scans are remembered.");
  });

  it("shows that scans are not remembered", async () => {
    await loaded({ settings: { exclude: [], keep: [], snapshots: false } });
    expect(remember()).not.toBeChecked();
  });

  it("keeps showing what is saved when the choice could not be saved", async () => {
    const message = "the disk is full";
    await loaded({ failing: { save_snapshots: { code: "settings_not_saved", message } } });
    await userEvent.click(remember());
    expect(await screen.findByRole("alert")).toHaveTextContent(message);
    expect(remember()).toBeChecked();
  });
});
