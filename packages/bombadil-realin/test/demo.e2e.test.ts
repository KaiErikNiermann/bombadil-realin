// The demo through both input routes: Xvfb, headed Chrome and Bombadil, about 25 s.
// Runs only with REALIN_E2E=1 (`just test-e2e`).
import { rm } from "node:fs/promises";
import path from "node:path";

import { describe, expect, it } from "vitest";

import { run, type RunOutcome } from "../src/index.js";

const root = path.resolve(import.meta.dirname, "../../..");
const isEnabled = process.env.REALIN_E2E === "1";

const runsDir = path.join(process.env.REALIN_ARTIFACTS ?? path.join(root, ".artifacts"), "runs");

async function demo(input: "cdp" | "x11", page: string): Promise<RunOutcome> {
  const name = `e2e-${input}-${page.includes("fixed") ? "fixed" : "bugged"}`;
  // realin refuses a used run folder; this test owns these names.
  await rm(path.join(runsDir, name), { recursive: true, force: true });
  return run({
    url: page,
    spec: path.join(root, "examples/specs/rows.ts"),
    serve: path.join(root, "examples/pages"),
    input,
    timeLimit: "20s",
    runsDir,
    name,
  });
}

const tripleClicks = (o: RunOutcome): number =>
  Object.entries(o.summary.clickDetails)
    .filter(([detail]) => Number(detail) >= 3)
    .reduce((sum, [, count]) => sum + count, 0);

describe.runIf(isEnabled)("demo", () => {
  it("finds the triple-click bug only with x11 input", { timeout: 180_000 }, async () => {
    const [cdp, x11, fixed] = await Promise.all([
      demo("cdp", "rows.html"),
      demo("x11", "rows.html"),
      demo("x11", "rows.html?fixed"),
    ]);

    expect(cdp.exitCode).toBe(0);
    expect(cdp.summary.violations).toEqual({});
    expect(tripleClicks(cdp)).toBe(0);

    expect(x11.exitCode).not.toBe(0);
    expect(x11.summary.violations.noUncaughtExceptions).toBeGreaterThan(0);
    expect(tripleClicks(x11)).toBeGreaterThan(0);
    expect(x11.summary.undelivered).toBe(0);

    // The negative control met triple clicks and did not fail.
    expect(fixed.exitCode).toBe(0);
    expect(tripleClicks(fixed)).toBeGreaterThan(0);
  });
});

describe.runIf(isEnabled)("canvas", () => {
  it(
    "draws with WebGL2 and sees every injected move on a page that cancels pointerdown",
    { timeout: 120_000 },
    async () => {
      const name = "e2e-x11-canvas";
      await rm(path.join(runsDir, name), { recursive: true, force: true });
      const outcome = await run({
        url: "canvas.html",
        spec: path.join(root, "examples/specs/canvas.ts"),
        serve: path.join(root, "examples/pages"),
        input: "x11",
        timeLimit: "15s",
        runsDir,
        name,
      });
      expect(outcome.summary.violations).toEqual({});
      expect(outcome.summary.actions.Dragging).toBeGreaterThan(0);
      expect(outcome.summary.undelivered).toBe(0);
      expect(outcome.exitCode).toBe(0);
    },
  );
});
