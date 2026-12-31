"""Game bridge module for controlling the game from inside its process.

The Souls games have no API, so we inject our own functions and hooks into the game with a
communication channel to the Python side of things. All these functions are bundled in a single
bridge. This bridge then gives us control over the game loop (i.e. advancing time by a single tick),
the game's input, game functions etc.

Note:
    The DLL is loaded as a ``dinput8.dll`` proxy. :func:`~soulsgym.core.launcher.launch_game`
    installs it and launches the game with it.

See :mod:`soulsgym.core.game_bridge.game_bridge` for details.
"""

from soulsgym.core.game_bridge.game_bridge import Button, GameBridge, Gamepad

__all__ = ["Button", "GameBridge", "Gamepad"]
