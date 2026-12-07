import { spawn } from "node:child_process";
import { createInterface } from "node:readline";

import { RealinError } from "./errors.js";

const STDERR_LIMIT = 64 * 1024;

export interface Finished {
  readonly code: number | null;
  readonly signal: NodeJS.Signals | null;
  readonly stderr: string;
}

export interface SpawnOptions {
  readonly onStdoutLine?: (line: string) => void;
  readonly signal?: AbortSignal;
  readonly env?: NodeJS.ProcessEnv;
}

/** Run `binary` to the end, passing stdout on line by line and keeping the tail of stderr. */
export async function runToEnd(
  binary: string,
  args: readonly string[],
  options: SpawnOptions = {},
): Promise<Finished> {
  const child = spawn(binary, args, {
    stdio: ["ignore", "pipe", "pipe"],
    env: options.env ?? process.env,
    ...(options.signal !== undefined && { signal: options.signal }),
  });
  let stderr = "";
  child.stderr.setEncoding("utf8");
  child.stderr.on("data", (chunk: string) => {
    stderr = (stderr + chunk).slice(-STDERR_LIMIT);
  });
  const lines = createInterface({ input: child.stdout });
  lines.on("line", (line) => options.onStdoutLine?.(line));
  return new Promise<Finished>((resolve, reject) => {
    child.once("error", (error) => {
      reject(new RealinError(`cannot run ${binary}: ${error.message}`, null, stderr));
    });
    child.once("close", (code, signal) => {
      resolve({ code, signal, stderr });
    });
  });
}
