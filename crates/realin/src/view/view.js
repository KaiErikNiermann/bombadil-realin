// The run view's behaviour: the action list, and the selected action's screenshot with its input
// drawn over it, timeline and event table. The data is the JSON `realin view` puts in the page.
/* global attachZoomPan -- from the vendored zoom-and-pan script inlined before this one */
(() => {
  const SVG_NS = "http://www.w3.org/2000/svg";
  // The timeline's full height is the run's longest wait, but at least this many milliseconds,
  // so a run of quick waits does not look slow.
  const TIMELINE_FLOOR_MS = 20;
  const TIMELINE_WIDTH = 1000;
  const TIMELINE_HEIGHT = 100;
  // Radii of the marks, in the page's CSS pixels.
  const RADIUS = new Map([
    ["move", 2.5],
    ["press", 5],
    ["release", 8],
  ]);
  const AIM_RADIUS = 9;
  // How each pointer event type is drawn; any other type is drawn as a move.
  const MARK_OF = new Map([
    ["mousePressed", "press"],
    ["mouseReleased", "release"],
  ]);

  /** @param {string} id */
  function byId(id) {
    const element = document.querySelector(`#${id}`);
    if (!element) throw new Error(`the page has no #${id}`);
    return /** @type {HTMLElement} */ (element);
  }

  /**
   * @param {string} tag
   * @param {string} [className]
   * @param {string} [text]
   */
  function html(tag, className, text) {
    const element = document.createElement(tag);
    if (className) element.className = className;
    if (text !== undefined) element.textContent = text;
    return element;
  }

  /**
   * @param {string} tag
   * @param {Record<string, string | number>} attributes
   */
  function svg(tag, attributes) {
    const element = document.createElementNS(SVG_NS, tag);
    for (const [name, value] of Object.entries(attributes)) element.setAttribute(name, String(value));
    return element;
  }

  const data = JSON.parse(byId("run-data").textContent || "{}");
  /** @type {any[]} */
  const actions = data.actions;
  /** @type {Map<number, any[]>} */
  const eventsOf = new Map();
  for (const event of data.events) {
    if (event.action === null) continue;
    const list = eventsOf.get(event.action) ?? [];
    list.push(event);
    eventsOf.set(event.action, list);
  }
  const stateFiles = /** @type {(string | null)[]} */ (data.states);

  /** @param {number} seconds */
  function clock(seconds) {
    const minutes = Math.floor(seconds / 60);
    const rest = (seconds - minutes * 60).toFixed(3).padStart(6, "0");
    return `${String(minutes).padStart(2, "0")}:${rest}`;
  }

  /** @param {any} action */
  function problemsOf(action) {
    const events = eventsOf.get(action.index) ?? [];
    return {
      lost: events.filter((input) => input.delivered === false).length,
      fellBack: events.filter((input) => input.fellBack || input.error).length,
      clamped: events.filter((input) => input.clamped).length,
      violations: action.violations.length,
      longest: Math.max(0, ...events.map((input) => input.waitedMs ?? 0)),
    };
  }

  /** @param {ReturnType<typeof problemsOf>} p */
  function hasProblem(p) {
    return p.lost + p.fellBack + p.clamped + p.violations > 0;
  }

  const problems = actions.map((action) => problemsOf(action));

  // --- Header ---

  function renderHeader() {
    document.title = `${data.name} - realin`;
    byId("run-name").textContent = data.name;
    const lost = data.events.filter((/** @type {any} */ input) => input.delivered === false).length;
    const parts = [
      data.input ? `${data.input} route` : "route unknown",
      `${actions.length} actions`,
      `${data.events.length} input events`,
      lost > 0 ? `${lost} not seen by the page` : "",
      data.attribution === "estimated" ? "events matched to actions by time (an older run)" : "",
      data.exitCode === null || data.exitCode === undefined ? "" : `exit code ${data.exitCode}`,
    ];
    byId("run-meta").textContent = parts.filter(Boolean).join(" · ");
  }

  // --- Action list ---

  const list = byId("action-list");
  const filter = /** @type {HTMLInputElement} */ (byId("filter"));
  const problemsOnly = /** @type {HTMLInputElement} */ (byId("problems-only"));
  /** @type {HTMLElement[]} */
  const rows = [];
  let current = 0;
  let shot = "before";

  /**
   * @param {string} text
   * @param {string} [tone]
   * @param {string} [title]
   */
  function badge(text, tone, title) {
    const element = html("span", tone ? `badge is-${tone}` : "badge", text);
    if (title) element.title = title;
    return element;
  }

  function buildList() {
    for (const action of actions) {
      const row = html("li", "action-row");
      row.id = `action-${action.index}`;
      row.setAttribute("role", "option");
      row.setAttribute("aria-selected", "false");
      row.dataset.index = String(action.index);
      const label = html("span", "label", action.text);
      label.title = action.text;
      const badges = html("span", "badges");
      const p = problems[action.index];
      if (p.lost > 0) badges.append(badge(`${p.lost} lost`, "danger", "Events the page did not see in time"));
      if (p.fellBack > 0) badges.append(badge(`${p.fellBack} fell back`, "danger", "Events sent to Chrome over CDP instead"));
      if (p.violations > 0) badges.append(badge("violation", "warn", action.violations.join(", ")));
      const count = eventsOf.get(action.index)?.length ?? 0;
      if (count > 0) badges.append(badge(String(count), undefined, `${count} input events`));
      row.append(html("span", "index", String(action.index)), label, badges);
      rows.push(row);
    }
    list.append(...rows);
    list.addEventListener("click", (event) => {
      const row = /** @type {HTMLElement | null} */ (/** @type {Element} */ (event.target).closest(".action-row"));
      if (row?.dataset.index) select(Number(row.dataset.index));
    });
  }

  function applyFilter() {
    const needle = filter.value.trim().toLowerCase();
    let shown = 0;
    for (const action of actions) {
      const visible =
        (!needle || action.text.toLowerCase().includes(needle) || String(action.index) === needle) &&
        (!problemsOnly.checked || hasProblem(problems[action.index]));
      rows[action.index].hidden = !visible;
      if (visible) shown += 1;
    }
    byId("list-count").textContent =
      shown === actions.length ? `${actions.length} actions` : `${shown} of ${actions.length} actions`;
  }

  /** @param {number} step */
  function move(step) {
    const visible = rows.filter((row) => !row.hidden).map((row) => Number(row.dataset.index));
    if (visible.length === 0) return;
    const at = visible.indexOf(current);
    const next = at === -1 ? visible[0] : visible[Math.min(visible.length - 1, Math.max(0, at + step))];
    select(next);
  }

  // --- Selected action ---

  const image = /** @type {HTMLImageElement} */ (byId("shot"));
  const overlay = byId("overlay");
  const viewer = byId("viewer");
  const tableRows = byId("event-rows");

  /** @param {number} index */
  function select(index) {
    const row = rows.at(index);
    if (!row || index < 0) return;
    rows.at(current)?.setAttribute("aria-selected", "false");
    current = index;
    row.setAttribute("aria-selected", "true");
    row.scrollIntoView({ block: "nearest" });
    list.setAttribute("aria-activedescendant", row.id);
    history.replaceState(null, "", `#${index}`);
    renderDetail();
  }

  function renderDetail() {
    const action = actions.at(current);
    const events = eventsOf.get(current) ?? [];
    const p = problems.at(current);
    byId("action-title").textContent = `${current}  ${action.text}`;
    byId("action-meta").textContent = [
      `at ${clock(action.atS)}`,
      action.url ?? "",
      `${events.length} input events`,
      events.length > 0 ? `longest wait ${p.longest} ms` : "",
      p.violations > 0 ? `violated: ${action.violations.join(", ")}` : "",
    ]
      .filter(Boolean)
      .join(" · ");
    renderShot();
    renderOverlay(action, events);
    renderTable(events);
    renderCursor();
  }

  function renderShot() {
    const after = byId("shot-after");
    const hasAfter = Boolean(stateFiles.at(current + 1));
    after.toggleAttribute("disabled", !hasAfter);
    if (shot === "after" && !hasAfter) setShot("before");
    const file = stateFiles.at(shot === "after" ? current + 1 : current);
    const hasTrace = stateFiles.length > 0;
    viewer.hidden = !hasTrace;
    byId("no-shot").hidden = hasTrace;
    if (file && !image.src.endsWith(file)) image.src = file;
  }

  /** @param {string} which */
  function setShot(which) {
    shot = which;
    for (const button of document.querySelectorAll("[data-shot]")) {
      button.setAttribute("aria-checked", String(/** @type {HTMLElement} */ (button).dataset.shot === which));
    }
  }

  /** @param {any} event */
  function isLost(event) {
    return event.delivered === false || event.fellBack;
  }

  /** @param {any} event */
  function describe(event) {
    return [`event ${event.seq}`, event.type ?? event.method, cell.detail(event), cell.seen(event), cell.notes(event)]
      .filter(Boolean)
      .join(", ");
  }

  /**
   * @param {any} action
   * @param {any[]} events
   */
  function renderOverlay(action, events) {
    overlay.replaceChildren();
    overlay.setAttribute("viewBox", `0 0 ${data.width} ${data.height}`);
    for (const [x, y] of action.points) {
      const r = AIM_RADIUS;
      overlay.append(svg("path", { class: "mark-aim", d: `M${x - r} ${y}h${2 * r}M${x} ${y - r}v${2 * r}` }));
    }
    const pointer = events.filter((input) => input.x !== null && input.y !== null);
    if (pointer.length > 1) {
      const points = pointer.map((input) => `${input.x},${input.y}`).join(" ");
      overlay.append(svg("polyline", { class: "mark-halo", points }), svg("polyline", { class: "mark-path", points }));
    }
    for (const event of pointer) {
      const kind = MARK_OF.get(event.type) ?? "move";
      const mark = svg("circle", { class: `mark-${kind}`, cx: event.x, cy: event.y, r: RADIUS.get(kind) ?? 0 });
      mark.classList.toggle("is-lost", isLost(event));
      mark.dataset.seq = String(event.seq);
      const title = svg("title", {});
      title.textContent = describe(event);
      mark.append(title);
      overlay.append(mark);
    }
  }

  const cell = {
    /** @param {any} input */
    detail(input) {
      return [
        input.button && input.button !== "none" ? input.button : "",
        input.clickCount ? `clickCount ${input.clickCount}` : "",
        input.key === null ? "" : `key ${JSON.stringify(input.key)}`,
        input.text === null ? "" : `text ${JSON.stringify(input.text)}`,
        input.deltaX === null ? "" : `delta ${input.deltaX}, ${input.deltaY}`,
      ]
        .filter(Boolean)
        .join(" ");
    },
    /** @param {any} input */
    seen(input) {
      if (input.delivered === null) return "";
      return input.delivered ? "yes" : "no";
    },
    /** @param {any} input */
    notes(input) {
      return [
        input.clamped ? `clamped from ${input.clamped}` : "",
        input.swallowed ? "swallowed" : "",
        input.inserted === null ? "" : `inserted ${JSON.stringify(input.inserted)}`,
        input.fellBack ? "fell back to CDP" : "",
        input.error ? `error: ${input.error}` : "",
      ]
        .filter(Boolean)
        .join("; ");
    },
  };

  /** @param {any[]} events */
  function renderTable(events) {
    const start = events[0]?.t ?? 0;
    const made = events.map((input) => {
      const row = html("tr");
      row.dataset.seq = String(input.seq);
      const seen = html("td", "seen", cell.seen(input));
      seen.classList.toggle("is-lost", isLost(input));
      row.append(
        html("td", "num", String(input.seq)),
        html("td", "num", `+${((input.t - start) * 1000).toFixed(1)}`),
        html("td", undefined, input.type ?? input.method),
        html("td", "num", input.x === null ? "" : String(input.x)),
        html("td", "num", input.y === null ? "" : String(input.y)),
        html("td", "code", cell.detail(input)),
        seen,
        html("td", "num", input.waitedMs === null ? "" : String(input.waitedMs)),
        html("td", undefined, cell.notes(input)),
      );
      return row;
    });
    tableRows.replaceChildren(...made);
    byId("no-events").hidden = events.length > 0;
  }

  /**
   * Mark an event's row and its mark over the screenshot together.
   * @param {string | undefined} seq
   * @param {boolean} isOn
   */
  function highlight(seq, isOn) {
    if (seq === undefined) return;
    for (const element of document.querySelectorAll(`[data-seq="${CSS.escape(seq)}"]`)) {
      element.classList.toggle("is-hot", isOn);
    }
  }

  for (const target of [tableRows, overlay]) {
    target.addEventListener("pointerover", (event) => {
      const element = /** @type {HTMLElement | null} */ (/** @type {Element} */ (event.target).closest("[data-seq]"));
      highlight(element?.dataset.seq, true);
    });
    target.addEventListener("pointerout", (event) => {
      const element = /** @type {HTMLElement | null} */ (/** @type {Element} */ (event.target).closest("[data-seq]"));
      highlight(element?.dataset.seq, false);
    });
  }

  // --- Timeline ---

  const timeline = byId("timeline");
  const first = actions[0]?.atS ?? 0;
  const span = Math.max(1e-3, (actions.at(-1)?.atS ?? 0) - first);
  /** @param {number} at */
  const xOf = (at) => ((at - first) / span) * (TIMELINE_WIDTH - 2) + 1;

  function buildTimeline() {
    timeline.setAttribute("viewBox", `0 0 ${TIMELINE_WIDTH} ${TIMELINE_HEIGHT}`);
    timeline.setAttribute("preserveAspectRatio", "none");
    const width = Math.max(1, TIMELINE_WIDTH / Math.max(1, actions.length));
    const top = Math.max(TIMELINE_FLOOR_MS, ...problems.map((p) => p.longest));
    for (const action of actions) {
      const p = problems[action.index];
      if (!eventsOf.has(action.index) && p.violations === 0) continue;
      const height = Math.max(6, Math.sqrt(p.longest / top) * TIMELINE_HEIGHT);
      let tone = "";
      if (p.lost + p.fellBack > 0) tone = " is-lost";
      else if (p.violations > 0) tone = " is-violation";
      timeline.append(
        svg("rect", { class: `bar${tone}`, x: xOf(action.atS), y: TIMELINE_HEIGHT - height, width, height }),
      );
    }
    timeline.append(svg("rect", { class: "cursor", id: "cursor", x: 0, y: 0, width: 2, height: TIMELINE_HEIGHT }));
    timeline.addEventListener("click", (event) => {
      const box = timeline.getBoundingClientRect();
      const at = first + ((event.clientX - box.left) / box.width) * span;
      let best = actions.at(0);
      for (const action of actions) {
        if (Math.abs(action.atS - at) < Math.abs(best.atS - at)) best = action;
      }
      if (best) select(best.index);
    });
  }

  function renderCursor() {
    const x = xOf(actions.at(current).atS) - 1;
    byId("cursor").setAttribute("x", String(x));
  }

  // --- Controls ---

  function wireControls() {
    filter.addEventListener("input", applyFilter);
    problemsOnly.addEventListener("change", applyFilter);
    list.addEventListener("keydown", (event) => {
      const steps = { ArrowDown: 1, ArrowUp: -1, PageDown: 10, PageUp: -10, Home: -Infinity, End: Infinity };
      const step = steps[/** @type {keyof typeof steps} */ (event.key)];
      if (step === undefined) return;
      event.preventDefault();
      move(Number.isFinite(step) ? step : Math.sign(step) * actions.length);
    });
    for (const button of document.querySelectorAll("[data-shot]")) {
      button.addEventListener("click", () => {
        setShot(/** @type {HTMLElement} */ (button).dataset.shot ?? "before");
        renderShot();
      });
    }
    byId("theme").addEventListener("click", () => {
      const root = document.documentElement;
      const dark = root.dataset.theme
        ? root.dataset.theme === "dark"
        : matchMedia("(prefers-color-scheme: dark)").matches;
      root.dataset.theme = dark ? "light" : "dark";
      try {
        localStorage.setItem("realin-view-theme", root.dataset.theme);
      } catch {
        // Storage is off; the choice lasts until the page is closed.
      }
    });
  }

  function wireZoom() {
    if (typeof attachZoomPan !== "function" || stateFiles.length === 0) return;
    const readout = byId("zoom-readout");
    const zoom = attachZoomPan(viewer, {
      onZoom: (state) => {
        readout.textContent = `${Math.round(state.factor * 100)}%${state.isFit ? " fit" : ""}`;
      },
    });
    byId("fit").addEventListener("click", () => zoom.fit());
    byId("actual").addEventListener("click", () => zoom.zoomTo(1));
  }

  renderHeader();
  buildList();
  buildTimeline();
  wireControls();
  applyFilter();
  // `#12` in the address selects action 12, so a link can point at one.
  function selectFromHash() {
    const index = Number(location.hash.slice(1));
    select(Number.isSafeInteger(index) && index >= 0 && index < actions.length ? index : 0);
  }
  addEventListener("hashchange", selectFromHash);
  selectFromHash();
  wireZoom();
})();
