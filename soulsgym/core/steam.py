"""Locate Steam and its installed games on disk, and launch them."""

import platform
import re
import subprocess
from pathlib import Path


def steam_dir() -> Path:
    """Return the install folder of Steam."""
    match platform.system():
        case "Linux":
            return Path.home() / ".steam/root"
        case "Windows":
            import winreg  # Only exists on Windows

            with winreg.OpenKey(winreg.HKEY_CURRENT_USER, r"Software\Valve\Steam") as key:
                return Path(winreg.QueryValueEx(key, "SteamPath")[0])
    raise NotImplementedError(f"Steam directory not implemented for {platform.system()}.")


def steamapps(app_id: int) -> Path:
    """Return the steamapps folder of the Steam library that holds an app.

    Args:
        app_id: The app's Steam app id.

    Returns:
        The library's steamapps folder.

    Raises:
        FileNotFoundError: The app is not installed.
    """
    libraries = (steam_dir() / "steamapps/libraryfolders.vdf").read_text()
    for library in re.findall(r'"path"\s+"([^"]+)"', libraries):
        if (Path(library) / f"steamapps/appmanifest_{app_id}.acf").is_file():
            return Path(library) / "steamapps"
    raise FileNotFoundError(f"Steam app {app_id} is not installed")


def install_dir(app_id: int) -> Path:
    """Return the install folder of a Steam app.

    Args:
        app_id: The app's Steam app id.

    Returns:
        The app's install folder.
    """
    apps = steamapps(app_id)
    manifest = (apps / f"appmanifest_{app_id}.acf").read_text()
    return apps / "common" / re.search(r'"installdir"\s+"([^"]+)"', manifest).group(1)


def launch(app_id: int):
    """Launch an app through Steam.

    Args:
        app_id: The app's Steam app id.
    """
    steam_exe = steam_dir() / "steam.exe" if platform.system() == "Windows" else "steam"
    # A new session keeps the game alive when the terminal interrupts or closes our process
    subprocess.Popen(
        [steam_exe, "-applaunch", str(app_id)],
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
        start_new_session=True,
    )
