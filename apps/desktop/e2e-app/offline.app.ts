import { readFileSync } from "node:fs";
import { createServer } from "node:http";
import { expect, test } from "./harness/fixtures";

/** The interfaces of the network namespace in which the tests and the program run. */
const interfaces = () =>
  readFileSync("/proc/self/net/dev", "utf8")
    .split("\n")
    .filter((line) => line.includes(":"))
    .map((line) => line.split(":")[0]?.trim());

test("the run has no network but the loopback", () => {
  const offline = process.env.RECLAIMFS_OFFLINE === "1";
  test.skip(!offline && interfaces().length > 1, "this computer has a network, see --no-network");
  expect(interfaces()).toEqual(["lo"]);
});

test("the page can reach nothing", async ({ world }) => {
  // A server that could be reached, so that a failed request is not owed to a missing network.
  const requests: string[] = [];
  const server = createServer((request, response) => {
    requests.push(request.url ?? "");
    response.writeHead(200, { "Access-Control-Allow-Origin": "*" }).end("reached");
  });
  server.on("upgrade", (request, socket) => {
    requests.push(request.url ?? "");
    socket.destroy();
  });
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
  const address = server.address();
  const port = typeof address === "object" && address ? String(address.port) : "";

  try {
    const app = await world.start();
    for (const host of [`127.0.0.1:${port}`, "example.invalid", "192.0.2.1"]) {
      const outcomes = await app.run(
        `const [host] = arguments;
         const tried = (start) => new Promise((resolve) => {
           setTimeout(() => resolve("blocked"), 5000);
           try {
             start(() => resolve("reached"), () => resolve("blocked"));
           } catch {
             resolve("blocked");
           }
         });
         const element = (tag, set) => tried((yes, no) => {
           const node = document.createElement(tag);
           node.onload = yes;
           node.onerror = no;
           set(node);
           document.head.append(node);
         });
         return Promise.all([
           tried((yes, no) => fetch("http://" + host + "/fetch").then(yes, no)),
           tried((yes, no) => {
             const request = new XMLHttpRequest();
             request.onload = yes;
             request.onerror = no;
             request.open("GET", "http://" + host + "/xhr");
             request.send();
           }),
           tried((yes, no) => {
             const socket = new WebSocket("ws://" + host + "/socket");
             socket.onopen = yes;
             socket.onerror = no;
           }),
           element("img", (node) => (node.src = "http://" + host + "/image")),
           element("script", (node) => (node.src = "http://" + host + "/script")),
           element("link", (node) => {
             node.rel = "stylesheet";
             node.href = "http://" + host + "/style";
           }),
         ]);`,
        host,
      );
      expect(outcomes, host).toEqual(Array.from({ length: 6 }, () => "blocked"));
    }
    expect(requests).toEqual([]);
    // The policy of the page reported them, which is what had to happen.
    expect((await app.errors()).join("\n")).toContain("connect-src");
    // Late reports of what was just blocked are not failures of the program.
    await app.quit();
  } finally {
    server.close();
  }
});
