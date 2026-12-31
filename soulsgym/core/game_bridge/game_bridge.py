"""Bridge to the DLL that controls the game from inside its process.

The DLL loads as a ``dinput8.dll`` proxy at game launch. :func:`~soulsgym.core.launcher.launch_game`
installs the proxy and launches the game with it. Loading at startup is required for two reasons:
first, we must take out the game's anti-tamper before the full game launches, and second we need to
register our virtual gamepad at startup.

Commands are sent over TCP. The bridge is a singleton, because the DLL only accepts one client at a
time.
"""

import socket
import struct
import time
from enum import IntFlag
from typing import NamedTuple

from soulsgym.core.utils import Singleton
from soulsgym.exception import InjectionFailure


class Button(IntFlag):
    """Gamepad buttons in XInput ``XINPUT_GAMEPAD`` layout. Combine them with ``|``."""

    DPAD_UP = 0x0001
    DPAD_DOWN = 0x0002
    DPAD_LEFT = 0x0004
    DPAD_RIGHT = 0x0008
    START = 0x0010
    BACK = 0x0020
    LEFT_THUMB = 0x0040
    RIGHT_THUMB = 0x0080
    LEFT_SHOULDER = 0x0100
    RIGHT_SHOULDER = 0x0200
    A = 0x1000
    B = 0x2000
    X = 0x4000
    Y = 0x8000


class Gamepad(NamedTuple):
    """Controller state in XInput ``XINPUT_GAMEPAD`` layout.

    Attributes:
        buttons: Pressed buttons, see :class:`Button`.
        left_trigger: Left trigger in [0, 255].
        right_trigger: Right trigger in [0, 255].
        left_x: Left stick x axis in [-32768, 32767].
        left_y: Left stick y axis in [-32768, 32767].
        right_x: Right stick x axis in [-32768, 32767].
        right_y: Right stick y axis in [-32768, 32767].
    """

    buttons: int = 0
    left_trigger: int = 0
    right_trigger: int = 0
    left_x: int = 0
    left_y: int = 0
    right_x: int = 0
    right_y: int = 0

    struct_format = "HBBhhhh"


class GameBridge(metaclass=Singleton):
    """Control the game through the game bridge DLL."""

    protocol_version = 1
    """Game bridge protocol version. The DLL must match this version."""

    def __init__(self, port: int = 51285, timeout: float = 60):
        """Connect to the DLL.

        Args:
            port: Port the DLL listens on. Must match the settings in the DLL.
            timeout: Time limit for responses in seconds, including the initial connection.

        Raises:
            InjectionFailure: The control port did not open in time, the DLL is outdated, or it
                reported a failure.
        """
        self._step_mode = False
        deadline = time.monotonic() + timeout
        while True:
            try:
                self.sock = socket.create_connection(("127.0.0.1", port), timeout=timeout)
                break
            except ConnectionRefusedError:
                if time.monotonic() > deadline:
                    raise InjectionFailure(
                        "Game bridge control port is not open. Use launch_game to launch the game "
                        "with the bridge."
                    )
                time.sleep(0.5)
        # Disable batched sending for better latency
        self.sock.setsockopt(socket.IPPROTO_TCP, socket.TCP_NODELAY, 1)
        version, length = struct.unpack("<II", self.sock.recv(8, socket.MSG_WAITALL))
        if version != self.protocol_version:
            raise InjectionFailure(
                f"Game bridge DLL has protocol version {version}, expected "
                f"{self.protocol_version}. Restart the game with launch_game to install the "
                "current DLL."
            )
        if length:
            msg = self.sock.recv(length, socket.MSG_WAITALL).decode()
            raise InjectionFailure(f"Game bridge loaded but failed to install: {msg}")

    @property
    def step_mode(self) -> bool:
        """Advance the game in ticks through :meth:`step`."""
        return self._step_mode

    @step_mode.setter
    def step_mode(self, enabled: bool):
        self.sock.sendall(struct.pack("<BB", 0, enabled))
        self._recv_ticks()  # Wait for the DLL to confirm the change
        self._step_mode = enabled

    def step(self, ticks: int, gamepad: Gamepad = Gamepad(), render: bool = True) -> int:
        """Advance the game by exactly ``ticks`` ticks in step mode.

        The game uses ``gamepad`` as the control input for all ticks. Only the last tick is rendered
        if ``render`` is ``True``. Otherwise we render every 60th tick to periodically release the
        game's draw data.

        Args:
            ticks: Number of ticks to run.
            gamepad: The controller state for these ticks.
            render: Whether to render the last tick.

        Returns:
            The number of ticks the game ran since the DLL loaded.
        """
        assert self.step_mode, "The game only steps in step mode"
        assert ticks > 0, "A step takes at least one tick"
        self.sock.sendall(struct.pack(f"<BI{Gamepad.struct_format}B", 1, ticks, *gamepad, render))
        return self._recv_ticks()

    def call(self, function: int, *args: int) -> int:
        """Call a game function on the game's main thread.

        Note:
            Game must be in step mode.

        Args:
            function: Address of the function.
            args: Up to four integer or pointer arguments.

        Returns:
            The function's return value.
        """
        assert len(args) <= 4, "Calls take at most four arguments"
        self.sock.sendall(struct.pack("<B5Q", 2, function, *args, *[0] * (4 - len(args))))
        return struct.unpack("<Q", self.sock.recv(8, socket.MSG_WAITALL))[0]

    def _recv_ticks(self) -> int:
        """Receive the ticks the game has advanced."""
        return struct.unpack("<Q", self.sock.recv(8, socket.MSG_WAITALL))[0]
