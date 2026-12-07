import { accessSync, chmodSync, constants, existsSync, statSync } from "node:fs";
import { createRequire } from "node:module";
import path from "node:path";
import { fileURLToPath } from "node:url";

const packageRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");

function linuxArch(): "x64" | "arm64" {
  if (process.platform !== "linux") {
    throw new Error(`bombadil-realin needs Linux with X11; this is ${process.platform}`);
  }
  if (process.arch === "x64" || process.arch === "arm64") return process.arch;
  throw new Error(`bombadil-realin has no binary for ${process.arch}`);
}

/** The `realin` binary: `REALIN_BINARY`, else the one shipped in this package. */
export function resolveBinary(env: NodeJS.ProcessEnv = process.env): string {
  const fromEnvironment = env.REALIN_BINARY;
  if (fromEnvironment !== undefined && fromEnvironment !== "") return fromEnvironment;
  const shipped = path.join(packageRoot, "binaries", `realin-linux-${linuxArch()}`);
  if (!existsSync(shipped)) {
    throw new Error(
      `this bombadil-realin package has no realin binary (${shipped}): it was packed without one; ` +
        "reinstall it from a tarball made with `just pack`, or set REALIN_BINARY",
    );
  }
  ensureExecutable(shipped);
  return shipped;
}

/**
 * Give the shipped binary back the execute bits it lost: pnpm 10's `pack` (10.32.1 to 10.34.9;
 * 11 and 12 keep the bits) writes files that are not `bin` entries with mode 0644, so a package
 * packed with it installs a binary that cannot be run.
 */
export function ensureExecutable(file: string): void {
  try {
    accessSync(file, constants.X_OK);
    return;
  } catch {
    // Not executable for this user: add the execute bits wherever there is a read bit.
  }
  const mode = statSync(file).mode & 0o777;
  try {
    chmodSync(file, mode | ((mode & 0o444) >> 2));
  } catch (error) {
    throw new Error(`${file} is not executable and cannot be made so`, { cause: error });
  }
}

/**
 * Bombadil's native binary from the `@antithesishq/bombadil` package, resolved from
 * `fromDir` (default: the current folder), or `undefined` when the package is not installed
 * there; `realin` then looks for it itself.
 */
export function resolveBombadil(fromDir: string = process.cwd()): string | undefined {
  try {
    const require = createRequire(path.join(fromDir, "noop.js"));
    const manifest = require.resolve("@antithesishq/bombadil/package.json");
    const binary = path.join(path.dirname(manifest), "binaries", `bombadil-linux-${linuxArch()}`);
    return existsSync(binary) ? binary : undefined;
  } catch {
    return undefined;
  }
}
