import { describe, expect, it } from "vitest";

import { buildProxyArguments, buildRunArguments, resolveBinary } from "../src/index.js";

describe("buildRunArguments", () => {
  it("fills in the defaults", () => {
    expect(buildRunArguments({ url: "rows.html", spec: "s.ts", bombadil: "/b" }, "n")).toEqual([
      "run", "rows.html", "s.ts", "--input", "x11", "--time-limit", "60s", "--name", "n",
      "--bombadil", "/b",
    ]);
  });

  it("passes every option, and extra Bombadil arguments after --", () => {
    const args = buildRunArguments(
      {
        url: "rows.html?fixed",
        spec: "s.ts",
        input: "cdp",
        timeLimit: "3m",
        serve: "pages",
        runsDir: "runs",
        width: 800,
        height: 600,
        exitOnViolation: true,
        bombadil: "/b",
        chrome: "/c",
        bombadilArgs: ["--chrome-virtual-time-policy", "Advance"],
      },
      "n",
    );
    expect(args).toEqual([
      "run", "rows.html?fixed", "s.ts", "--input", "cdp", "--time-limit", "3m", "--name", "n",
      "--runs-dir", "runs", "--serve", "pages", "--width", "800", "--height", "600",
      "--exit-on-violation", "--bombadil", "/b", "--chrome", "/c",
      "--", "--chrome-virtual-time-policy", "Advance",
    ]);
  });
});

describe("buildProxyArguments", () => {
  it("leaves out what was not given", () => {
    expect(buildProxyArguments({ upstream: "127.0.0.1:9222", display: ":3" })).toEqual([
      "proxy", "--upstream", "127.0.0.1:9222", "--input", "x11", "--display", ":3",
    ]);
  });
});

describe("resolveBinary", () => {
  it("prefers REALIN_BINARY", () => {
    expect(resolveBinary({ REALIN_BINARY: "/opt/realin" })).toBe("/opt/realin");
  });
});
