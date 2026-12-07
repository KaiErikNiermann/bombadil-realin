"""A Chrome DevTools Protocol proxy that can reroute mouse input through the X server.

Bombadil drives the browser over CDP. This proxy sits between Bombadil and Chrome's remote
debugging port and forwards every message unchanged, except ``Input.dispatchMouseEvent`` in
``x11`` mode: those are carried out as XTest pointer events on the display Chrome runs on, and
answered once the page has seen the resulting DOM events. Bombadil's specs, properties,
traces and action generators stay as they are; only the input route changes.
"""

from __future__ import annotations

import asyncio
import contextlib
import json
import logging
import secrets
import time
from dataclasses import dataclass, field
from enum import StrEnum
from pathlib import Path
from typing import Any, TextIO

import aiohttp
from aiohttp import web
from aiohttp.typedefs import Handler

from realin.xinput import XPointer

log = logging.getLogger(__name__)

# CDP messages are external JSON; their shape is checked where it is read.
JsonObj = dict[str, Any]

# Installed in every document of every page session the proxy injects into. It counts trusted
# mouse events by type, so the proxy can tell when an injected event has reached the page, and
# keeps the last mousemove's client coordinates for calibration. `doc` changes on navigation.
PROBE_SOURCE = """
(() => {
  if (window.__realinSeen) return;
  const s = (window.__realinSeen = {
    doc: Math.random().toString(36).slice(2), mousemove: 0, mousedown: 0, mouseup: 0, x: -1, y: -1,
  });
  for (const type of ["mousemove", "mousedown", "mouseup"]) {
    addEventListener(type, (e) => {
      if (!e.isTrusted) return;
      s[type]++;
      s.x = e.clientX;
      s.y = e.clientY;
    }, { capture: true });
  }
})();
"""

WAIT_TIMEOUT_S = 2.0
CALIBRATION_POINT = (37, 41)
_PRIVATE_ID_BASE = 2_000_000_000


class InputMode(StrEnum):
    """How mouse events reach the browser."""

    CDP = "cdp"  # forwarded to Chrome unchanged
    X11 = "x11"  # injected through XTest on Chrome's display


@dataclass(frozen=True)
class Seen:
    """The page-side event counters read back from ``window.__realinSeen``."""

    doc: str
    mousemove: int
    mousedown: int
    mouseup: int
    x: float
    y: float


@dataclass
class ProxyConfig:
    upstream: str  # e.g. "127.0.0.1:9222"
    mode: InputMode
    display: str | None
    event_log: Path


@dataclass
class _SessionState:
    probe_installed: bool = False
    offset: tuple[float, float] | None = None


