// The few parts of the WebDriver protocol that the tests use. WebKitWebDriver is spoken to directly:
// `tauri-driver` does no more than start it with two variables set, and a client library would be
// many packages for a handful of requests.

/** The name under which the protocol passes a reference to an element. */
const ELEMENT = "element-6066-11e4-a52e-4f735466cecf";

export type Element = Record<typeof ELEMENT, string>;

export class WebDriverError extends Error {}

async function send(url: string, method: string, body?: unknown): Promise<unknown> {
  const response = await fetch(url, {
    method,
    // Newer versions of the driver refuse a body of any other type, also `text/plain`, the default.
    ...(body === undefined
      ? {}
      : { headers: { "Content-Type": "application/json" }, body: JSON.stringify(body) }),
    signal: AbortSignal.timeout(30_000),
  });
  const { value } = (await response.json()) as { value: unknown };
  if (!response.ok) {
    const { error, message } = value as { error: string; message: string };
    throw new WebDriverError(`${error}: ${message}`);
  }
  return value;
}

export async function isReady(server: string): Promise<boolean> {
  try {
    await send(`${server}/status`, "GET");
    return true;
  } catch {
    return false;
  }
}

/** Keys as the protocol writes them. */
export const KEYS = {
  Backspace: "\uE003",
  Tab: "\uE004",
  Enter: "\uE007",
  Escape: "\uE00C",
  Space: "\uE00D",
  End: "\uE010",
  Home: "\uE011",
  ArrowLeft: "\uE012",
  ArrowUp: "\uE013",
  ArrowRight: "\uE014",
  ArrowDown: "\uE015",
} as const;

export class Session {
  private readonly url: string;

  private constructor(url: string) {
    this.url = url;
  }

  /** Starts the program and takes control of its window. */
  static async start(server: string, binary: string): Promise<Session> {
    const value = (await send(`${server}/session`, "POST", {
      capabilities: { alwaysMatch: { "webkitgtk:browserOptions": { binary, args: [] } } },
    })) as { sessionId: string };
    return new Session(`${server}/session/${value.sessionId}`);
  }

  /** Runs `script` in the page as the body of a function. A promise that it returns is awaited. */
  async run(script: string, ...args: unknown[]): Promise<unknown> {
    return send(`${this.url}/execute/sync`, "POST", { script, args });
  }

  async click(element: Element): Promise<void> {
    await send(`${this.url}/element/${element[ELEMENT]}/click`, "POST", {});
  }

  async type(element: Element, text: string): Promise<void> {
    await send(`${this.url}/element/${element[ELEMENT]}/value`, "POST", { text });
  }

  /** Send a real wheel action over the element without clicking or focusing it. */
  async wheel(element: Element, deltaY: number): Promise<void> {
    await send(`${this.url}/actions`, "POST", {
      actions: [
        {
          type: "wheel",
          id: "wheel",
          actions: [
            { type: "scroll", origin: element, x: 0, y: 0, deltaX: 0, deltaY, duration: 0 },
          ],
        },
      ],
    });
  }

  /** Presses and releases a key, wherever the focus is. */
  async press(key: keyof typeof KEYS): Promise<void> {
    const value = KEYS[key];
    await send(`${this.url}/actions`, "POST", {
      actions: [
        {
          type: "key",
          id: "keyboard",
          actions: [
            { type: "keyDown", value },
            { type: "keyUp", value },
          ],
        },
      ],
    });
  }

  async screenshot(): Promise<Buffer> {
    return Buffer.from((await send(`${this.url}/screenshot`, "GET")) as string, "base64");
  }

  async source(): Promise<string> {
    return (await send(`${this.url}/source`, "GET")) as string;
  }

  /** Ends the session, and the program if it is still there. */
  async end(): Promise<void> {
    await send(this.url, "DELETE");
  }
}
