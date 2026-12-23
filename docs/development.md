# Development

## Layout

- `addons/main`: the CBA addon
  - `XEH_preStart.sqf`: connects a dedicated server to the voice server
  - `XEH_preInit.sqf`: settings, keys, passes, and the words to the program
  - `XEH_postInit.sqf`: the briefing list and dead players
- `rust/tfar/app`: the players' program
  - `bridge.rs`: TeamSpeak's end of TFAR's extension: the shared memory and its lock
  - `engine.rs`: voice servers, logging in, following the game
  - `keys.rs`, `settings.rs`, `page.html`: keys, settings, the window
- `rust/tfar/server`: the server program
  - `hall.rs`: who may do what: channels, rules, passes, kicks, bans
  - `run.rs`, `data.rs`, `panel.html`: keeping it running, `server.json`, the admin panel
  - `address.rs`: finding the public IP
- `rust/tfar/link`: what both share: messages, logging in, files, the web page's safety, the icon and the window
- `rust/tfar/ext`: used in two ways
  - The DLL for the Arma server: `game.rs`
  - With the feature `client`, a library for the players' program
    - `plugin`: the port of TFAR's TeamSpeak plugin (messages, state, who hears whom, rendering)
    - `dsp`: filters, compressor, radio effects and direction
    - `routing.rs`: who is sent whose voice
    - `voice.rs`, `devices.rs`: the connection, the microphone and the headphones
    - `sounds`: TFAR's radio sounds
- `rust/voice`: the voice stack from YARD (`proto`, `net`, `codec`, `server`, `client`)
- `tools/release.sh`: builds the zip for others. `tools/pbo.py` unpacks a `.pbo`, to look inside
- `workshop`: text and picture for a Steam Workshop page, which doesn't exist yet

The windows are plain web pages, which each program serves to its own PC only. There is no Node or npm.

## Building

You need [Rust](https://rustup.rs), [CMake](https://cmake.org), a C compiler and [HEMTT](https://hemtt.dev).

```sh
cd rust
cargo build --release -p tfar_voice_app --features bundled-opus
cargo build --release -p tfar_voice_server
```

The programs are then in `rust/target/release`. For the whole mod, run `tools/release.sh test` in Git Bash: it writes a zip to `.hemttout`.

On Windows without Visual Studio, use the `stable-x86_64-pc-windows-gnu` toolchain with a MinGW GCC such as [WinLibs](https://winlibs.com). Install GCC in a folder **without spaces** in its path: from `C:\Program Files` it can't find its own files. Programs built this way need nothing but Windows itself. Those built with Visual Studio need the Visual C++ Redistributable, unless you add `-C target-feature=+crt-static`.

### Trying it without disturbing your own

| Variable | What it does |
|---|---|
| `TFAR_VOICE_FOLDER` | Another folder for the players' program, and so another player |
| `TFAR_VOICE_SERVER_FOLDER` | Another folder for the files of the voice servers |
| `TFAR_VOICE_BRIDGE` | Another name for the shared memory, so that it doesn't answer your Arma |
| `TFAR_VOICE_BIND` | The address the voice server listens on. With `127.0.0.1`, Windows doesn't ask about the network |
| `TFAR_VOICE_LINK` | The line for a voice server on another computer |
| `TFAR_VOICE_LOG` | How much is logged, for example `debug` |

`test:tone` as a microphone and `test:meter` as headphones, in `settings.json`, work without any device.

## Tests

```sh
cd rust
cargo test --workspace --features tfar_voice_ext/bundled-opus
hemtt check   # in the repository's root: the addon's scripts
```

| Test | What it covers |
|---|---|
| `app/tests/evening.rs` | A whole evening with real connections: password, channel, briefing, mission, radio, moved by an admin, a second voice server, a restart |
| `app/tests/bridge.rs` | TFAR's end of the shared memory: late answers, a crash of Arma while it holds the lock, TeamSpeak in the way |
| `app/tests/addresses.rs` | Going on to the server's address in the house when the public one doesn't answer |
| `server/src/address.rs` | Finding the public IP: what counts as public, and answers that are broken, late or meant for others |
| `server/src/hall_tests.rs` | Who may do what: passwords, passes, bans, admins, several Arma servers, and that nobody listens to a mission from outside |
| `server/tests/program.rs` | The server program with real connections, and its page |
| `link/tests/goodbye.rs` | The programs' windows hear that the program ends, and close |
| `ext/tests/arma_server.rs` | The DLL in the Arma server |
| `ext/tests/briefing.rs` | Who is heard in the briefing |
| `ext/tests/relay.rs` | The voice server passes voice and messages from one player to another |
| `ext/tests/routing.rs` | Who is sent whose voice: short and long range, loudspeakers, changing frequency. Also 20,000 random situations: whoever the renderer makes audible has to be sent |
| `ext/src/devices.rs` | Microphones that come, go, or don't open, on a simulated PC |

They don't cover Arma itself, BattlEye, the microphone or the headphones. For those there is the [checklist](testing.md).

## Releasing

1. Set the version in `addons/main/script_version.hpp`, `addons/main/config.cpp`, `rust/Cargo.toml` and the download link at the top of `README.md`, and add it to `CHANGELOG.md`.
2. If anything about the connection changed, raise `PROTOCOL_VERSION` in `rust/voice/proto/src/lib.rs`, so that older versions are refused with a clear message.
3. Run the [tests](#tests). This also puts the new version into `rust/Cargo.lock`, without which the release script stops.
4. Commit and push. The release has to point to the source code its zip was built from, which the GPL asks for.
5. Run `tools/release.sh` in Git Bash. It builds without the folder names of your PC, checks that none are left, and writes the zip to `.hemttout`.
6. Publish the zip, as a pre-release until the [checklist](testing.md) has passed:

   ```sh
   v=2.0.1
   gh release create v$v .hemttout/tfar_voice_$v.zip -R R6BKK/tfar-voice --prerelease --title "TFAR Voice $v" --notes-file notes.md
   gh release edit v$v -R R6BKK/tfar-voice --prerelease=false --latest   # once it has passed
   ```

Every build gets a new signing key, named after the version. So never hand out two builds with the same version number: their keys would have the same file name, but not be the same.

## The original

To bring in changes from the original mod:

```sh
git remote add upstream https://github.com/Aniflexer/tfar-voice.git   # once
git fetch upstream
git merge upstream/main
```

Changes to the voice stack (`rust/voice`) and to the port of TFAR's plugin (`rust/tfar/ext/src/plugin`, `dsp`) usually merge well. The addon and the way players connect are different here, so expect conflicts there.
