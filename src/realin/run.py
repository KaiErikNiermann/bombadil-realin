"""Run one Bombadil test against headed Chrome on a private Xvfb display, through the proxy.

Both input modes use the same display, the same headed Chrome, the same proxy and the same
spec; the only difference is whether mouse events go to Chrome over CDP or through the X
server. Everything a run writes goes to ``$REALIN_ARTIFACTS/runs/<name>/``.
"""

from __future__ import annotations

import asyncio
import contextlib
import logging
import os
import shutil
import socket
import sys
from collections.abc import AsyncGenerator
from dataclasses import dataclass
from datetime import datetime
from pathlib import Path
from typing import Annotated

import aiohttp
import typer
from aiohttp import web

from realin.pages import pages_app
from realin.proxy import CdpProxy, InputMode, ProxyConfig

log = logging.getLogger(__name__)

REPO = Path(__file__).resolve().parents[2]
CHROME = shutil.which("google-chrome-stable") or shutil.which("chromium") or "chromium"


def artifacts_dir() -> Path:
    return Path(os.environ.get("REALIN_ARTIFACTS", REPO / ".artifacts"))


def free_port() -> int:
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        port: int = s.getsockname()[1]
        return port


@dataclass(frozen=True)
class RunSpec:
    page: str
    spec: Path
    mode: InputMode
    time_limit: str
    run_dir: Path
    width: int
    height: int
    exit_on_violation: bool


@contextlib.asynccontextmanager
async def xvfb(width: int, height: int) -> AsyncGenerator[str]:
    """Start a private Xvfb server and yield its display name."""
    read_fd, write_fd = os.pipe()
    proc = await asyncio.create_subprocess_exec(
        "Xvfb", "-displayfd", str(write_fd), "-screen", "0", f"{width}x{height}x24",
        "-nolisten", "tcp", "+extension", "XTEST",
        pass_fds=(write_fd,), stdout=asyncio.subprocess.DEVNULL, stderr=asyncio.subprocess.DEVNULL,
    )  # fmt: skip
    os.close(write_fd)
    try:
        number = (await asyncio.to_thread(os.read, read_fd, 16)).decode().strip()
        os.close(read_fd)
        if not number:
            msg = "Xvfb did not report a display number"
            raise RuntimeError(msg)
        yield f":{number}"
    finally:
        await _stop(proc)


async def _stop(proc: asyncio.subprocess.Process) -> None:
    if proc.returncode is None:
        proc.terminate()
        try:
            await asyncio.wait_for(proc.wait(), 5)
        except TimeoutError:
            proc.kill()
            await proc.wait()


@contextlib.asynccontextmanager
async def chrome(
    display: str, port: int, profile: Path, width: int, height: int
) -> AsyncGenerator[None]:
    """Start headed Chrome on ``display`` with remote debugging on ``port``."""
    env = {k: v for k, v in os.environ.items() if k not in {"WAYLAND_DISPLAY", "XDG_SESSION_TYPE"}}
    env["DISPLAY"] = display
    with (profile.parent / "chrome.log").open("wb") as chrome_log:
        proc = await asyncio.create_subprocess_exec(
            CHROME, f"--remote-debugging-port={port}", f"--user-data-dir={profile}",
            "--ozone-platform=x11", "--no-first-run", "--no-default-browser-check",
            "--disable-gpu", "--disable-features=Translate,MediaRouter",
            "--password-store=basic", "--kiosk", "--window-position=0,0",
            f"--window-size={width},{height}", "about:blank",
            env=env, stdout=asyncio.subprocess.DEVNULL, stderr=chrome_log,
        )  # fmt: skip
        try:
            await _wait_http(f"http://127.0.0.1:{port}/json/version")
            yield
        finally:
            await _stop(proc)


async def _wait_http(url: str, limit_s: float = 20) -> None:
    deadline = asyncio.get_running_loop().time() + limit_s
    async with aiohttp.ClientSession() as session:
        while True:
            with contextlib.suppress(aiohttp.ClientError):
                async with session.get(url) as resp:
                    if resp.status == 200:
                        return
            if asyncio.get_running_loop().time() > deadline:
                msg = f"{url} did not answer within {limit_s} s"
                raise TimeoutError(msg)
            await asyncio.sleep(0.1)


