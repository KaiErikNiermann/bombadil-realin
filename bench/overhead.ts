/**
 * Measures what real input costs next to Bombadil's own CDP input.
 *
 * Runs each workload (an example page and its spec, built-in Bombadil actions only) through
 * every route: `cdp`, `x11` and `wayland` under `realin run`, and Bombadil alone with headless
 * Chrome as the baseline. Samples are interleaved (sample 1 of every route, then sample 2, ...)
 * so that drift in the machine's load spreads over all routes. Each finished run appends one line
 * to `results.jsonl` in the output folder, and a rerun skips the runs already there. Each run
 * starts only once the 1-minute load average is at most `--max-load`.
 *
 * Usage: node bench/overhead.ts [--samples 5] [--time 30] [--out DIR]
 *          [--routes cdp,x11,wayland,headless] [--workloads rows,keys,canvas] [--max-load 4] [--summary-only]
 */
import { spawn } from "node:child_process";
import { createReadStream, existsSync } from "node:fs";
import { appendFile, mkdir, readFile, rm, writeFile } from "node:fs/promises";
import { createServer, type Server } from "node:http";
import type { AddressInfo } from "node:net";
import path from "node:path";
import { parseArgs } from "node:util";

const ROOT = path.resolve(import.meta.dirname, "..");
const PAGES = path.join(ROOT, "examples/pages");
const REALIN = path.join(ROOT, "packages/bombadil-realin/binaries/realin-linux-x64");
const BOMBADIL = path.join(ROOT, "node_modules/.bin/bombadil");

const ROUTES = ["cdp", "x11", "wayland", "headless"] as const;
type Route = (typeof ROUTES)[number];
const isRoute = (value: string): value is Route => (ROUTES as readonly string[]).includes(value);

interface Workload {
  readonly page: string;
  readonly spec: string;
  /** The action whose duration the summary reports, as Bombadil's log names it. */
  readonly main: string;
}

const WORKLOADS: ReadonlyMap<string, Workload> = new Map([
  ["rows", { page: "rows.html", spec: "examples/specs/rows.ts", main: "Clicking" }],
  ["keys", { page: "keys.html", spec: "examples/specs/keys.ts", main: "Typing" }],
  ["canvas", { page: "canvas.html", spec: "examples/specs/canvas.ts", main: "Dragging" }],
]);

interface ActionStats {
  readonly actions: number;
  /** Seconds from the first action to the start of the last, which actions/min is over. */
  readonly activeS: number;
  /** Milliseconds from each main action to the next action: median and 90th percentile. */
  readonly mainMedianMs: number | null;
  readonly mainP90Ms: number | null;
  readonly mainCount: number;
}

interface DeliveryStats {
  /** Real routes: how long the proxy waited for the page to see each event, median and p90. */
  readonly waitMedianMs: number | null;
  readonly waitP90Ms: number | null;
  readonly events: number;
  readonly undelivered: number;
}

interface Timed {
  readonly exitCode: number;
  readonly wallS: number;
  /** Seconds from launch until Bombadil printed its first action: displays, Chrome, proxy. */
  readonly firstActionS: number | null;
  readonly cpuS: number;
}

/** One finished run, as stored in `results.jsonl`. */
interface Sample extends ActionStats, DeliveryStats, Timed {
  readonly workload: string;
  readonly route: Route;
  readonly sample: number;
  readonly limitS: number;
  /** The machine's 1-minute load average just before and just after the run (`/proc/loadavg`). */
  readonly loadBefore: number | null;
  readonly loadAfter: number | null;
}

interface Options {
  readonly samples: number;
  readonly limitS: number;
  readonly out: string;
  readonly routes: readonly Route[];
  readonly workloads: readonly string[];
  readonly summaryOnly: boolean;
  readonly maxLoad: number;
}

const ACTION_LINE = /^(\d+):(\d{2}\.\d{3}) (\S+)/u;
const FIRST_ACTION = /^\d+:\d{2}\.\d{3} /mu;

function quantile(sorted: readonly number[], q: number): number | null {
  if (sorted.length === 0) return null;
  const at = (sorted.length - 1) * q;
  const low = Math.floor(at);
  const lower = sorted.at(low) ?? 0;
  const upper = sorted.at(Math.min(low + 1, sorted.length - 1)) ?? lower;
  return lower + (upper - lower) * (at - low);
}

const ascending = (values: readonly number[]): number[] => values.toSorted((a, b) => a - b);

