# Game bridge DLL
The DLL that controls the Souls games from inside their process. See `src/lib.rs` for how it works.

## Build

Build the DLL with the `cargo-xwin` cross-compiler and copy it to the `_bin` folder. First install `cargo-xwin`:

```bash
rustup target add x86_64-pc-windows-msvc
cargo install cargo-xwin
```

Then build the DLL and copy it to `_bin`:

```bash
cargo xwin build --release --target "x86_64-pc-windows-msvc"
cp "target/x86_64-pc-windows-msvc/release/game_bridge.dll" ../_bin/game_bridge.dll
```
