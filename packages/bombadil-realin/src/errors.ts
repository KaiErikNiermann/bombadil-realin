/** Exit code of `realin` when the harness itself failed. */
export const EXIT_HARNESS = 3;
/** Exit code of `realin` for a value it refused. */
export const EXIT_USAGE = 64;

import type { RunOutcome } from "./types.js";

/**
 * `realin` refused its arguments, failed before Bombadil could report a result, or ran a test
 * whose result cannot be trusted (then `outcome` holds the run and its problems).
 */
export class RealinError extends Error {
  override readonly name = "RealinError";

  constructor(
    message: string,
    readonly exitCode: number | null,
    readonly stderr: string,
    readonly outcome?: RunOutcome,
  ) {
    super(stderr.trim() === "" ? message : `${message}: ${stderr.trim()}`);
  }
}