@contextlib.asynccontextmanager
async def serve(app: web.Application, port: int) -> AsyncGenerator[None]:
    runner = web.AppRunner(app)
    await runner.setup()
    await web.TCPSite(runner, "127.0.0.1", port).start()
    try:
        yield
    finally:
        await runner.cleanup()


async def run(rs: RunSpec) -> int:
    rs.run_dir.mkdir(parents=True, exist_ok=True)
    pages_port, chrome_port, proxy_port = free_port(), free_port(), free_port()
    async with (
        xvfb(rs.width, rs.height) as display,
        serve(pages_app(REPO / "pages", rs.run_dir / "page-events.jsonl"), pages_port),
        chrome(display, chrome_port, rs.run_dir / "profile", rs.width, rs.height),
    ):
        proxy = CdpProxy(
            ProxyConfig(f"127.0.0.1:{chrome_port}", rs.mode, display, rs.run_dir / "input.jsonl")
        )
        try:
            async with serve(proxy.app(), proxy_port):
                log.info("display %s, mode %s, run dir %s", display, rs.mode.value, rs.run_dir)
                return await _bombadil(rs, f"http://127.0.0.1:{pages_port}/{rs.page}", proxy_port)
        finally:
            proxy.close()


async def _bombadil(rs: RunSpec, url: str, proxy_port: int) -> int:
    args = [
        str(REPO / "node_modules/.bin/bombadil"), "browser", "test-external",
        "--remote-debugger", f"http://127.0.0.1:{proxy_port}", "--create-target",
        "--width", str(rs.width), "--height", str(rs.height),
        "--time-limit", rs.time_limit,
        "--output-path", str(rs.run_dir / "trace.bin"), "--output-path-overwrite",
        *(["--exit-on-violation"] if rs.exit_on_violation else []),
        url, str(rs.spec),
    ]  # fmt: skip
    proc = await asyncio.create_subprocess_exec(
        *args, stdout=asyncio.subprocess.PIPE, stderr=asyncio.subprocess.STDOUT
    )
    if proc.stdout is None:
        msg = "bombadil stdout was not captured"
        raise RuntimeError(msg)
    with (rs.run_dir / "bombadil.log").open("wb") as fh:
        async for line in proc.stdout:
            fh.write(line)
            sys.stdout.buffer.write(line)
            sys.stdout.flush()
    return await proc.wait()


cli = typer.Typer(add_completion=False, no_args_is_help=True)


@cli.command("run")
def run_cmd(  # noqa: PLR0913, PLR0917 - one parameter per CLI option
    page: Annotated[str, typer.Argument(help="Page path under pages/, e.g. probe.html")],
    spec: Annotated[Path, typer.Argument(help="Bombadil spec file", exists=True, dir_okay=False)],
    mode: Annotated[
        InputMode, typer.Option("--input", help="Route for mouse events")
    ] = InputMode.X11,
    time_limit: Annotated[str, typer.Option(help="Bombadil --time-limit, e.g. 90s, 5m")] = "60s",
    name: Annotated[str | None, typer.Option(help="Run folder name (default: timestamped)")] = None,
    width: int = 1024,
    height: int = 768,
    exit_on_violation: bool = False,
) -> None:
    """Run SPEC against PAGE with mouse input routed through CDP or the X server."""
    if not (100 <= width <= 4096 and 100 <= height <= 4096):
        raise typer.BadParameter(f"viewport {width}x{height} is outside 100..4096 pixels")
    stamp = datetime.now().strftime("%Y%m%d-%H%M%S")
    run_dir = artifacts_dir() / "runs" / (name or f"{stamp}-{Path(page).stem}-{mode.value}")
    logging.basicConfig(
        level=logging.INFO, format="%(asctime)s %(levelname)s %(name)s: %(message)s"
    )
    logging.getLogger("aiohttp.access").setLevel(logging.WARNING)
    rs = RunSpec(page, spec.resolve(), mode, time_limit, run_dir, width, height, exit_on_violation)
    code = asyncio.run(run(rs))
    typer.echo(f"run dir: {run_dir}")
    raise typer.Exit(code)


if __name__ == "__main__":
    cli()
