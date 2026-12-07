import { existsSync } from "node:fs";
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
    throw new Error(`no realin binary at ${shipped}; build it (just build) or set REALIN_BINARY`);
  }
  return shipped;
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
