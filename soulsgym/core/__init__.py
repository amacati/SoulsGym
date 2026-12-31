"""The core module of ``soulsgym`` provides all necessary interfaces to the Dark Souls III process.

At the lowest level we directly read and write to the game memory with the :mod:`.game_memory`. This
layer is leveraged in the :mod:`soulsgym.games` module to provide an abstraction layer and allows us
to interact with the game as if we had access to the actual game properties.

While we can change the game memory, we cannot trigger actions directly in game. Instead, we control
the player with a virtual gamepad. The :mod:`.game_input` module maps actions to its state.

The :mod:`.launcher` module starts the game with a DLL that we load into its process. Through this
DLL, the :mod:`.game_bridge` module pauses the game, advances it in ticks and sets the gamepad.

In addition to the ground truth game states like the exact player coordinates etc., we also read out
the game's current frame with the :mod:`.game_window` module. It is a thin Python wrapper around
`pixel_forge <https://github.com/amacati/pixel_forge>`_, a Rust-based screenshot library leveraging
DirectX to enable fast and efficient screen capture.

The :mod:`.static` module offers several game related constants, lists and settings as dictionaries.
"""
