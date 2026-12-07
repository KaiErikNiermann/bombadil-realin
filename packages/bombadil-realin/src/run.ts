import { randomUUID } from "node:crypto";
import { existsSync } from "node:fs";
import { readFile } from "node:fs/promises";
import path from "node:path";

import { resolveBinary, resolveBombadil } from "./binary.js";
import { RealinError } from "./errors.js";
import { runToEnd } from "./spawn.js";
import { INPUT_MODES, type InputMode, type RunOutcome, type TimeLimit } from "./types.js";

/** One Bombadil run with real or CDP pointer input. */
export interface RunOptions {
  /** Start URL; with `serve`, a path under the served folder such as `rows.html?fixed`. */
  readonly url: string;
  /** Bombadil specification file. */
  readonly spec: string;
  /** Route for mouse and key events (default `x11`). */
  readonly input?: InputMode;
  /** Bombadil time limit (default `60s`). */
  readonly timeLimit?: TimeLimit;
  /** Folder to serve over HTTP; pages may POST JSON lines to `/__realin/log`. */
  readonly serve?: string;
  /** Folder that holds run folders (default `realin-runs`). */
  readonly runsDir?: string;
  /** Run folder name (default: time, page and input mode). */
  readonly name?: string;
  /** Viewport and screen size in pixels (default 1024 x 768). */
  readonly width?: number;
  readonly height?: number;
  /** Stop at the first violation. */
  readonly exitOnViolation?: boolean;
  /** Bombadil binary (default: from the installed `@antithesishq/bombadil`). */
  readonly bombadil?: string;
  /** Chrome binary (default: `REALIN_CHROME`, then Chrome or Chromium on `PATH`). */
  readonly chrome?: string;
  /** Extra arguments for `bombadil browser test-external`. */
  readonly bombadilArgs?: readonly string[];
  /** Receives Bombadil's output line by line. */
  readonly onOutput?: (line: string) => void;
  readonly signal?: AbortSignal;
  readonly env?: NodeJS.ProcessEnv;
}

/**
 * A run folder name from the start time, a random suffix, the page and the input mode. The time
 * is the wall clock, only so that names sort by start; the suffix keeps runs started in the same
 * millisecond, or after the clock was set back, from sharing a folder.
 */
export function defaultName(url: string, input: InputMode): string {
  const page = url.split("/").at(-1)?.split(/[?#.]/u, 1)[0] ?? "";
  return `${String(Date.now())}-${randomUUID().slice(0, 8)}-${page === "" ? "run" : page}-${input}`;
}

/** The `realin run` arguments for `options`, with the run folder named `name`. */
export function buildRunArguments(options: RunOptions, name: string): string[] {
  const args = ["run", options.url, options.spec, "--input", options.input ?? "x11", "--time-limit", options.timeLimit ?? "60s", "--name", name];
  if (options.runsDir !== undefined) args.push("--runs-dir", options.runsDir);
  if (options.serve !== undefined) args.push("--serve", options.serve);
  if (options.width !== undefined) args.push("--width", String(options.width));
  if (options.height !== undefined) args.push("--height", String(options.height));
  if (options.exitOnViolation === true) args.push("--exit-on-violation");
  const bombadil = options.bombadil ?? resolveBombadil();
  if (bombadil !== undefined) args.push("--bombadil", bombadil);
  if (options.chrome !== undefined) args.push("--chrome", options.chrome);
  if (options.bombadilArgs !== undefined && options.bombadilArgs.length > 0) {
    args.push("--", ...options.bombadilArgs);
  }
  return args;
}

function isRunOutcome(value: unknown): value is RunOutcome {
  if (typeof value !== "object" || value === null) return false;
  const v = value as Record<string, unknown>;
  return (
    typeof v.runDir === "string" &&
    INPUT_MODES.includes(v.input as InputMode) &&
    typeof v.exitCode === "number" &&
    typeof v.failed === "boolean" &&
    Array.isArray(v.problems) &&
    typeof v.summary === "object" &&
    v.summary !== null
  );
}

/**
 * Run one Bombadil test on headed Chrome, with mouse and key input through the X server on a
 * private Xvfb display (`x11`), through a nested KWin's EIS interface (`wayland`), or over CDP
 * on Xvfb (`cdp`).
 *
 * Resolves with the run's outcome whatever Bombadil found; `exitCode` is 0 when no property
 * was violated, and `problems` lists warnings such as a run that made no actions. Rejects with a
 * {@link RealinError} when the harness could not run the test, or when a fatal problem (Chrome or
 * the display exiting, input that could not be carried out) makes the result untrustworthy; the
 * error's `outcome` then holds the run.
 */
export async function run(options: RunOptions): Promise<RunOutcome> {
  const name = options.name ?? defaultName(options.url, options.input ?? "x11");
  const runDir = path.resolve(options.runsDir ?? process.env.REALIN_RUNS_DIR ?? "realin-runs", name);
  const finished = await runToEnd(resolveBinary(options.env), buildRunArguments(options, name), {
    ...(options.onOutput !== undefined && { onStdoutLine: options.onOutput }),
    ...(options.signal !== undefined && { signal: options.signal }),
    ...(options.env !== undefined && { env: options.env }),
  });
  const outcomeFile = path.join(runDir, "run.json");
  if (!existsSync(outcomeFile)) {
    throw new RealinError("realin run failed before Bombadil reported", finished.code, finished.stderr);
  }
  const outcome: unknown = JSON.parse(await readFile(outcomeFile, "utf8"));
  if (!isRunOutcome(outcome)) {
    throw new RealinError(`${outcomeFile} does not hold a run outcome`, finished.code, finished.stderr);
  }
  if (outcome.failed) {
    const fatal = outcome.problems.filter((p) => p.fatal).map((p) => p.message);
    throw new RealinError(`the run failed: ${fatal.join("; ")}`, finished.code, "", outcome);
  }
  return outcome;
}
