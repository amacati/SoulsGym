"""The ``game_input`` module maps player actions to the state of the virtual gamepad.

Assumes the default controller layout for all games.
"""

from typing import Iterable

from soulsgym.core.game_bridge import Button, Gamepad


def gamepad(actions: Iterable[str], press: bool = True) -> Gamepad:
    """Assemble the gamepad state that performs a set of actions.

    The games only register buttons and triggers on a fresh press. To repeat such an action, release
    it in between with ``press=False``.

    Args:
        actions: Names of the actions.
        press: Whether to press buttons and triggers. The sticks move regardless.

    Returns:
        The gamepad state.
    """
    states = {
        "roll": Gamepad(buttons=Button.B),
        "lightattack": Gamepad(buttons=Button.RIGHT_SHOULDER),
        "useitem": Gamepad(buttons=Button.X),
        "lock_on": Gamepad(buttons=Button.RIGHT_THUMB),
        "interact": Gamepad(buttons=Button.A),
        "parry": Gamepad(left_trigger=255),
        "heavyattack": Gamepad(right_trigger=255),
        "forward": Gamepad(left_y=32767),
        "backward": Gamepad(left_y=-32767),
        "left": Gamepad(left_x=-32767),
        "right": Gamepad(left_x=32767),
        "cameraup": Gamepad(right_y=32767),
        "cameradown": Gamepad(right_y=-32767),
        "cameraleft": Gamepad(right_x=-32767),
        "cameraright": Gamepad(right_x=32767),
    }
    state = Gamepad(*map(sum, zip(*(states[action] for action in actions))))
    return state if press else state._replace(buttons=0, left_trigger=0, right_trigger=0)
