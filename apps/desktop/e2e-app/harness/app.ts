// The running program: its screen, its bus, its driver, and what a person can find on its page.
import { closeSync, openSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { ChildProcess } from "node:child_process";
import { expect } from "@playwright/test";
import { firstLine, freePort, kill, start } from "./processes";
import { isReady, Session, type Element, type KEYS } from "./webdriver";

/** How a person would name a part of the page. */
export type Role =
  | "alert"
  | "button"
  | "checkbox"
  | "dialog"
  | "grid"
  | "heading"
  | "list"
  | "listbox"
  | "panel"
  | "radio"
  | "row"
  | "switch"
  | "tab"
  | "table"
  | "textbox";

const SELECTORS: Record<Role, string> = {
  alert: "[role=alert]",
  button: "button, summary",
  checkbox: "[role=checkbox], input[type=checkbox]",
  dialog: "[role=dialog]",
  grid: "[role=grid]",
  heading: "h1, h2, h3",
  list: "ul, ol",
  listbox: "[role=listbox]",
  panel: "[role=tabpanel]",
  radio: "label:has(input[type=radio])",
  row: "tr, [role=row]",
  switch: "[role=switch]",
  tab: "[role=tab]",
  table: "table",
  textbox: "input:not([type]), input[type=text]",
};

/** Looks in the page for the elements of a role whose name matches. */
const FIND = `
  const [selector, name] = arguments;
  const wanted = name && new RegExp(name[0], name[1]);
  const nameOf = (element) => {
    const by = element.getAttribute("aria-labelledby");
    const text = element.getAttribute("aria-label")
      ?? (by ? by.split(" ").map((id) => document.getElementById(id)?.textContent ?? "").join(" ") : null)
      ?? (element.labels?.length ? element.labels[0].textContent : null)
      ?? element.textContent;
    return text.replace(/\\s+/g, " ").trim();
  };
  return [...document.querySelectorAll(selector)].filter((element) =>
    element.checkVisibility({ visibilityProperty: true }) && (!wanted || wanted.test(nameOf(element))));
`;

/** Collects what would be an error in the console. The driver cannot read the console itself. */
const WATCH = `
  if (window.__errors) return;
  const errors = (window.__errors = []);
  const say = console.error.bind(console);
  console.error = (...args) => { errors.push("console: " + args.join(" ")); say(...args); };
  addEventListener("error", (event) => {
    errors.push("error: " + (event.message ?? "could not load " + (event.target.src ?? event.target.href)));
  }, true);
  addEventListener("unhandledrejection", (event) => errors.push("rejection: " + event.reason));
  addEventListener("securitypolicyviolation", (event) =>
    errors.push("policy: " + event.violatedDirective + " " + event.blockedURI));
`;

export interface Folders {
  /** The work folder of the test. */
  work: string;
  /** What every program of the test gets as its environment. */
  env: NodeJS.ProcessEnv;
}

/** Stops the programs, the last started first. */
function stop(programs: ChildProcess[]): void {
  for (const program of programs.splice(0).reverse()) {
    // The screen is asked, so that it removes its lock file and its socket.
    kill(program, program.spawnfile === "Xvfb" ? "SIGTERM" : "SIGKILL");
  }
}

let started = 0;

export class App {
  private readonly session: Session;
  private readonly programs: ChildProcess[];
  readonly log: string;

  private constructor(session: Session, programs: ChildProcess[], log: string) {
    this.session = session;
    this.programs = programs;
    this.log = log;
  }

  /** Starts the program on a screen and a bus of its own and waits for its first page. */
  static async start(folders: Folders, extra: NodeJS.ProcessEnv = {}): Promise<App> {
    const { work } = folders;
    const run = ++started;
    const log = join(work, `app-${String(run)}.log`);
    const output = openSync(log, "a");
    const programs: ChildProcess[] = [];
    try {
      const screen = start(
        "Xvfb",
        ["-displayfd", "3", "-screen", "0", "1280x900x24", "-nolisten", "tcp"],
        // Without the home folder of the test, so that what is left over there does not include it.
        { PATH: folders.env.PATH },
        ["ignore", output, output, "pipe"],
      );
      programs.push(screen);
      const display = `:${await firstLine(screen, 3)}`;

      // A bus that starts no services: no portal, keyring or file system service of the desktop.
      const config = join(work, "bus.conf");
      writeFileSync(
        config,
        `<busconfig><type>session</type><auth>EXTERNAL</auth>
         <listen>unix:abstract=/reclaimfs-test-${String(process.pid)}-${String(run)}</listen>
         <policy context="default"><allow own="*"/><allow send_destination="*"/>
         <allow eavesdrop="true"/></policy></busconfig>`,
      );
      const bus = start(
        "dbus-daemon",
        [`--config-file=${config}`, "--nofork", "--print-address=1"],
        folders.env,
        ["ignore", "pipe", output],
      );
      programs.push(bus);
      const address = await firstLine(bus, 1);

      const port = await freePort();
      const server = `http://127.0.0.1:${String(port)}`;
      const driver = start(
        process.env.RECLAIMFS_WEBDRIVER ?? "",
        [`--port=${String(port)}`],
        {
          ...folders.env,
          DISPLAY: display,
          DBUS_SESSION_BUS_ADDRESS: address,
          // What lets the driver take control of the web view of a Tauri program.
          TAURI_AUTOMATION: "true",
          TAURI_WEBVIEW_AUTOMATION: "true",
          ...extra,
        },
        ["ignore", output, output],
      );
      programs.push(driver);
      await expect.poll(() => isReady(server), { message: "the driver answers" }).toBe(true);

      const session = await Session.start(server, process.env.RECLAIMFS_APP ?? "");
      const app = new App(session, programs, log);
      await app.sees("heading", /volume/);
      await session.run(WATCH);
      return app;
    } catch (error) {
      stop(programs);
      throw error;
    } finally {
      closeSync(output);
    }
  }

  private async all(role: Role, name?: string | RegExp): Promise<Element[]> {
    const exactly = (text: string) => `^${text.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")}$`;
    const pattern =
      typeof name === "string" ? [exactly(name), ""] : name && [name.source, name.flags];
    return (await this.session.run(FIND, SELECTORS[role], pattern ?? null)) as Element[];
  }

  /** The one element of this role and name, once it is there. */
  private async one(role: Role, name?: string | RegExp): Promise<Element> {
    let found: Element[] = [];
    await expect
      .poll(async () => (found = await this.all(role, name)).length, {
        message: `one ${role} named ${String(name)}`,
      })
      .toBe(1);
    const [element] = found as [Element];
    return element;
  }

  async sees(role: Role, name?: string | RegExp): Promise<void> {
    await this.one(role, name);
  }

  async count(role: Role, name?: string | RegExp): Promise<number> {
    return (await this.all(role, name)).length;
  }

  async click(role: Role, name?: string | RegExp): Promise<void> {
    // Tried again while something still lies over it, such as a dialog that is closing.
    await expect(async () => {
      const element = await this.one(role, name);
      // The driver does not scroll every part of a page that scrolls on its own.
      await this.session.run("arguments[0].scrollIntoView({ block: 'nearest' })", element);
      await this.session.click(element);
    }).toPass();
  }

  async type(role: Role, name: string | RegExp, text: string): Promise<void> {
    await this.session.type(await this.one(role, name), text);
  }

  async wheel(role: Role, name: string | RegExp, deltaY: number): Promise<void> {
    await this.session.wheel(await this.one(role, name), deltaY);
  }

  async focus(role: Role, name?: string | RegExp): Promise<void> {
    await this.session.run("arguments[0].focus()", await this.one(role, name));
  }

  async press(...keys: (keyof typeof KEYS)[]): Promise<void> {
    for (const key of keys) await this.session.press(key);
  }

  /** The text of the element as it reads on the screen. */
  async text(role: Role, name?: string | RegExp): Promise<string> {
    return (await this.session.run(
      "return arguments[0].innerText",
      await this.one(role, name),
    )) as string;
  }

  async attribute(role: Role, name: string | RegExp, attribute: string): Promise<string | null> {
    const element = await this.one(role, name);
    return (await this.session.run(
      "return arguments[0].getAttribute(arguments[1])",
      element,
      attribute,
    )) as string | null;
  }

  async waitForText(role: Role, name: string | RegExp | undefined, text: string | RegExp) {
    await expect.poll(() => this.text(role, name)).toMatch(text);
  }

  async run(script: string, ...args: unknown[]): Promise<unknown> {
    return this.session.run(script, ...args);
  }

  /** What went to the console as an error since the first page. Reading empties it. */
  async errors(): Promise<string[]> {
    return (await this.session.run("return window.__errors.splice(0)")) as string[];
  }

  /** Keeps what helps to understand a failure. */
  async keep(folder: string, name: string): Promise<void> {
    writeFileSync(join(folder, `${name}.png`), await this.session.screenshot());
    writeFileSync(join(folder, `${name}.html`), await this.session.source());
  }

  /** Ends the program however its driver does that, and everything around it. */
  async quit(): Promise<void> {
    try {
      await this.session.end();
    } finally {
      this.kill();
    }
  }

  /** Ends everything at once, as a crash or a power cut would. */
  kill(): void {
    stop(this.programs);
  }

  get running(): boolean {
    return this.programs.length > 0;
  }
}