@dataclass
class Bridge:
    """One downstream (Bombadil) websocket joined to one upstream (Chrome) websocket."""

    proxy: CdpProxy
    down: web.WebSocketResponse
    up: aiohttp.ClientWebSocketResponse
    _pending: dict[int, asyncio.Future[JsonObj]] = field(
        default_factory=dict[int, "asyncio.Future[JsonObj]"]
    )
    _next_id: int = _PRIVATE_ID_BASE
    _inputs: asyncio.Queue[JsonObj] = field(default_factory=asyncio.Queue[JsonObj])
    _sessions: dict[str, _SessionState] = field(default_factory=dict[str, _SessionState])

    async def run(self) -> None:
        async with asyncio.TaskGroup() as tg:
            pumps = [
                tg.create_task(self._pump_up()),
                tg.create_task(self._pump_down()),
                tg.create_task(self._input_worker()),
            ]
            # Whichever side closes first ends the bridge.
            await asyncio.wait(pumps[:2], return_when=asyncio.FIRST_COMPLETED)
            for task in pumps:
                task.cancel()

    async def _pump_up(self) -> None:
        async for msg in self.up:
            if msg.type is not aiohttp.WSMsgType.TEXT:
                break
            data: JsonObj = json.loads(msg.data)
            fut = self._pending.pop(data.get("id", -1), None)
            if fut is not None:
                if not fut.done():
                    fut.set_result(data)
                continue
            await self.down.send_str(msg.data)

    async def _pump_down(self) -> None:
        async for msg in self.down:
            if msg.type is not aiohttp.WSMsgType.TEXT:
                break
            data: JsonObj = json.loads(msg.data)
            if data.get("method") == "Input.dispatchMouseEvent":
                await self._inputs.put(data)
            else:
                await self.up.send_str(msg.data)

    async def _input_worker(self) -> None:
        # One worker keeps input events in the order Bombadil sent them.
        while True:
            data = await self._inputs.get()
            try:
                await self._handle_mouse(data)
            except Exception:
                log.exception("mouse event failed; forwarding it to Chrome instead")
                await self.up.send_str(json.dumps(data))

    async def call(self, method: str, params: JsonObj, session_id: str | None) -> JsonObj:
        """Send the proxy's own CDP command upstream and wait for its reply."""
        self._next_id += 1
        msg: JsonObj = {"id": self._next_id, "method": method, "params": params}
        if session_id is not None:
            msg["sessionId"] = session_id
        fut: asyncio.Future[JsonObj] = asyncio.get_running_loop().create_future()
        self._pending[self._next_id] = fut
        await self.up.send_str(json.dumps(msg))
        reply = await asyncio.wait_for(fut, timeout=10)
        if "error" in reply:
            err = f"{method} failed: {reply['error']}"
            raise RuntimeError(err)
        result: JsonObj = reply.get("result", {})
        return result

    async def _seen(self, session_id: str | None) -> Seen | None:
        result = await self.call(
            "Runtime.evaluate",
            {"expression": "window.__realinSeen ?? null", "returnByValue": True},
            session_id,
        )
        value = result.get("result", {}).get("value")
        if not isinstance(value, dict):
            return None
        return Seen(**{k: value[k] for k in Seen.__dataclass_fields__})  # pyright: ignore[reportUnknownArgumentType]

    async def _session(self, session_id: str | None) -> _SessionState:
        state = self._sessions.setdefault(session_id or "", _SessionState())
        if not state.probe_installed:
            await self.call(
                "Page.addScriptToEvaluateOnNewDocument", {"source": PROBE_SOURCE}, session_id
            )
            await self.call("Runtime.evaluate", {"expression": PROBE_SOURCE}, session_id)
            state.probe_installed = True
        if state.offset is None:
            state.offset = await self._calibrate(session_id)
        return state

    async def _calibrate(self, session_id: str | None) -> tuple[float, float]:
        """Find the screen offset of the page's viewport from one injected pointer move."""
        pointer = self.proxy.require_pointer()
        before = await self._seen(session_id)
        sx, sy = CALIBRATION_POINT
        if not pointer.move(sx, sy):
            pointer.move(sx + 1, sy)
            sx += 1
        after = await self._wait(session_id, before, {"mousemove"})
        if after is None or before is None or after.mousemove == before.mousemove:
            log.warning("calibration saw no mousemove; assuming the viewport is at screen (0, 0)")
            return (0.0, 0.0)
        offset = (sx - after.x, sy - after.y)
        log.info("calibrated viewport offset %s", offset)
        self.proxy.write_event(
            {"kind": "calibration", "screen": [sx, sy], "client": [after.x, after.y]}
        )
        return offset

    async def _wait(
        self, session_id: str | None, before: Seen | None, types: set[str]
    ) -> Seen | None:
        """Poll the page until every event type in ``types`` was counted once more."""
        deadline = time.monotonic() + WAIT_TIMEOUT_S
        while True:
            now = await self._seen(session_id)
            if before is None or now is None or now.doc != before.doc:
                return now  # navigated or no probe: nothing left to wait for
            if all(getattr(now, t) > getattr(before, t) for t in types):
                return now
            if time.monotonic() > deadline:
                log.warning("timed out waiting for %s", sorted(types))
                return None
            await asyncio.sleep(0.005)

    async def _handle_mouse(self, data: JsonObj) -> None:
        params: JsonObj = data["params"]
        session_id: str | None = data.get("sessionId")
        event: JsonObj = {"kind": "cdp", "mode": self.proxy.config.mode.value, "params": params}
        if self.proxy.config.mode is InputMode.CDP or params["type"] == "mouseWheel":
            # Wheel events stay on CDP: their pixel deltas have no exact X button equivalent.
            self.proxy.write_event(event)
            await self.up.send_str(json.dumps(data))
            return

        pointer = self.proxy.require_pointer()
        state = await self._session(session_id)
        ox, oy = state.offset or (0.0, 0.0)
        sx, sy = round(params["x"] + ox), round(params["y"] + oy)
        started = time.monotonic()
        before = await self._seen(session_id)
        expect: set[str] = set()
        if pointer.move(sx, sy):
            expect.add("mousemove")
        button = params.get("button", "left")
        match params["type"]:
            case "mousePressed":
                # CDP states the click count; X has no such field, the server and Chrome count
                # presses close in time and place. A press with clickCount n is what a person
                # makes with n presses, so the first n - 1 are made as whole clicks first.
                for _ in range(int(params.get("clickCount", 1)) - 1):
                    before = await self._click(session_id, button, before, expect)
                    expect = set()
                pointer.button(button, down=True)
                expect.add("mousedown")
            case "mouseReleased":
                pointer.button(button, down=False)
                expect.add("mouseup")
            case _:
                pass
        after = await self._wait(session_id, before, expect) if expect else before
        event |= {
            "screen": [sx, sy],
            "waited_ms": round((time.monotonic() - started) * 1000, 1),
            "delivered": after is not None,
        }
        self.proxy.write_event(event)
        await self._reply(data, session_id)

    async def _click(
        self, session_id: str | None, button: str, before: Seen | None, expect: set[str]
    ) -> Seen | None:
        """Press and release ``button`` at the current position, waiting for the page each time."""
        pointer = self.proxy.require_pointer()
        pointer.button(button, down=True)
        pressed = await self._wait(session_id, before, expect | {"mousedown"})
        pointer.button(button, down=False)
        return await self._wait(session_id, pressed, {"mouseup"})

    async def _reply(self, data: JsonObj, session_id: str | None) -> None:
        reply: JsonObj = {"id": data["id"], "result": {}}
        if session_id is not None:
            reply["sessionId"] = session_id
        await self.down.send_str(json.dumps(reply))


