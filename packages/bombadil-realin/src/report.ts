import { resolveBinary } from "./binary.js";
import { RealinError } from "./errors.js";
import { runToEnd } from "./spawn.js";
import type { RunSummary } from "./types.js";

/** Summarise run folders: actions, violations, click counts and undelivered events. */
export async function report(
  runDirs: readonly string[],
  env?: NodeJS.ProcessEnv,
): Promise<RunSummary[]> {
  if (runDirs.length === 0) return [];
  const lines: string[] = [];
  const finished = await runToEnd(resolveBinary(env), ["report", "--json", ...runDirs], {
    onStdoutLine: (line) => {
      lines.push(line);
    },
    ...(env !== undefined && { env }),
  });
  if (finished.code !== 0) {
    throw new RealinError("realin report failed", finished.code, finished.stderr);
  }
  const parsed: unknown = JSON.parse(lines.join("\n"));
  if (!Array.isArray(parsed)) {
    throw new RealinError("realin report did not print a JSON array", finished.code, finished.stderr);
  }
  return parsed as RunSummary[];
}
