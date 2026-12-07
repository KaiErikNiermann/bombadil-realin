// realin's page probe, installed in every page session the proxy sees (proxy.rs, PROBE_SOURCE).
//
// 1. `__realinSeen` counts the trusted mouse, pointer, native-drag and key events that reached the
//    page, so the proxy knows when an injected event has arrived, and keeps the last mouse
//    event's client coordinates for calibration. `doc` changes on navigation.
// 2. `__realin` lets the page itself (a Bombadil custom action) ask for real input: each call
//    goes to the proxy over the `__realinBinding` CDP binding and resolves, with whether the page
//    saw the event, once the proxy has carried it out on the run's input route.
// 3. Posts to the event sink path (`/__realin/log`) with `navigator.sendBeacon` or `fetch` go over
//    the same binding, so the sink works whatever server the page comes from.
(() => {
  if (globalThis.__realinSeen) return;
  const seen = (globalThis.__realinSeen = {
    doc: Math.random().toString(36).slice(2), mousemove: 0, mousedown: 0, mouseup: 0,
    keydown: 0, keyup: 0, x: -1, y: -1,
  });
  // Each mouse event counts with its pointer event: a page that cancels the mouse's
  // pointerdown also cancels mousemove, mousedown and mouseup until the button is released,
  // but the pointer events still arrive.
  const counters = [["mousemove", "pointermove"], ["mousedown", "pointerdown"], ["mouseup", "pointerup"]];
  // During a native drag (selected text or a draggable element dragged) the page gets no
  // pointer or mouse events until the drag ends: each move arrives as `dragover` and the release
  // as `dragend`, so those count as the move and the release.
  const native = new Map([["mousemove", "dragover"], ["mouseup", "dragend"]]);
  for (const [type, pointer] of counters) {
    const count = (event) => {
      if (!event.isTrusted) return;
      Reflect.set(seen, type, Reflect.get(seen, type) + 1);
      seen.x = event.clientX;
      seen.y = event.clientY;
    };
    addEventListener(type, count, { capture: true });
    addEventListener(pointer, (event) => {
      if (event.pointerType === "mouse") count(event);
    }, { capture: true });
    const drag = native.get(type);
    if (drag) addEventListener(drag, count, { capture: true });
  }
  addEventListener("keydown", (event) => {
    if (event.isTrusted) seen.keydown += 1;
  }, { capture: true });
  addEventListener("keyup", (event) => {
    if (event.isTrusted) seen.keyup += 1;
  }, { capture: true });

  const binding = () => (typeof globalThis.__realinBinding === "function" ? globalThis.__realinBinding : null);
  const waiting = new Map();
  let seq = 0;
  const buttonBits = new Map([["left", 1], ["right", 2], ["middle", 4], ["back", 8], ["forward", 16]]);
  let held = 0;
  const heldButton = () => [...buttonBits].find(([, bit]) => held & bit)?.[0] ?? "none";
  const mouse = (type, x, y, button) => {
    const send = binding();
    if (!send) return Promise.reject(new Error("realin input is not available in this page"));
    const bit = buttonBits.get(button);
    if (button !== "none" && bit === undefined) return Promise.reject(new Error(`unknown button ${button}`));
    if (type === "mousePressed") held |= bit;
    else if (type === "mouseReleased") held &= ~bit;
    seq += 1;
    const n = seq;
    return new Promise((resolve) => {
      waiting.set(n, resolve);
      send(JSON.stringify({
        kind: "input", seq: n,
        params: { type, x, y, button, buttons: held, clickCount: type === "mouseMoved" ? 0 : 1 },
      }));
    });
  };
  Object.defineProperty(globalThis, "__realin", {
    value: Object.freeze({
      available: () => binding() !== null,
      move: (x, y) => mouse("mouseMoved", x, y, heldButton()),
      press: (x, y, button = "left") => mouse("mousePressed", x, y, button),
      release: (x, y, button = "left") => mouse("mouseReleased", x, y, button),
      // Called by the proxy once a request is carried out.
      _settle: (n, delivered) => {
        const resolve = waiting.get(n);
        waiting.delete(n);
        resolve?.(delivered);
      },
    }),
  });

  const SINK = "/__realin/log";
  const isSink = (url) => {
    try {
      return new URL(String(url), location.href).pathname === SINK;
    } catch {
      return false;
    }
  };
  const toBinding = (body) => {
    const send = binding();
    if (!send || typeof body !== "string") return false;
    send(JSON.stringify({ kind: "log", body }));
    return true;
  };
  if (typeof navigator.sendBeacon === "function") {
    const beacon = navigator.sendBeacon.bind(navigator);
    navigator.sendBeacon = (url, data) => (isSink(url) && toBinding(data)) || beacon(url, data);
  }
  const fetchOriginal = fetch.bind(globalThis);
  globalThis.fetch = (input, init) => {
    const url = input instanceof Request ? input.url : input;
    const isPost = String(init?.method ?? "GET").toUpperCase() === "POST";
    return isPost && isSink(url) && toBinding(init?.body)
      ? Promise.resolve(new Response(null, { status: 204 }))
      : fetchOriginal(input, init);
  };
})();