/** Bombadil's log: every action with the time it started, so a duration is the gap to the next. */
function actionStats(log: string, main: string): ActionStats {
  const starts: { readonly at: number; readonly name: string }[] = [];
  for (const line of log.split("\n")) {
    const match = ACTION_LINE.exec(line);
    if (match === null) continue;
    const [, minutes = "0", seconds = "0", name = ""] = match;
    starts.push({ at: Number(minutes) * 60_000 + Number(seconds) * 1000, name });
  }
  const gaps = ascending(
    starts.flatMap((start, index) => {
      const next = starts[index + 1];
      return next === undefined || start.name !== main ? [] : next.at - start.at;
    }),
  );
  const activeS = ((starts.at(-1)?.at ?? 0) - (starts.at(0)?.at ?? 0)) / 1000;
  return { actions: starts.length, activeS, mainCount: gaps.length, mainMedianMs: quantile(gaps, 0.5), mainP90Ms: quantile(gaps, 0.9) };
}

interface InputLine {
  readonly kind?: string;
  readonly waited_ms?: number;
  readonly delivered?: boolean;
}

/** The proxy's input log: the delivery wait of every injected event. */
async function deliveryStats(runDir: string): Promise<DeliveryStats> {
  const file = path.join(runDir, "input.jsonl");
  if (!existsSync(file)) return { waitMedianMs: null, waitP90Ms: null, events: 0, undelivered: 0 };
  const text = await readFile(file, "utf8");
  const lines = text
    .split("\n")
    .filter((line) => line !== "")
    .map((line) => JSON.parse(line) as InputLine)
    .filter((line) => line.kind === "cdp");
  const waits = ascending(lines.flatMap((line) => line.waited_ms ?? []));
  return {
    waitMedianMs: quantile(waits, 0.5),
    waitP90Ms: quantile(waits, 0.9),
    events: lines.length,
    undelivered: lines.filter((line) => line.delivered === false).length,
  };
}

const CONTENT_TYPES: ReadonlyMap<string, string> = new Map([
  [".html", "text/html"],
  [".js", "text/javascript"],
  [".css", "text/css"],
]);

/** Serves the example pages for the headless baseline, which has no `--serve` of its own. */
async function servePages(): Promise<Server> {
  const server = createServer((request, response) => {
    const name = path.basename(new URL(request.url ?? "/", "http://localhost").pathname);
    const file = path.join(PAGES, name);
    if (name === "" || !existsSync(file)) {
      response.writeHead(404).end();
      return;
    }
    response.writeHead(200, { "content-type": CONTENT_TYPES.get(path.extname(name)) ?? "application/octet-stream" });
    createReadStream(file).pipe(response);
  });
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
  return server;
}

/**
 * Runs `argv` under GNU time, which reports the user and system time of the command and every
 * descendant it waited for (Xvfb or KWin, Chrome and its helpers, the proxy).
 */
async function timed(argv: readonly string[], logFile: string): Promise<Timed> {
  const timeFile = `${logFile}.time`;
  const started = performance.now();
  const child = spawn("/usr/bin/time", ["-f", "%U %S", "-o", timeFile, ...argv], { stdio: ["ignore", "pipe", "pipe"] });
  const chunks: Buffer[] = [];
  let firstActionS: number | null = null;
  const keep = (chunk: Buffer): void => {
    chunks.push(chunk);
  };
  child.stdout.on("data", (chunk: Buffer) => {
    keep(chunk);
    // Both `realin run` and Bombadil print Bombadil's action lines on stdout as they happen.
    if (firstActionS === null && FIRST_ACTION.test(chunk.toString("utf8"))) firstActionS = (performance.now() - started) / 1000;
  });
  child.stderr.on("data", keep);
  const exitCode = await new Promise<number>((resolve, reject) => {
    child.on("error", reject);
    child.on("close", (code) => {
      resolve(code ?? 128);
    });
  });
  const wallS = (performance.now() - started) / 1000;
  await writeFile(logFile, Buffer.concat(chunks));
  const report = await readFile(timeFile, "utf8");
  const [user = "0", system = "0"] = report.trim().split("\n").at(-1)?.split(" ") ?? [];
  return { exitCode, wallS, firstActionS, cpuS: Number(user) + Number(system) };
}

function commandFor(workload: Workload, route: Route, runDir: string, limitS: number, origin: string): string[] {
  const spec = path.join(ROOT, workload.spec);
  const limit = `${String(limitS)}s`;
  if (route === "headless") {
    const trace = ["--output-path", path.join(runDir, "trace.bin"), "--output-path-overwrite"];
    return [BOMBADIL, "browser", "test", `${origin}/${workload.page}`, spec, "--headless", "--time-limit", limit, ...trace];
  }
  const folder = ["--runs-dir", path.dirname(runDir), "--name", path.basename(runDir), "--bombadil", BOMBADIL];
  return [REALIN, "run", workload.page, spec, "--serve", PAGES, "--input", route, "--time-limit", limit, ...folder];
}

