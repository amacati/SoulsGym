"""Launch the games with the game bridge.

The bridge has to load before the game's own code runs. We install it as ``dinput8.dll``, which the
games load at startup.

We also want to read the game's memory from Python. However, many Linux systems only let a process
read the memory of its own children. This is a problem, because we want to access them from outside.
Luckily, Steam runs the game in a container with its own user namespace, and our user owns this
namespace. This gives us the permission to read its memory. The game must therefore always launch
through Steam.
"""

import os
import platform
import subprocess
from pathlib import Path

from soulsgym.core import steam
from soulsgym.exception import InjectionFailure


def launch_game(app_id: int):
    """Install the game bridge and launch the game through Steam.

    This permanently changes the game's installation. The game starts without anti-cheat in offline
    mode. To revert it, delete ``dinput8.dll`` from the game folder and verify the files in Steam.

    Warning:
        The game must not be running yet.

    Args:
        app_id: The game's Steam app id.

    Raises:
        InjectionFailure: The installation failed.
    """
    game_dir = steam.install_dir(app_id) / "Game"
    try:
        _install_dll(app_id, game_dir)
        if (game_dir / "start_protected_game.exe").is_file():
            _replace_anti_cheat(game_dir)
    except (OSError, subprocess.SubprocessError) as e:
        raise InjectionFailure(f"Could not install the game bridge in {game_dir}: {e}") from e
    steam.launch(app_id)


def _install_dll(app_id: int, game_dir: Path):
    """Install the game bridge as ``dinput8.dll`` and place the original next to it."""
    if platform.system() == "Windows":
        original_dll = Path(os.environ["SystemRoot"]) / "System32/dinput8.dll"
    else:
        prefix = steam.steamapps(app_id) / f"compatdata/{app_id}"
        original_dll = _proton_dinput8(prefix)
        _set_dll_override(prefix, original_dll)
    bridge_dll = Path(__file__).parent / "game_bridge/_bin/game_bridge.dll"
    bridge_dll.copy(game_dir / "dinput8.dll")
    original_dll.copy(game_dir / "dinput8_hook.dll")


def _proton_dinput8(prefix: Path) -> Path:
    """Return the path of the ``dinput8.dll`` that a Proton prefix uses."""
    # The prefix links its system libraries to the Proton version the game runs with
    original_dll = (prefix / "pfx/drive_c/windows/system32/dinput8.dll").resolve()
    if not original_dll.is_file():
        raise InjectionFailure(f"No Proton prefix in {prefix}. Launch the game once through Steam.")
    return original_dll


def _set_dll_override(prefix: Path, original_dll: Path):
    """Make Wine load ``dinput8.dll`` from the game folder instead of its own version."""
    proton = next(p for p in original_dll.parents if (p / "proton").is_file()) / "proton"
    env = os.environ | {
        "STEAM_COMPAT_DATA_PATH": str(prefix),
        "STEAM_COMPAT_CLIENT_INSTALL_PATH": str(steam.steam_dir()),
    }
    reg = r"reg add HKCU\Software\Wine\DllOverrides /v dinput8 /d native,builtin /f".split()
    subprocess.run([proton, "runinprefix", *reg], env=env, check=True, timeout=60)


def _replace_anti_cheat(game_dir: Path):
    """Replace Elden Ring's anti-cheat launcher with the game, so Steam starts the game directly."""
    launcher = game_dir / "start_protected_game.exe"
    backup = game_dir / "start_protected_game.exe.bak"
    if not backup.exists():
        launcher.copy(backup)
    (game_dir / "eldenring.exe").copy(launcher)
