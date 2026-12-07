/** How mouse and key events reach the browser: over CDP unchanged, through the X server, or through a nested KWin. */
export const INPUT_MODES = ["cdp", "x11", "wayland"] as const;
export type InputMode = (typeof INPUT_MODES)[number];

/** A Bombadil time limit: a positive whole number with a unit, such as `90s` or `5m`. */
export type TimeLimit = `${number}${"s" | "m" | "h" | "d"}`;

/** One run folder's summary, as `realin report --json` writes it. */
export interface RunSummary {
  readonly name: string;
  /** `cdp`, `x11` or `wayland`, or `null` if the proxy logged no input event. */
  readonly input: InputMode | null;
  /** Actions by the verb Bombadil's log prints (`Clicking`, `Double-clicking`, ...). */
  readonly actions: Readonly<Record<string, number>>;
  /** Violation reports per property. */
  readonly violations: Readonly<Record<string, number>>;
  /** `click` events the page posted to the event sink, by `event.detail`. */
  readonly clickDetails: Readonly<Record<string, number>>;
  readonly dblclicks: number;
  /** Injected mouse events the page did not see in time. */
  readonly undelivered: number;
  /** Events that could not be carried out on the input route and went to Chrome over CDP instead. */
  readonly fellBack: number;
}

/** Something that went wrong in a run apart from the test itself, as `run.json` lists it. */
export interface Problem {
  /** The part that failed: `chrome`, `xvfb`, `kwin`, `dbus`, `bombadil`, `input`, `proxy` or `pages`. */
  readonly source: string;
  readonly message: string;
  /** Whether the run's result cannot be trusted because of it. */
  readonly fatal: boolean;
  /** Seconds into the run when it was first seen. */
  readonly atS: number;
  /** How many times it was seen. */
  readonly count: number;
  /** The log that says more, when there is one. */
  readonly log?: string;
}

/** What one run left behind, as `run.json` in its run folder holds it. */
export interface RunOutcome {
  readonly runDir: string;
  readonly input: InputMode;
  readonly url: string;
  readonly spec: string;
  /** Bombadil's exit code: 0 when no property was violated (128 plus the signal's number when a signal ended it). */
  readonly exitCode: number;
  readonly durationS: number;
  readonly summary: RunSummary;
  /** Whether a fatal problem makes the result untrustworthy; `realin run` then exits 3. */
  readonly failed: boolean;
  /** What went wrong apart from the test itself, in the order first seen. */
  readonly problems: readonly Problem[];
}