/** The 1-minute load average, or null where `/proc/loadavg` is missing. */
async function loadAverage(): Promise<number | null> {
  if (!existsSync("/proc/loadavg")) return null;
  const text = await readFile("/proc/loadavg", "utf8");
  const load = Number(text.split(" ", 1)[0]);
  return Number.isFinite(load) ? load : null;
}

/**
 * Waits until the 1-minute load average is at most `maxLoad`, so other work on the machine does
 * not land in a run, and returns it.
 */
async function quietMachine(maxLoad: number): Promise<number | null> {
  for (let waitedS = 0; ; waitedS += 5) {
    const load = await loadAverage();
    if (load === null || load <= maxLoad) return load;
    if (waitedS % 60 === 0) process.stdout.write(`(load ${load.toFixed(1)} > ${String(maxLoad)}, waiting) `);
    await new Promise((resolve) => setTimeout(resolve, 5000));
  }
}

async function runOne(workloadName: string, route: Route, sample: number, options: Options, origin: string): Promise<Sample> {
  const workload = WORKLOADS.get(workloadName);
  if (workload === undefined) throw new Error(`unknown workload ${workloadName}`);
  const runDir = path.join(options.out, "runs", `${workloadName}-${route}-${String(sample)}`);
  await rm(runDir, { recursive: true, force: true });
  // realin creates its run folder itself and refuses one that exists; Bombadil alone needs one.
  if (route === "headless") await mkdir(runDir, { recursive: true });
  const loadBefore = await quietMachine(options.maxLoad);
  const logFile = route === "headless" ? path.join(runDir, "bombadil.log") : `${runDir}.realin.log`;
  const run = await timed(commandFor(workload, route, runDir, options.limitS, origin), logFile);
  const bombadilLog = path.join(runDir, "bombadil.log");
  if (!existsSync(bombadilLog)) throw new Error(`no ${bombadilLog}: the run failed, see ${logFile}`);
  const log = await readFile(bombadilLog, "utf8");
  const delivery = await deliveryStats(runDir);
  const loadAfter = await loadAverage();
  return { workload: workloadName, route, sample, limitS: options.limitS, loadBefore, loadAfter, ...run, ...actionStats(log, workload.main), ...delivery };
}

async function readSamples(file: string): Promise<Sample[]> {
  if (!existsSync(file)) return [];
  const text = await readFile(file, "utf8");
  return text
    .split("\n")
    .filter((line) => line !== "")
    .map((line) => JSON.parse(line) as Sample);
}

const fmt = (value: number | null, digits: number): string => (value === null ? "-" : value.toFixed(digits));

/** `median (min-max)` over the samples. */
function spread(values: readonly (number | null)[], digits = 0): string {
  const known = ascending(values.filter((value): value is number => value !== null));
  const median = quantile(known, 0.5);
  return median === null ? "-" : `${fmt(median, digits)} (${fmt(known[0] ?? null, digits)}-${fmt(known.at(-1) ?? null, digits)})`;
}

function summaryRow(route: Route, rows: readonly Sample[]): string {
  const isReal = route === "x11" || route === "wayland";
  const events = rows.reduce((sum, s) => sum + s.events, 0);
  const undelivered = rows.reduce((sum, s) => sum + s.undelivered, 0);
  const cells = [
    route,
    String(rows.length),
    spread(rows.map((s) => (s.activeS > 0 ? (s.actions * 60) / s.activeS : null))),
    spread(rows.map((s) => s.mainMedianMs)),
    spread(rows.map((s) => s.mainP90Ms)),
    spread(rows.map((s) => s.firstActionS), 1),
    spread(rows.map((s) => s.cpuS), 1),
    isReal ? spread(rows.map((s) => s.waitMedianMs), 1) : "-",
    isReal ? spread(rows.map((s) => s.waitP90Ms), 1) : "-",
    isReal ? `${String(undelivered)} of ${String(events)}` : "-",
  ];
  return `| ${cells.join(" | ")} |`;
}

