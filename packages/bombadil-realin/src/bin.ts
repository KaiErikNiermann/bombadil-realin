#!/usr/bin/env node
// Runs the `realin` binary shipped in this package, with Bombadil's binary from the
// installed `@antithesishq/bombadil` package when the caller has not named one.
import { spawnSync } from "node:child_process";

import { resolveBinary, resolveBombadil } from "./binary.js";

const env = { ...process.env };
const bombadil = env.REALIN_BOMBADIL ?? resolveBombadil();
if (bombadil !== undefined) env.REALIN_BOMBADIL = bombadil;

const result = spawnSync(resolveBinary(env), process.argv.slice(2), { stdio: "inherit", env });
if (result.error !== undefined) {
  process.stderr.write(`realin: ${result.error.message}\n`);
  process.exit(3);
}
process.exit(result.status ?? 1);
