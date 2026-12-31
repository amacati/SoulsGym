"""The ``soulsenv`` module provides the abstract base class for all ``soulsgym`` environments.

This :class:`~.SoulsEnv` class includes the general gym logic and defines abstract methods that all
environments have to implement.

In addition, we also provide a :class:`~.SoulsEnvDemo` base class for demo environments. In contrast
to the training environments, demos cover all phases of a boss fight and allow to demonstrate the
agent's abilities in a setting that is as close to the real game as possible.
"""

from __future__ import annotations

import logging
from abc import ABC, abstractmethod
from typing import TYPE_CHECKING, Any, ClassVar

import gymnasium
import numpy as np

from soulsgym.core.game_input import gamepad
from soulsgym.core.utils import wrap_to_pi
from soulsgym.exception import GameStateError, InvalidPlayerStateError, ResetNeeded
from soulsgym.games import game_factory

if TYPE_CHECKING:
    from soulsgym.envs.game_state import GameState

logger = logging.getLogger(__name__)


class SoulsEnv(gymnasium.Env, ABC):
    """Abstract base class for ``soulsgym`` environments.

    Each ``SoulsEnv`` initializes a :class:`.Game` interface to read from and write to the game. The
    game is paused between steps. Each :meth:`.SoulsEnv.step` advances the game by ``step_size``
    seconds of game time while the controller performs the chosen action if it is valid (see
    :meth:`.SoulsEnv.current_valid_actions`). Steps run as fast as the game can simulate and render
    only their last tick, or at normal game speed in ``realtime`` mode. The new game state is
    processed to update the internal game state. The environment tries to detect and recover from
    any unexpected errors.

    To solve any camera control issues we lock on to the boss at all times. For exceptions see
    :meth:`.SoulsEnv._lock_on`.

    Note:
        We deem it too complicated to learn from the image alone. The :class:`.GameWindow` class is
        however designed to provide this capability and the gym can easily be extended to yield
        image data as well.

    Warning:
        The target game has to be running at the initialization of :class:`SoulsEnv`.
    """

    metadata = {"render_modes": []}
    step_size = 0.1  # Seconds between each step
    # The following class variables have to be set by the child classes
    ENV_ID: ClassVar[str]
    BONFIRE: ClassVar[str]
    ARENA_LIM_LOW: ClassVar[list[float]]
    ARENA_LIM_HIGH: ClassVar[list[float]]

    def __init__(self, realtime: bool = False, skip_steps: bool = False):
        """Initialize the game interface, load the environment config and set the game properties.

        Args:
            realtime: Run the game at normal game speed and render every tick.
            skip_steps: Flag to skip steps while the player is disabled.
        """
        super().__init__()
        self.game = game_factory(self.game_id)
        self.game.realtime = realtime
        # Check if the player has loaded into the game
        if not self.game.is_ingame:
            logger.error("Player is not loaded into the game")
            raise GameStateError("Player is not loaded into the game")
        self.game.pause()
        # Initialize helper variables
        self._game_state: GameState = None
        self._is_init = False
        self.terminated = False
        self._skip_steps = skip_steps  # Flag to allow stepping while only one action is valid
        self._set_game_properties()
        logger.debug("Env init complete")

    @property
    @abstractmethod
    def game_id(self):
        """Every Souls game has to define the base game (e.g. DarkSoulsIII, EldenRing, ...)."""

    @abstractmethod
    def reset(self, seed: int | None = None, options: Any | None = None) -> tuple[dict, dict]:
        """Reset the environment to the beginning of an episode.

        Args:
            seed: Random seed. Required by gymnasium, but does not apply to SoulsGyms.
            options: Options argument required by gymnasium. Not used in SoulsGym.

        Returns:
            A tuple of the first game state and the info dict after the reset.
        """

    @staticmethod
    @abstractmethod
    def compute_reward(game_state: GameState, next_game_state: GameState) -> float:
        """Compute the reward from the current game state and the next game state.

        Args:
            game_state: The game state before the step.
            next_game_state: The game state after the step.

        Returns:
            The reward for the provided game states.
        """

    @property
    @abstractmethod
    def obs(self) -> Any:
        """Return the current observation of the environment."""

    @property
    @abstractmethod
    def info(self) -> dict:
        """Return the current info dict of the environment."""

    @abstractmethod
    def game_state(self) -> GameState:
        """Return the current game state of the environment."""

    def step(self, action: int) -> tuple[dict, float, bool, bool, dict[str, Any]]:
        """Perform a step forward in the environment with a given action.

        Each step advances the ingame time by `step_size` seconds. The game is paused before and
        after the step.

        Args:
            action: The action that is applied during this step.

        Returns:
            A tuple of the next game state, the reward, the terminated flag, the truncated flag, and
            an additional info dictionary.

        Raises:
            ResetNeeded: `step()` was called after the episode was already finished.
        """
        if self.terminated:
            logger.error("Environment step called after environment was terminated")
            raise ResetNeeded("Environment step called after environment was terminated")
        previous_game_state = self._game_state.copy()
        self._step(action)
        if self._skip_steps:  # Optional: Continue stepping until the player is no longer disabled
            while len(actions := self.current_valid_actions()) == 1 and not self.terminated:
                self._step(actions[0])  # Choose the only valid action
        reward = self.compute_reward(previous_game_state, self._game_state)
        return self.obs, reward, self.terminated, False, self.info

    def close(self):
        """Reset altered game properties, reload and resume the game."""
        # Restore game parameter defaults
        self.game.lock_on_bonus_range = 0
        self.game.los_lock_on_deactivate_time = 2
        self.game.allow_moves = True
        self.game.allow_attacks = True
        self.game.allow_hits = True
        self.game.allow_deaths = True
        self.game.allow_weapon_durability_dmg = True
        self.game.reload()
        self.game.resume()
        logger.debug("SoulsEnv close successful")

    def current_valid_actions(self) -> list[int]:
        """Get the set of currently valid actions.

        We have to ensure actions are only performed when possible. Since we do not have access to
        the disabled game flags for the player we measure the duration of the current animation and
        compare that to the experimentally determined timeframe for this animation during which the
        player is disabled.

        Returns:
            An array of integers containing the currently allowed actions.
        """
        if self._game_state is None:
            return []
        player_animation = self._game_state.player_animation
        durations = self.game.data.player_animations.get(
            player_animation, {"timings": [0.0, 0.0, 0.0]}
        )["timings"]
        current_duration = self._game_state.player_animation_duration
        player_sp = self._game_state.player_sp
        # Movement actions (duration index 2) do not require SP
        movement_ids = list(range(8)) if current_duration >= durations[2] else []
        # Roll actions (duration index 1) require SP > 0
        roll_ids = list(range(8, 16)) if player_sp > 0 and current_duration >= durations[1] else []
        # Hit actions and parry (duration index 0) require SP > 0
        attack_ids = [16, 17, 18] if player_sp > 0 and current_duration >= durations[0] else []
        # ID 19 (do nothing) is always a valid action
        movement_ids + roll_ids + attack_ids + [19]
        return movement_ids + roll_ids + attack_ids + [19]

    def seed(seed: Any) -> list[int]:
        """Set the random seed for the environment.

        Since we cannot control the randomness of the game and can't precisely control the game,
        loop, this function does not have any effect.

        Note:
            Setting the seed will **not** lead to reproducible results!

        Args:
            seed: Random seed.

        Returns:
            A list with 0 to comply with OpenAI's function signature.
        """
        logger.warning("Trying to set the seed, but SoulsGym can't control randomness in the game")
        return [0]

    def render(self):
        """Render the environment.

        This is a no-op since we can't render the environment and the game has to be open anyways.
        """
        logger.warning("Rendering the environment is useless, game has to be open anyways.")

    def _set_game_properties(self):
        """Set general game properties that help gym stability."""
        self.game.lock_on_bonus_range = 45  # Increase lock on range for bosses
        self.game.los_lock_on_deactivate_time = 99  # Increase line of sight lock on deactivate time
        self.game.last_bonfire = self.BONFIRE
        self.game.player_stats = self.game.data.player_stats[self.ENV_ID]
        self.game.allow_moves = True
        self.game.allow_attacks = True
        self.game.allow_hits = True
        self.game.allow_deaths = False
        self.game.allow_weapon_durability_dmg = False  # Weapons mustn't break during long sessions

    def _step(self, action: int):
        """Perform the actual step ingame.

        We omit actions that are currently invalid. If the player is disabled, the game queues
        actions and performs them as soon as the player is able to move. If an agent takes action 1
        during the first step while being disabled, it might be executed the next step even though
        the agent has chosen action 2 for the next step. In particular, roll and hit commands
        overwrite any normal movement.

        Args:
            action: The action that is applied during this step.
        """
        actions = self.game.data.actions[action] if action in self.current_valid_actions() else []
        actions = actions + self._lock_on()
        ticks = round(self.step_size * self.game.tick_rate)
        # Press buttons for a single tick. Rolls only start once the button is released
        self.game.step(1, gamepad(actions), render=False)
        self.game.step(ticks - 1, gamepad(actions, press=False))
        game_state = self.game_state()
        if not self._step_check(game_state):
            self._handle_critical_game_state(game_state)
            return
        self._update_game_state(game_state)
        self._step_hook()

    def _step_hook(self):
        """Reset player and boss HP after a step has been made.

        Overwriting this hook in :class:`.SoulsEnvDemo` allows demos to skip the HP replenishment
        step for an unmodified episode.
        """
        self.game.reset_player_hp()
        self.game.reset_boss_hp(self.ENV_ID)

    def _step_check(self, game_state: GameState) -> bool:
        """Check if game and player state are within expected values.

        Args:
            game_state: The current game state.

        Returns:
            True if the check passed, else False.

        Raises:
            InvalidPlayerStateError: Player state is outside of expected values.
        """
        if game_state.player_hp == 0:
            logger.error("_step_check: Player HP is 0")
            logger.error(game_state)
            raise InvalidPlayerStateError("Player HP is 0")
        # Check if player is inside the borders of the arena
        coords = zip(self.ARENA_LIM_LOW, self.game.player_pose[:2], self.ARENA_LIM_HIGH)
        if not all(low < pos < high for low, pos, high in coords):
            logger.error("_step_check: Player outside of arena bounds")
            logger.error(game_state)
            raise InvalidPlayerStateError("Player outside of arena bounds")
        # Critical animations need special recovery routines
        if game_state.player_animation in self.game.data.critical_player_animations:
            return False
        # Fall detection by lower state space bound on z coordinate
        if self.ARENA_LIM_LOW[2] > game_state.player_pose[2]:
            return False
        # Unknown player animation. Shouldn't happen, add animation to tables!
        if game_state.player_animation not in self.game.data.player_animations:
            logger.warning(f"_step: Unknown player animation {game_state.player_animation}")
        if game_state.boss_animation not in self.game.data.boss_animations[self.ENV_ID]["all"]:
            logger.warning(f"_step: Unknown boss animation {game_state.boss_animation}")
        return True

    def _update_game_state(self, game_state: GameState):
        """Update the internal game state.

        Args:
            game_state: The current game state.

        Raises:
            ResetNeeded: Tried to update before resetting the environment first.
        """
        if self._game_state is None or self.terminated:
            logger.error("_update_game_state: SoulsEnv.step() called before reset")
            raise ResetNeeded("SoulsEnv.step() called before reset")
        self._update_animation_durations(game_state)
        player_hp, boss_hp = self._game_state.player_hp, self._game_state.boss_hp
        self._game_state = game_state
        self._game_state.player_hp -= game_state.player_max_hp - player_hp
        self._game_state.boss_hp -= game_state.boss_max_hp - boss_hp
        if self._game_state.player_hp < 0:
            self._game_state.player_hp = 0
        if self._game_state.boss_hp < 0:
            self._game_state.boss_hp = 0
        self.terminated = self._game_state.player_hp == 0 or self._game_state.boss_hp == 0

    def _update_animation_durations(self, game_state: GameState):
        """Count how long the current animations have been running, in full steps."""
        game_state.player_animation_duration = game_state.boss_animation_duration = self.step_size
        if game_state.player_animation == self._game_state.player_animation:
            game_state.player_animation_duration += self._game_state.player_animation_duration
        if game_state.boss_animation == self._game_state.boss_animation:
            game_state.boss_animation_duration += self._game_state.boss_animation_duration

    def _handle_critical_game_state(self, game_state: GameState):
        """Handle critical game states.

        Args:
            game_state: The critical game state.
        """
        # Player is falling. Set player log HP to 0 and eagerly reset to prevent reload
        if game_state.player_pose[2] < self.ARENA_LIM_LOW[2]:
            game_state.player_hp = 0
            self._update_game_state(game_state)
            self.game.reset_player_hp()
            self.game.reset_boss_hp(self.ENV_ID)
            self.game.player_pose = self.game.data.coordinates[self.ENV_ID]["player_init_pose"]
        if game_state.player_animation in self.game.data.critical_player_animations:
            game_state.player_hp = 0
            self._update_game_state(game_state)

    def _lock_on(self, target_pose: np.ndarray | None = None) -> list[str]:
        """Compute the actions that turn the camera towards the boss and press lock on.

        If the optional target pose is given, the camera is instead oriented towards the coordinates
        of the target pose. If the lock on attempt fails the camera is still oriented towards the
        target pose. This way we imitate a lock on even if we can't actually establish lock on.

        Note:
            Lock on is disabled during the *ThrowAtk* and *ThrowDef* player animations because it is
            disabled on the game side for these animations.

        Args:
            target_pose: The target pose towards which the camera should be oriented from its
                current position.

        Returns:
            The actions for the next step. Empty if the player is already locked on.
        """
        if self.game.lock_on or self.game.player_animation in ("ThrowAtk", "ThrowDef"):
            return []
        cpose = self.game.camera_pose
        if target_pose is None:
            target_pose = getattr(self.game, self.ENV_ID + "_pose") - self.game.player_pose
        normal = target_pose[:3] / np.linalg.norm(target_pose[:3])
        if np.dot(cpose[3:], normal) > 0.8:
            return ["lock_on"]
        dz = cpose[5] - normal[2]  # Camera pose is [x, y, z, nx, ny, nz], we need nz
        normal_angle = np.arctan2(*normal[:2])
        d_angle = wrap_to_pi(np.arctan2(cpose[3], cpose[4]) - normal_angle)
        actions = []
        if abs(dz) > 0.3:
            actions.append("cameradown" if dz > 0 else "cameraup")
        if abs(d_angle) > 0.3:
            actions.append("cameraleft" if d_angle > 0 else "cameraright")
        return actions


