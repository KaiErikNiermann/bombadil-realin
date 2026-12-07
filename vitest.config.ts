import { existsSync } from "node:fs";

import { defineConfig } from "vitest/config";

// Pick up REALIN_ARTIFACTS and the like from .env however the tests are started, so their
// run folders land where `just` would put them.
if (existsSync(".env")) process.loadEnvFile(".env");

export default defineConfig({
  test: {
    include: ["packages/*/test/**/*.test.ts"],
    testTimeout: 30_000,
  },
});
