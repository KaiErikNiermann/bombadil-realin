/** Exit code of `realin` when the harness itself failed. */
export const EXIT_HARNESS = 3;
/** Exit code of `realin` for a value it refused. */
export const EXIT_USAGE = 64;

/** `realin` refused its arguments or failed before Bombadil could report a result. */
export class RealinError extends Error {
  override readonly name = "RealinError";

  constructor(
    message: string,
    readonly exitCode: number | null,
    readonly stderr: string,
  ) {
    super(stderr.trim() === "" ? message : `${message}: ${stderr.trim()}`);
  }
}
