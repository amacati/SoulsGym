from soulsgym.core.game_bridge import Button, Gamepad
from soulsgym.core.game_input import gamepad


def test_gamepad():
    assert gamepad([]) == Gamepad()
    expected = Gamepad(buttons=Button.B, left_x=32767, left_y=32767)
    assert gamepad(["forward", "right", "roll"]) == expected
    assert gamepad(["forward", "right", "roll"], press=False) == Gamepad(left_x=32767, left_y=32767)
    assert gamepad(["heavyattack", "cameradown"]) == Gamepad(right_trigger=255, right_y=-32767)
    assert gamepad(["parry"], press=False) == Gamepad()