function summary(samples: readonly Sample[], options: Options): string {
  const lines: string[] = [];
  for (const workload of options.workloads) {
    const main = WORKLOADS.get(workload)?.main ?? "";
    lines.push(
      `\n${workload} (main action: ${main}), ${String(options.limitS)} s runs, median (min-max) over runs\n`,
      `| route | runs | actions/min | ${main} ms, median | ${main} ms, p90 | s to first action | CPU s per run | wait ms, median | wait ms, p90 | undelivered |`,
      "| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |",
    );
    for (const route of options.routes) {
      const rows = samples.filter((s) => s.workload === workload && s.route === route);
      if (rows.length > 0) lines.push(summaryRow(route, rows));
    }
  }
  return lines.join("\n");
}

function parseOptions(): Options {
  const { values } = parseArgs({
    options: {
      samples: { type: "string", default: "5" },
      time: { type: "string", default: "30" },
      out: { type: "string", default: path.join(process.env.REALIN_ARTIFACTS ?? path.join(ROOT, ".artifacts"), "bench/overhead") },
      routes: { type: "string", default: ROUTES.join(",") },
      workloads: { type: "string", default: WORKLOADS.keys().toArray().join(",") },
      "summary-only": { type: "boolean", default: false },
      "max-load": { type: "string", default: "4" },
    },
  });
  const samples = Number(values.samples);
  const limitS = Number(values.time);
  if (!Number.isSafeInteger(samples) || samples < 1) throw new Error(`--samples ${values.samples}: give a whole number of at least 1`);
  if (!Number.isSafeInteger(limitS) || limitS < 10) {
    throw new Error(`--time ${values.time}: give whole seconds, at least 10, so start-up does not dominate`);
  }
  const maxLoad = Number(values["max-load"]);
  if (!Number.isFinite(maxLoad) || maxLoad <= 0) throw new Error(`--max-load ${values["max-load"]}: give a load average above 0`);
  const routes = values.routes.split(",").filter((route) => route !== "");
  const unknownRoute = routes.find((route) => !isRoute(route));
  if (unknownRoute !== undefined) throw new Error(`--routes: unknown route ${unknownRoute}; known: ${ROUTES.join(", ")}`);
  const workloads = values.workloads.split(",").filter((workload) => workload !== "");
  const unknownWorkload = workloads.find((workload) => !WORKLOADS.has(workload));
  if (unknownWorkload !== undefined) {
    throw new Error(`--workloads: unknown workload ${unknownWorkload}; known: ${WORKLOADS.keys().toArray().join(", ")}`);
  }
  return { samples, limitS, out: values.out, routes: routes.filter((route) => isRoute(route)), workloads, summaryOnly: values["summary-only"], maxLoad };
}

const key = (workload: string, route: Route, sample: number, limitS: number): string => `${workload}/${route}/${String(sample)}/${String(limitS)}`;

/** Every run not yet in `resultsFile`, interleaved by sample, with the route order rotated per sample. */
async function runAll(options: Options, resultsFile: string): Promise<void> {
  const finished = await readSamples(resultsFile);
  const done = new Set(finished.map((s) => key(s.workload, s.route, s.sample, s.limitS)));
  const server = await servePages();
  const origin = `http://127.0.0.1:${String((server.address() as AddressInfo).port)}`;
  try {
    for (let sample = 1; sample <= options.samples; sample += 1) {
      const order = [...options.routes.slice(sample % options.routes.length), ...options.routes.slice(0, sample % options.routes.length)];
      for (const workload of options.workloads) {
        for (const route of order) {
          if (done.has(key(workload, route, sample, options.limitS))) continue;
          process.stdout.write(`${workload} ${route} sample ${String(sample)}/${String(options.samples)} ... `);
          const result = await runOne(workload, route, sample, options, origin);
          await appendFile(resultsFile, `${JSON.stringify(result)}\n`);
          process.stdout.write(`${String(result.actions)} actions, ${result.wallS.toFixed(1)} s, exit ${String(result.exitCode)}\n`);
        }
      }
    }
  } finally {
    server.close();
  }
}

async function main(): Promise<void> {
  if (!existsSync(REALIN)) throw new Error(`${REALIN} is missing: run just build-rust first`);
  const options = parseOptions();
  await mkdir(path.join(options.out, "runs"), { recursive: true });
  const resultsFile = path.join(options.out, "results.jsonl");
  if (!options.summaryOnly) await runAll(options, resultsFile);
  const samples = await readSamples(resultsFile);
  const table = summary(
    samples.filter((s) => s.limitS === options.limitS),
    options,
  );
  await writeFile(path.join(options.out, `summary-${String(options.limitS)}s.md`), `${table}\n`);
  process.stdout.write(`${table}\n\nresults: ${resultsFile}\n`);
}

await main();
