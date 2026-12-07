// Runs the real `realin` binary (built by `just build`), without a browser.
import { describe, expect, it } from "vitest";

import { EXIT_HARNESS, EXIT_USAGE, RealinError, run, startProxy } from "../src/index.js";

const refused = (exitCode: number, text: string) =>
  expect.objectContaining({
    name: RealinError.name,
    exitCode,
    message: expect.stringContaining(text) as unknown,
  }) as unknown;

describe("run", () => {
  it("rejects a time limit that ends the run before it starts, as a usage error", async () => {
    await expect(
      run({ url: "rows.html", spec: "missing.ts", timeLimit: "0s", runsDir: ".scratch/runs" }),
    ).rejects.toEqual(refused(EXIT_USAGE, "would end the run before it starts"));
  });

  it("rejects a relative URL with nothing serving it", async () => {
    await expect(
      run({ url: "rows.html", spec: "package.json", runsDir: ".scratch/runs" }),
    ).rejects.toEqual(refused(EXIT_HARNESS, "not an absolute URL"));
  });
});

describe("startProxy", () => {
  it("listens on loopback and forwards local requests upstream", async () => {
    // Nothing listens on port 9, so a forwarded request comes back as 502 Bad Gateway.
    const proxy = await startProxy({ upstream: "127.0.0.1:9", input: "cdp" });
    try {
      expect(proxy.url).toMatch(/^http:\/\/127\.0\.0\.1:\d+$/u);
      const response = await fetch(`${proxy.url}/json/version`);
      expect(response.status).toBe(502);
    } finally {
      await proxy.close();
    }
  });

  it("refuses x11 input without a display", async () => {
    await expect(startProxy({ upstream: "127.0.0.1:9", input: "x11" })).rejects.toEqual(
      refused(EXIT_HARNESS, "needs --display"),
    );
  });

  it("refuses a listen address off the loopback interface", async () => {
    await expect(
      startProxy({ upstream: "127.0.0.1:9", input: "cdp", listen: "0.0.0.0:0" }),
    ).rejects.toEqual(refused(EXIT_HARNESS, "not a loopback address"));
  });
});
