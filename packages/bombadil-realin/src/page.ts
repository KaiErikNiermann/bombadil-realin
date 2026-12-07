/**
 * What realin puts in every page it runs, as `window.__realin`: real input a Bombadil custom
 * action can ask for. Custom actions run in the page and cannot import, so read it there:
 *
 * ```ts
 * const realin = Reflect.get(window, "__realin") as RealinPage | undefined;
 * if (realin?.available()) await realin.press(x, y);
 * else target.dispatchEvent(new PointerEvent("pointerdown", { clientX: x, clientY: y }));
 * ```
 *
 * Each call resolves once realin has carried the event out on the run's input route (XTest,
 * EIS, or CDP with `--input cdp`), with whether the page saw it. Coordinates are the page's
 * client coordinates, as Bombadil's own actions take them.
 */
export interface RealinPage {
  /** Whether the page can reach realin: false outside a realin run. */
  available(): boolean;
  /** Move the pointer, with whatever buttons are held: a hover, or a drag step. */
  move(x: number, y: number): Promise<boolean>;
  /** Press a button at a point; it stays held until `release`. */
  press(x: number, y: number, button?: MouseButton): Promise<boolean>;
  /** Release a held button at a point. */
  release(x: number, y: number, button?: MouseButton): Promise<boolean>;
}

export type MouseButton = "left" | "right" | "middle" | "back" | "forward";