LOCAL_HOSTNAMES = frozenset({"127.0.0.1", "localhost", "[::1]"})


@web.middleware
async def _local_clients_only(request: web.Request, handler: Handler) -> web.StreamResponse:
    """Refuse what Chrome's own debugging port refuses, since the proxy bypasses its checks.

    A non-local ``Host`` means DNS rebinding; an ``Origin`` header means a web page (browsers
    always send one on WebSocket upgrades, CDP clients such as Bombadil send none).
    """
    hostname = request.host.rsplit(":", 1)[0] if not request.host.endswith("]") else request.host
    if hostname not in LOCAL_HOSTNAMES:
        raise web.HTTPForbidden(text=f"Host {request.host!r} is not local")
    if "Origin" in request.headers:
        raise web.HTTPForbidden(text="requests from web pages are refused")
    return await handler(request)


@dataclass
class CdpProxy:
    config: ProxyConfig
    pointer: XPointer | None = None
    _log_file: TextIO = field(init=False)
    _t0: float = field(default_factory=time.monotonic)
    token: str = field(default_factory=lambda: secrets.token_hex(4))

    def __post_init__(self) -> None:
        if self.config.mode is InputMode.X11:
            if self.config.display is None:
                msg = "x11 input mode needs an X display"
                raise ValueError(msg)
            self.pointer = XPointer(self.config.display)
        self._log_file = self.config.event_log.open("a", encoding="utf-8")

    def require_pointer(self) -> XPointer:
        if self.pointer is None:
            msg = "X11 injection was asked for in cdp input mode"
            raise RuntimeError(msg)
        return self.pointer

    def write_event(self, event: JsonObj) -> None:
        event = {"t": round(time.monotonic() - self._t0, 4), **event}
        self._log_file.write(json.dumps(event) + "\n")
        self._log_file.flush()

    def close(self) -> None:
        self._log_file.close()
        if self.pointer is not None:
            self.pointer.close()

    def app(self) -> web.Application:
        app = web.Application(middlewares=[_local_clients_only])
        app.router.add_route("*", "/json{tail:.*}", self._http)
        app.router.add_get("/devtools/{tail:.*}", self._websocket)
        return app

    async def _http(self, request: web.Request) -> web.Response:
        url = f"http://{self.config.upstream}{request.path_qs}"
        async with (
            aiohttp.ClientSession() as session,
            session.request(request.method, url, data=await request.read()) as resp,
        ):
            body = (await resp.text()).replace(self.config.upstream, request.host)
            body = body.replace(
                self.config.upstream.replace("127.0.0.1", "localhost"), request.host
            )
            return web.Response(status=resp.status, text=body, content_type=resp.content_type)

    async def _websocket(self, request: web.Request) -> web.WebSocketResponse:
        down = web.WebSocketResponse(max_msg_size=0, autoping=True)
        await down.prepare(request)
        url = f"ws://{self.config.upstream}{request.path_qs}"
        async with (
            aiohttp.ClientSession() as session,
            session.ws_connect(url, max_msg_size=0) as up,
        ):
            log.info("bridging %s", request.path)
            await Bridge(self, down, up).run()
        with contextlib.suppress(Exception):
            await down.close()
        return down
