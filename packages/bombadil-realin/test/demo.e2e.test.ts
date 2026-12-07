// The demo through both input routes: Xvfb, headed Chrome and Bombadil, about 25 s.
// Runs only with REALIN_E2E=1 (`just test-e2e`).
import { readFile, rm } from "node:fs/promises";
import { createServer, type Server, type ServerResponse } from "node:http";
import type { AddressInfo } from "node:net";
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

/** A static server of the example pages with no event sink: what a dev server is to realin. */
async function servePages(): Promise<{ server: Server; origin: string }> {
  const pages = path.join(root, "examples/pages");
  const answer = async (url: string | undefined, response: ServerResponse): Promise<void> => {
    const name = path.basename((url ?? "/").split("?", 1)[0] ?? "/");
    try {
      const body = await readFile(path.join(pages, name));
      response.writeHead(200, { "content-type": "text/html" }).end(body);
    } catch {
      response.writeHead(404).end();
    }
  };
  const server = createServer((request, response) => {
    void answer(request.url, response);
  });
  await new Promise<void>((resolve) => {
    server.listen(0, "127.0.0.1", resolve);
  });
  const { port } = server.address() as AddressInfo;
  return { server, origin: `http://127.0.0.1:${String(port)}` };
}

interface PadEvent {
  readonly type: string;
  readonly trusted: boolean;
  readonly buttons: number;
}

async function padEvents(runDir: string): Promise<PadEvent[]> {
  const text = await readFile(path.join(runDir, "page-events.jsonl"), "utf8");
  return text
    .split("\n")
    .filter((line) => line !== "")
    .flatMap((line) => (JSON.parse(line) as { events: PadEvent[] }).events);
}

describe.runIf(isEnabled)("page input and the sink without --serve", () => {
  it.each(["x11", "cdp"] as const)(
    "holds, drags and hovers from custom actions through %s, and the page's posts reach the run folder",
    { timeout: 120_000 },
    async (input) => {
      const { server, origin } = await servePages();
      try {
        const name = `e2e-${input}-hold`;
        await rm(path.join(runsDir, name), { recursive: true, force: true });
        const outcome = await run({
          url: `${origin}/hold.html`,
          spec: path.join(root, "examples/specs/hold.ts"),
          input,
          timeLimit: "15s",
          runsDir,
          name,
        });
        expect(outcome.summary.violations).toEqual({});
        expect(outcome.exitCode).toBe(0);
        expect(outcome.summary.actions["holdDrag()"]).toBeGreaterThan(0);
        expect(outcome.summary.undelivered).toBe(0);
        const events = await padEvents(outcome.runDir);
        expect(events.filter((event) => !event.trusted)).toEqual([]);
        expect(events.filter((event) => event.type === "pointerdown").length).toBeGreaterThan(0);
        expect(events.filter((event) => event.type === "pointerup").length).toBeGreaterThan(0);
        expect(events.filter((event) => event.type === "pointermove" && event.buttons === 1).length).toBeGreaterThan(0);
        expect(events.filter((event) => event.type === "pointermove" && event.buttons === 0).length).toBeGreaterThan(0);
        // A native drag of the handle: its moves and release reach the page as drag events,
        // which count as delivered (undelivered is 0 above), so the drag does not stall the run.
        if (input === "x11") expect(events.filter((event) => event.type === "dragend").length).toBeGreaterThan(0);
      } finally {
        server.close();
      }
    },
  );
});
