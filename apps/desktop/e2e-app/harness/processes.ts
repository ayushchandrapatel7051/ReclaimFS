// Programs that a test starts, each with its children in a group of its own, so that all of them
// can be stopped and nothing else.
import { spawn, type ChildProcess, type StdioOptions } from "node:child_process";
import { readdirSync, readFileSync } from "node:fs";
import { createServer } from "node:net";

export function start(
  program: string,
  args: string[],
  env: NodeJS.ProcessEnv,
  stdio: StdioOptions,
): ChildProcess {
  const child = spawn(program, args, { env, stdio, detached: true });
  // Without this, a program that cannot be started ends the whole run instead of one test.
  child.on("error", (error) => {
    console.error(`${program}: ${error.message}`);
  });
  return child;
}

export function kill(child: ChildProcess, signal: NodeJS.Signals = "SIGKILL"): void {
  if (child.pid === undefined) return;
  try {
    process.kill(-child.pid, signal);
  } catch {
    // The group has ended already.
  }
}

/** Stops what left its group, found by its home folder, which only programs of one test have. */
export function killEverythingWithHome(home: string): void {
  const marker = `HOME=${home}`;
  for (const name of readdirSync("/proc")) {
    if (!/^\d+$/.test(name)) continue;
    try {
      if (readFileSync(`/proc/${name}/environ`, "utf8").split("\0").includes(marker)) {
        process.kill(Number(name), "SIGKILL");
      }
    } catch {
      // Of another user, or ended in between.
    }
  }
}

/** The first line that a program writes to the given stream. */
export function firstLine(child: ChildProcess, stream: number): Promise<string> {
  return new Promise((resolve, reject) => {
    let text = "";
    child.stdio[stream]?.on("data", (data: Buffer) => {
      text += data.toString();
      if (text.includes("\n")) resolve(text.slice(0, text.indexOf("\n")));
    });
    child.on("exit", () => {
      reject(new Error(`${child.spawnfile} ended before it was ready`));
    });
  });
}

export function freePort(): Promise<number> {
  return new Promise((resolve, reject) => {
    const server = createServer();
    server.on("error", reject);
    server.listen(0, "127.0.0.1", () => {
      const address = server.address();
      server.close(() => {
        if (typeof address === "object" && address) resolve(address.port);
        else reject(new Error("no port is free"));
      });
    });
  });
}
