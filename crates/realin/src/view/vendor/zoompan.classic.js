// Zoom and pan for images (and anything drawn over them), with no dependencies. Vendored, as
// generated from its TypeScript source; only this header was changed.
//
// The idea that makes it small: zoom only changes the image's width (`--zp-w`), and panning is
// the view's own scroll. So scrollbars, keyboard scrolling, `scrollTo`, scroll restoration and
// side-by-side panes in lockstep all keep working, and any overlay laid out in the image's pixel
// space (an SVG with `viewBox="0 0 W H"`, or boxes positioned in % of the image) scales with it
// for free.
//
// Markup (class names are the contract; zoompan.css styles them):
//
//   <div class="zp-view" tabindex="0" aria-label="Scan, zoomable">
//     <div class="zp-stage">
//       <img class="zp-image" src="..." alt="...">
//       <svg viewBox="0 0 W H" class="zp-overlay">...</svg>      (optional, any number)
//     </div>
//   </div>
//
//   const zp = attachZoomPan([viewA, viewB], { onZoom: (s) => (readout.value = pct(s)) });
//   lockScroll([viewA, viewB]);          // side-by-side panes pan together
//   zp.fit(); zp.zoomTo(1); zp.zoomBy(2);
//
// Input:
//   wheel                  zooms about the pointer (wheel: "zoom", the default); with
//                          wheel: "scroll" it scrolls, and Ctrl/Cmd+wheel zooms. Trackpad pinch
//                          arrives as Ctrl+wheel, so it zooms in both modes.
//   drag                   middle button, or left button while Space is held over a view.
//   touch                  one finger pans, two fingers pinch-zoom about their midpoint.
//   double click / tap     toggles fit <-> 100% (or 2x when fit is already >= 100%) at the point.
//   keys (view focused)    + / - zoom about the centre, 0 fits, 1 is 100%; arrows and
//                          Page Up/Down scroll natively.
//
// Panning is not stopped at the image's edges (overscroll: "view", the default): the stage gets a
// margin of the view's size less `overscrollKeep` px on every side, so any edge of the image can
// be dragged across to the far side of the view, like an infinite canvas, and at least that strip
// stays in sight. A fit centres the image. overscroll: "none" stops panning at the edges.
const DEFAULTS = {
    min: 0.05,
    max: 32,
    wheel: "zoom",
    pixelatedFrom: 4,
    initial: "fit",
    doubleClick: true,
    overscroll: "view",
    overscrollKeep: 48,
};
// Per pixel of wheel delta: one ~100 px mouse notch is about 16%.
const WHEEL_RATE = 0.0015;
// Firefox reports mouse wheels in lines (deltaMode 1) and pages (2).
const LINE_PX = 33;
const PAGE_PX = 800;
const KEY_STEP = 1.25;
const NO_SPACE_TARGETS = "input, textarea, select, [contenteditable]:not([contenteditable='false'])";
// Space-to-pan is shared by every view on the page: armed while the pointer is over a view or
// focus is inside one, so Space keeps its normal meaning everywhere else.
const space = { isHeld: false, views: new Set(), hovered: null };
function spaceTarget() {
    const active = document.activeElement;
    const focused = active ? active.closest(".zp-view") : null;
    return space.hovered ?? (focused && space.views.has(focused) ? focused : null);
}
function setPanCursor(view, state) {
    if (state)
        view.dataset["pan"] = state;
    else
        delete view.dataset["pan"];
}
function refreshSpaceCursors() {
    for (const v of space.views)
        if (v.dataset["pan"] !== "drag")
            setPanCursor(v, space.isHeld ? "ready" : "");
}
function onSpaceDown(e) {
    if (e.code !== "Space" || !spaceTarget())
        return;
    if (e.target instanceof Element && e.target.closest(NO_SPACE_TARGETS))
        return;
    e.preventDefault(); // no page scroll, no activating a focused button
    if (e.repeat)
        return;
    space.isHeld = true;
    refreshSpaceCursors();
}
function onSpaceUp(e) {
    if (e.code !== "Space" || !space.isHeld)
        return;
    e.preventDefault();
    space.isHeld = false;
    refreshSpaceCursors();
}
function onBlur() {
    space.isHeld = false;
    refreshSpaceCursors();
}
function registerSpaceView(view) {
    if (space.views.size === 0) {
        document.addEventListener("keydown", onSpaceDown);
        document.addEventListener("keyup", onSpaceUp);
        globalThis.addEventListener("blur", onBlur);
    }
    space.views.add(view);
}
function unregisterSpaceView(view) {
    space.views.delete(view);
    if (space.hovered === view)
        space.hovered = null;
    if (space.views.size > 0)
        return;
    document.removeEventListener("keydown", onSpaceDown);
    document.removeEventListener("keyup", onSpaceUp);
    globalThis.removeEventListener("blur", onBlur);
}
const clamp = (v, lo, hi) => Math.min(hi, Math.max(lo, v));
function parts(view) {
    const stage = view.querySelector(":scope > .zp-stage");
    const img = stage?.querySelector(".zp-image");
    if (!stage || !img)
        throw new Error("zoompan: a .zp-view needs a .zp-stage holding an img.zp-image");
    return { stage, img };
}
function loaded(img) {
    if (img.complete && img.naturalWidth > 0)
        return Promise.resolve();
    return new Promise((resolve, reject) => {
        img.addEventListener("load", () => {
            resolve();
        }, { once: true });
        img.addEventListener("error", () => {
            reject(new Error(`zoompan: image failed to load: ${img.currentSrc || img.src}`));
        }, { once: true });
    });
}
const wheelPx = (e) => {
    if (e.deltaMode === WheelEvent.DOM_DELTA_LINE)
        return e.deltaY * LINE_PX;
    if (e.deltaMode === WheelEvent.DOM_DELTA_PAGE)
        return e.deltaY * PAGE_PX;
    return e.deltaY;
};
// Zoom state shared by a group of views (panes showing the same scene side by side).
function attachZoomPan(target, options = {}) {
    const opt = { ...DEFAULTS, ...options };
    const views = target instanceof HTMLElement ? [target] : [...target];
    const st = { factor: 1, isFit: opt.initial === "fit", isReady: false };
    const drag = { id: -1, x: 0, y: 0, view: null, left: 0, top: 0 };
    const touches = new Map();
    const pinch = { distance: 0, factor: 1 };
    const aborter = new AbortController();
    const on = { signal: aborter.signal };
    const report = () => {
        opt.onZoom?.({ factor: st.factor, isFit: st.isFit });
    };
    // Overscroll: the stage's margin on each side, from the view's size (px, so a view that takes
    // its height from its content is not turned into a size container).
    const setMargins = () => {
        if (opt.overscroll !== "view")
            return;
        for (const v of views) {
            v.style.setProperty("--zp-over-x", `${String(Math.max(0, v.clientWidth - opt.overscrollKeep))}px`);
            v.style.setProperty("--zp-over-y", `${String(Math.max(0, v.clientHeight - opt.overscrollKeep))}px`);
        }
    };
    // Put the image in the middle of each view's scroll range (a fit, a start at a fixed zoom).
    const centre = () => {
        for (const v of views) {
            v.scrollLeft = (v.scrollWidth - v.clientWidth) / 2;
            v.scrollTop = (v.scrollHeight - v.clientHeight) / 2;
        }
    };
    const fitFactor = () => Math.min(...views.map((v) => {
        const { img } = parts(v);
        return Math.min(v.clientWidth / img.naturalWidth, v.clientHeight / img.naturalHeight);
    }));
    // Resize every view's image to `factor`, keeping `anchor` over the same image point.
    function apply(factor, anchor) {
        if (!st.isReady)
            return;
        const f = clamp(factor, opt.min, opt.max);
        // The anchor lies in one view (the one under the pointer); every view keeps the point at
        // that same offset, so grouped panes stay aligned without waiting for lockScroll.
        const isUnderAnchor = (r) => !!anchor && anchor.x >= r.left && anchor.x <= r.right && anchor.y >= r.top && anchor.y <= r.bottom;
        const home = views.map((v) => v.getBoundingClientRect()).find((r) => isUnderAnchor(r)) ?? views[0]?.getBoundingClientRect();
        const before = views.map((v) => {
            const r = v.getBoundingClientRect();
            const s = parts(v).stage.getBoundingClientRect();
            const ax = anchor && home ? anchor.x - home.left : r.width / 2;
            const ay = anchor && home ? anchor.y - home.top : r.height / 2;
            return { ax, ay, fx: (r.left + ax - s.left) / s.width, fy: (r.top + ay - s.top) / s.height };
        });
        for (const v of views) {
            const { img } = parts(v);
            v.style.setProperty("--zp-w", `${String(img.naturalWidth * f)}px`);
            v.toggleAttribute("data-pixelated", opt.pixelatedFrom !== null && f >= opt.pixelatedFrom);
        }
        for (const [i, v] of views.entries()) {
            const b = before[i];
            if (!b)
                continue;
            const r = v.getBoundingClientRect();
            const s = parts(v).stage.getBoundingClientRect(); // forces layout at the new size
            v.scrollLeft += s.left + b.fx * s.width - (r.left + b.ax);
            v.scrollTop += s.top + b.fy * s.height - (r.top + b.ay);
        }
        st.factor = f;
        report();
    }
    const api = {
        get state() {
            return { factor: st.factor, isFit: st.isFit };
        },
        zoomTo(factor, anchor) {
            st.isFit = false;
            apply(factor, anchor);
        },
        zoomBy(ratio, anchor) {
            api.zoomTo(st.factor * ratio, anchor);
        },
        fit() {
            st.isFit = true;
            if (!st.isReady)
                return;
            apply(fitFactor());
            centre();
        },
        destroy() {
            aborter.abort();
            resize.disconnect();
            for (const v of views) {
                unregisterSpaceView(v);
                for (const p of ["--zp-w", "--zp-over-x", "--zp-over-y"])
                    v.style.removeProperty(p);
                for (const a of ["data-ready", "data-pan", "data-pixelated", "data-overscroll"])
                    v.removeAttribute(a);
            }
        },
    };
    const resize = new ResizeObserver(() => {
        setMargins();
        if (!st.isFit || !st.isReady)
            return;
        apply(fitFactor());
        centre();
    });
    function onWheel(e) {
        const isZoom = opt.wheel === "zoom" || e.ctrlKey || e.metaKey;
        if (!isZoom || !st.isReady)
            return;
        e.preventDefault(); // also stops Ctrl+wheel zooming the whole page
        api.zoomTo(st.factor * Math.exp(-wheelPx(e) * WHEEL_RATE), { x: e.clientX, y: e.clientY });
    }
    function startDrag(view, e) {
        view.setPointerCapture(e.pointerId);
        Object.assign(drag, { id: e.pointerId, x: e.clientX, y: e.clientY, view, left: view.scrollLeft, top: view.scrollTop });
        setPanCursor(view, "drag");
    }
    function pinchMetrics() {
        const [a, b] = touches.values();
        return a && b
            ? { distance: Math.hypot(a.x - b.x, a.y - b.y), mid: { x: (a.x + b.x) / 2, y: (a.y + b.y) / 2 } }
            : null;
    }
    function onPointerDown(view, e) {
        if (e.pointerType === "touch") {
            touches.set(e.pointerId, { x: e.clientX, y: e.clientY });
            const m = pinchMetrics();
            if (!m) {
                startDrag(view, e);
                return;
            }
            drag.id = -1; // the second finger turns a pan into a pinch
            Object.assign(pinch, { distance: m.distance, factor: st.factor });
            return;
        }
        if (!(e.button === 1 || (e.button === 0 && space.isHeld)))
            return;
        // Capture phase: overlays (annotation layers, sliders) never see a pan.
        e.preventDefault();
        e.stopPropagation();
        startDrag(view, e);
    }
    function onPointerMove(e) {
        if (touches.has(e.pointerId)) {
            touches.set(e.pointerId, { x: e.clientX, y: e.clientY });
            const m = touches.size === 2 ? pinchMetrics() : null;
            if (m && pinch.distance > 0) {
                api.zoomTo(pinch.factor * (m.distance / pinch.distance), m.mid);
                return;
            }
        }
        if (e.pointerId !== drag.id || !drag.view)
            return;
        drag.view.scrollLeft = drag.left - (e.clientX - drag.x);
        drag.view.scrollTop = drag.top - (e.clientY - drag.y);
    }
    function onPointerEnd(e) {
        touches.delete(e.pointerId);
        if (touches.size < 2)
            pinch.distance = 0;
        if (e.pointerId !== drag.id || !drag.view)
            return;
        // The release can carry the last position (Chromium sends no final move for a middle drag).
        if (e.type === "pointerup")
            onPointerMove(e);
        setPanCursor(drag.view, space.isHeld ? "ready" : "");
        drag.id = -1;
        drag.view = null;
    }
    function onDoubleClick(e) {
        if (!opt.doubleClick || !st.isReady)
            return;
        if (!st.isFit) {
            api.fit();
            return;
        }
        api.zoomTo(st.factor >= 1 ? 2 : 1, { x: e.clientX, y: e.clientY });
    }
    function onKey(e) {
        if (e.ctrlKey || e.metaKey || e.altKey || !st.isReady)
            return;
        const actions = {
            "+": () => {
                api.zoomBy(KEY_STEP);
            },
            "=": () => {
                api.zoomBy(KEY_STEP);
            },
            "-": () => {
                api.zoomBy(1 / KEY_STEP);
            },
            "0": () => {
                api.fit();
            },
            "1": () => {
                api.zoomTo(1);
            },
        };
        const act = actions[e.key];
        if (!act)
            return;
        e.preventDefault();
        act();
    }
    for (const v of views) {
        registerSpaceView(v);
        if (opt.overscroll === "view")
            v.toggleAttribute("data-overscroll", true);
        resize.observe(v);
        const { img } = parts(v);
        img.draggable = false;
        v.addEventListener("wheel", onWheel, { ...on, passive: false });
        v.addEventListener("pointerdown", (e) => {
            onPointerDown(v, e);
        }, { ...on, capture: true });
        v.addEventListener("pointermove", onPointerMove, on);
        for (const type of ["pointerup", "pointercancel"])
            v.addEventListener(type, onPointerEnd, on);
        // No middle-button autoscroll.
        v.addEventListener("mousedown", (e) => {
            if (e.button === 1)
                e.preventDefault();
        }, on);
        v.addEventListener("dblclick", onDoubleClick, on);
        v.addEventListener("keydown", onKey, on);
        v.addEventListener("pointerenter", () => {
            space.hovered = v;
        }, on);
        v.addEventListener("pointerleave", () => {
            if (space.hovered === v)
                space.hovered = null;
        }, on);
    }
    void Promise.all(views.map((v) => loaded(parts(v).img))).then(() => {
        if (aborter.signal.aborted)
            return;
        st.isReady = true;
        for (const v of views)
            v.toggleAttribute("data-ready", true);
        setMargins();
        const start = opt.initial === "fit" ? 1 : opt.initial;
        apply(st.isFit ? fitFactor() : start);
        if (opt.startScroll) {
            for (const v of views) {
                v.scrollLeft = opt.startScroll.left;
                v.scrollTop = opt.startScroll.top;
            }
        }
        else {
            centre();
        }
    });
    return api;
}
// Keep several scroll containers at the same scroll offset (compare panes). Returns an undo.
function lockScroll(views) {
    const aborter = new AbortController();
    for (const v of views) {
        v.addEventListener("scroll", () => {
            for (const w of views) {
                if (w === v || (w.scrollLeft === v.scrollLeft && w.scrollTop === v.scrollTop))
                    continue;
                w.scrollLeft = v.scrollLeft;
                w.scrollTop = v.scrollTop;
            }
        }, { signal: aborter.signal, passive: true });
    }
    return () => {
        aborter.abort();
    };
}
