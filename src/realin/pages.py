"""Serves the test pages and collects what they report about the events they received."""

from __future__ import annotations

from pathlib import Path

from aiohttp import web


def pages_app(pages_dir: Path, page_log: Path) -> web.Application:
    """Static files from ``pages_dir``; ``POST /log`` appends its body as one JSON line."""

    async def write_log(request: web.Request) -> web.Response:
        body = (await request.text()).strip()
        if body:
            with page_log.open("a", encoding="utf-8") as fh:
                fh.write(body.replace("\n", " ") + "\n")
        return web.Response(status=204)

    async def no_cache(_: web.Request, response: web.StreamResponse) -> None:
        response.headers["Cache-Control"] = "no-store"

    app = web.Application()
    app.on_response_prepare.append(no_cache)
    app.router.add_post("/log", write_log)
    app.router.add_static("/", pages_dir, show_index=True)
    return app
