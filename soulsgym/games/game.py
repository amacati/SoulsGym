"""The ``Game`` classes provide a Python interface for the game properties of the Souls games.

They abstract the memory manipulation into properties and functions that write into the appropriate
game memory addresses.

Note:
    The interface is essentially a wrapper around the :class:`.GameMemory`. As such it
    inherits the same cache restrictions. See :data:`.GameMemory.cache`,
    :meth:`.Game.clear_cache` and :meth:`.GameMemory.clear_cache` for more information.

Warning:
    While the game runs freely, race conditions with the main game loop *will* occur and overwrite
    values. Coordinates are most affected by this. Pause the game with :attr:`.Game.paused` for
    reliable writes.
"""

import math
import time
from abc import ABC, abstractmethod
from contextlib import contextmanager
from dataclasses import dataclass
from functools import cached_property
from typing import Any, Generator

from soulsgym.core.game_bridge import GameBridge, Gamepad
from soulsgym.core.game_memory import GameMemory
from soulsgym.core.game_window import GameWindow
from soulsgym.core.launcher import launch_game
from soulsgym.core.static import (
    actions,
    address_base_patterns,
    address_bases,
    addresses,
    bonfires,
    boss_animations,
    coordinates,
    critical_player_animations,
    functions,
    player_animations,
    player_stats,
)
from soulsgym.core.utils import get_pid


@dataclass
class StaticGameData:
    """A container for the static game data.

    Only loads the static data required for the specific game to not clutter the game interface.
    """

    actions: dict
    coordinates: dict
    player_animations: dict
    critical_player_animations: dict
    boss_animations: dict
    player_stats: dict
    bonfires: dict
    address_bases: dict
    addresses: dict
    address_base_patterns: dict
    functions: dict

    def __init__(self, game_id: str):
        """Load the static data for the specific game.

        Args:
            game_id: The game ID.
        """
        self.actions = actions[game_id]
        self.coordinates = coordinates[game_id]
        self.player_animations = player_animations[game_id]
        self.critical_player_animations = critical_player_animations[game_id]
        self.boss_animations = boss_animations[game_id]
        self.player_stats = player_stats[game_id]
        self.bonfires = bonfires[game_id]
        self.address_bases = address_bases[game_id]
        self.addresses = addresses[game_id]
        self.address_base_patterns = address_base_patterns[game_id]
        self.functions = functions[game_id]


class Game(ABC):
    """Base class for all game interfaces.

    The game interface exposes the game properties as class properties and methods. Almost all
    properties and methods write directly into the game memory. The only exception is the
    :attr:`~.Game.camera_pose`. We haven't found a method to directly manipulate the camera pose
    and instead turn the camera with the virtual gamepad.

    The game runs freely until :attr:`.Game.paused` is set. While paused, it only advances through
    :meth:`.Game.step`, and ignores mouse, keyboard and window focus.
    """

    tick_rate = 60  # Ticks per second of game time

    def __init__(self):
        """Launch the game if it is not running and connect to it."""
        super().__init__()
        self.data = StaticGameData(self.game_id)
        self.realtime = False
        self._next_tick = 0.0  # Wall clock time of the next realtime tick
        try:
            get_pid(self.process_name)
        except RuntimeError:
            launch_game(self.app_id)
        self._bridge = GameBridge()
        self.mem = GameMemory(self.game_id, self.process_name)
        self.mem.clear_cache()  # If the singleton already exists, clear the cache

    @cached_property
    def _game_window(self) -> GameWindow:
        """The screen capture. Starts on first use, because it needs an open game window."""
        return GameWindow(self.game_id)

    @property
    def paused(self) -> bool:
        """Whether the game is paused.

        While paused, the game only advances through :meth:`.Game.step` and :meth:`.Game.sleep`.
        """
        return self._bridge.step_mode

    @paused.setter
    def paused(self, flag: bool):
        self._bridge.step_mode = flag

    @contextmanager
    def _temporarily(self, **properties: Any) -> Generator[None]:
        """Set game properties within the context and restore them afterwards.

        Args:
            properties: Names and temporary values of the properties.
        """
        previous = {name: getattr(self, name) for name in properties}
        try:
            for name, value in properties.items():
                setattr(self, name, value)
            yield
        finally:
            for name, value in reversed(previous.items()):
                setattr(self, name, value)

    def step(self, ticks: int, gamepad: Gamepad = Gamepad(), render: bool = True):
        """Advance the paused game by exactly ``ticks`` ticks.

        Args:
            ticks: Number of ticks to run.
            gamepad: The gamepad state during these ticks.
            render: Whether to render the last tick. Realtime mode always renders every tick.
        """
        assert self.paused, "The game must be paused to step it"
        if not self.realtime:
            self._bridge.step(ticks, gamepad, render)
            return
        for _ in range(ticks):
            time.sleep(max(0.0, self._next_tick - time.monotonic()))
            self._next_tick = time.monotonic() + 1 / self.tick_rate
            self._bridge.step(1, gamepad)

    def sleep(self, t: float):
        """Continue the game for a specified time.

        Args:
            t: Game time in seconds. A paused game rounds it up to full ticks.
        """
        if self.paused:
            self.step(math.ceil(t * self.tick_rate))
            return
        time.sleep(t)

    @property
    @abstractmethod
    def app_id(self) -> int:
        """The game's Steam app id."""

    @property
    @abstractmethod
    def game_id(self) -> str:
        """The game ID.

        Returns:
            The game ID.
        """

    @property
    @abstractmethod
    def process_name(self) -> str:
        """The game process name.

        Returns:
            The game process name.
        """