class SoulsEnvDemo(SoulsEnv):
    """Demo class to show the performance of agents in the unaltered game.

    Demo envs do not reset the player and boss HP so that an episode resembles an actual boss fight.
    After a single episode, a hard reset of the game is necessary since either the player has died
    or the boss has been defeated.
    """

    def __init__(self, realtime: bool = True):
        """Initialize the demo environment.

        Args:
            realtime: Run the game at normal game speed and render every tick.
        """
        super().__init__(realtime)

    def _update_game_state(self, game_state: GameState):
        if self._game_state is None or self.terminated:
            logger.error("_update_game_state: SoulsEnv.step() called before reset")
            raise ResetNeeded("SoulsEnv.step() called before reset")
        self._update_animation_durations(game_state)
        self._game_state = game_state
        if self._game_state.player_hp < 0:
            self._game_state.player_hp = 0
        if self._game_state.boss_hp < 0:
            self._game_state.boss_hp = 0
        self.terminated = self._game_state.player_hp == 0 or self._game_state.boss_hp == 0

    def _step_hook(self):
        """Omit HP replenishment steps to allow player and boss HP drop."""

    def _set_game_properties(self):
        """Enable player and boss deaths."""
        super()._set_game_properties()
        self.game.allow_deaths = True

    def _step(self, action: int):
        """Continue the game after finishing the demo."""
        super()._step(action)
        if self.terminated:
            self.game.resume()

    def _step_check(self, game_state: GameState) -> bool:
        """Check if game and player state are within expected values.

        Overwrite player death as non-critical.

        Args:
            game_state: The current game state.

        Returns:
            True if the check passed, else False.

        Raises:
            InvalidPlayerStateError: Player state is outside of expected values.
        """
        if game_state.player_hp == 0:
            return True
        return super()._step_check(game_state)
