"""Utility module for ``soulsgym``."""

from __future__ import annotations

from threading import Lock
from typing import Any, Union
from weakref import WeakValueDictionary

import numpy as np
import psutil


def get_pid(process_name: str) -> int:
    """Get the ID of a process.

    Args:
        process_name: The name of the process.

    Returns:
        The process ID.

    Raises:
        RuntimeError: No process with name ``process_name`` currently open.
    """
    for proc in psutil.process_iter(["name"]):
        name = proc.info["name"]
        # Linux truncates the process name (comm) to 15 chars, e.g. "DarkSoulsIII.ex".
        if name == process_name or (len(name) == 15 and process_name.startswith(name)):
            return proc.pid
    raise RuntimeError(f"Process {process_name} not open")


def wrap_to_pi(x: Union[float, np.ndarray]) -> Union[float, np.ndarray]:
    """Wrap an angle into the interval of [-pi, pi].

    Args:
        x: Single angle or array of angles in radians.

    Returns:
        The wrapped angle.
    """
    return ((x + np.pi) % (2 * np.pi)) - np.pi


class Singleton(type):
    """Metaclass for singletons."""

    # Enables automatic __del__ call after all instances have gone out of scope
    # See https://stackoverflow.com/questions/43619748/destroying-a-singleton-object-in-python
    _instances = WeakValueDictionary()
    _lock = Lock()

    def __call__[T](cls: type[T], *args: Any, **kwargs: Any) -> T:
        """Create the class if no object is already instantiated, otherwise return the instance."""
        with Singleton._lock:
            if cls not in Singleton._instances:
                # This variable declaration is required to force a strong reference on the instance
                instance = type.__call__(cls, *args, **kwargs)
                Singleton._instances[cls] = instance
            return Singleton._instances[cls]
