import { spawn } from "node:child_process";
import { createInterface } from "node:readline";

import { resolveBinary } from "./binary.js";
import { RealinError } from "./errors.js";
import type { InputMode } from "./types.js";

/** A proxy in front of a Chrome you started with `--remote-debugging-port`. */
export interface ProxyOptions {
  /** Chrome's remote debugging address, such as `127.0.0.1:9222`. */
  readonly upstream: string;
  /** Route for mouse and key events (default `x11`). */
  readonly input?: InputMode;
  /** The X display Chrome runs on, such as `:3`; required for `x11`. */
  readonly display?: string;
  /** The D-Bus address of the session bus a KWin compositor runs on; required for `wayland`. */
  readonly eisBus?: string;
  /** Loopback address to listen on (default `127.0.0.1:0`, any free port). */
  readonly listen?: string;
  /** Append one JSON line per CDP input event to this file. */
  readonly eventLog?: string;
  /** Append what pages post to the event sink path (`/__realin/log`) to this file. */
  readonly pageEvents?: string;
  /** How long to wait for the proxy to start, in milliseconds (default 10000). */
  readonly startTimeoutMs?: number;
  readonly env?: NodeJS.ProcessEnv;
}

export interface ProxyHandle {
  /** The URL to give a CDP client, such as `bombadil --remote-debugger`. */
  readonly url: string;
  readonly input: InputMode;
  /** Stop the proxy and wait for it to exit. */
  close(): Promise<void>;
}

/** The `realin proxy` arguments for `options`. */
export function buildProxyArguments(options: ProxyOptions): string[] {
  const args = ["proxy", "--upstream", options.upstream, "--input", options.input ?? "x11"];
  if (options.display !== undefined) args.push("--display", options.display);
  if (options.eisBus !== undefined) args.push("--eis-bus", options.eisBus);
  if (options.listen !== undefined) args.push("--listen", options.listen);
  if (options.eventLog !== undefined) args.push("--event-log", options.eventLog);
  if (options.pageEvents !== undefined) args.push("--page-events", options.pageEvents);
  return args;
}

function listeningUrl(line: string): string | undefined {
  try {
    const value: unknown = JSON.parse(line);
    if (typeof value !== "object" || value === null) return undefined;
    const record = value as Record<string, unknown>;
    return record.event === "listening" && typeof record.url === "string" ? record.url : undefined;
  } catch {
    return undefined;
  }
}

/**
 * Start the proxy and resolve once it listens. Point a CDP client at `handle.url`, and its
 * mouse and key events reach Chrome through the X server (`x11`), through a KWin compositor's
 * EIS interface (`wayland`) or unchanged (`cdp`).
 */
export async function startProxy(options: ProxyOptions): Promise<ProxyHandle> {
  const child = spawn(resolveBinary(options.env), buildProxyArguments(options), {
    stdio: ["ignore", "pipe", "pipe"],
    env: options.env ?? process.env,
  });
  let stderr = "";
  child.stderr.setEncoding("utf8");
  child.stderr.on("data", (chunk: string) => {
    stderr = (stderr + chunk).slice(-16_384);
  });
  const exited = new Promise<void>((resolve) => child.once("close", () => { resolve(); }));
  const url = await new Promise<string>((resolve, reject) => {
    const timer = setTimeout(() => {
      child.kill("SIGTERM");
      reject(new RealinError("realin proxy did not start in time", null, stderr));
    }, options.startTimeoutMs ?? 10_000);
    createInterface({ input: child.stdout }).on("line", (line) => {
      const found = listeningUrl(line);
      if (found === undefined) {
        return;
      }

      clearTimeout(timer);
      resolve(found);
    });
    child.once("error", (error) => {
      clearTimeout(timer);
      reject(new RealinError(`cannot run realin: ${error.message}`, null, stderr));
    });
    child.once("close", (code) => {
      clearTimeout(timer);
      reject(new RealinError("realin proxy exited before listening", code, stderr));
    });
  });
  return {
    url,
    input: options.input ?? "x11",
    async close() {
      if (child.exitCode === null && child.signalCode === null) child.kill("SIGTERM");
      await exited;
    },
  };
}
