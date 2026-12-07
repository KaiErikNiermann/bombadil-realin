"""Pointer input through the X server's XTest extension.

Events injected here enter the X server exactly where a physical mouse's events would, so the
browser receives them through its normal platform input path (Ozone X11 / XInput2): the
browser, not the caller, decides click counts, hover transitions and timing.
"""

from __future__ import annotations

import logging
from dataclasses import dataclass, field
from typing import Literal

from Xlib import X, display
from Xlib.ext import xtest

log = logging.getLogger(__name__)

CdpButton = Literal["none", "left", "middle", "right", "back", "forward"]

# X core button numbers: 1 left, 2 middle, 3 right, 8 back, 9 forward.
_BUTTONS: dict[str, int] = {"left": 1, "middle": 2, "right": 3, "back": 8, "forward": 9}


@dataclass
class XPointer:
    """Injects pointer motion and button events into one X display."""

    display_name: str
    _dpy: display.Display = field(init=False, repr=False)
    position: tuple[int, int] | None = field(init=False, default=None)

    def __post_init__(self) -> None:
        self._dpy = display.Display(self.display_name)
        if not self._dpy.has_extension("XTEST"):
            msg = f"X display {self.display_name} has no XTEST extension"
            raise RuntimeError(msg)

    def move(self, x: int, y: int) -> bool:
        """Warp the pointer to screen pixel ``(x, y)``; returns whether it moved."""
        if self.position == (x, y):
            return False
        xtest.fake_input(self._dpy, X.MotionNotify, x=x, y=y)
        self._dpy.sync()
        self.position = (x, y)
        return True

    def button(self, button: str, *, down: bool) -> None:
        """Press or release a CDP-named mouse button at the current position."""
        number = _BUTTONS.get(button)
        if number is None:
            msg = f"unsupported button {button!r}"
            raise ValueError(msg)
        xtest.fake_input(self._dpy, X.ButtonPress if down else X.ButtonRelease, number)
        self._dpy.sync()

    def close(self) -> None:
        self._dpy.close()
