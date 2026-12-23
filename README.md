# TFAR Voice

### [Download TFAR Voice 2.0.1](https://github.com/R6BKK/tfar-voice/releases/download/v2.0.1/tfar_voice_2.0.1.zip)

One zip for the server and every player. [How to install it](#quick-start) · [All versions](https://github.com/R6BKK/tfar-voice/releases)

Voice for your Arma 3 group before, during and after the mission, without TeamSpeak. Outside a mission you talk in channels, as in TeamSpeak. In a mission, [Task Force Arrowhead Radio](https://github.com/michail-nikolaev/task-force-arma-3-radio) (TFAR 1.0) decides whom you hear. It switches by itself.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/program-dark.png">
  <img alt="The program for players: four channels with the people in them, one of them talking" src="docs/images/program-light.png" width="720">
</picture>

This is a modified version of [Aniflexer/tfar-voice](https://github.com/Aniflexer/tfar-voice), which is built on [YARD](https://github.com/BrettMayson/yard). It is not affiliated with or endorsed by the YARD or TFAR teams.

> **Status: being tested.** The automated tests pass, but this version has not been played in a real mission yet. Go through the [test checklist](docs/testing.md) before you rely on it.

## What it does

- **Channels** before and after the mission, and while Arma is closed, loading or restarting.
- **Voice follows the game.** In the briefing you hear your own side or squad, in the mission TFAR takes over, and afterwards you are back in your channel. The dead talk only with the dead. Nothing reconnects in between.
- **It runs around the clock.** The voice server is a small program of its own, and keeps running when Arma restarts.
- **It knows your players.** Strangers need a password. Whoever has joined your Arma server is recognised by their Steam account, and can be kicked or banned.
- **An [admin panel](#admin-panel)** for you, and a smaller one for the admins you choose.
- **It is light.** About 20 MB of memory and 2 % of one processor core for players. With 200 simulated players, the server program used 35 MB and a third of one core.
- **TFAR stays unchanged**, with its radios, intercom, loudspeakers and effects.

## Quick start

You need a Windows server, [CBA A3](https://github.com/CBATeam/CBA_A3) and TFAR 1.0. Download the zip from the top of this page and unzip it. The server and every player need the **same version**.

### 1. Set up the server

1. Copy the `@tfar_voice` folder to the server and load it with `-mod=`, next to CBA and TFAR.
2. Copy the `.bikey` from the mod's `keys` folder to the server's own `keys` folder. Delete older `tfar_voice` keys there.
3. Open **UDP port 9987** in the server's firewall, and forward it on the router.
4. Start `TFAR Voice Server.exe` from the `@tfar_voice` folder. If Windows asks about the network, choose **Allow**. The [admin panel](#admin-panel) opens.
5. On the panel, enter a **password**. The server finds its public IP by itself and shows it at the top. If your IP changes often, enter a host name instead.

Arma servers on the same computer find the voice server by themselves.

### 2. Set up every player's PC

1. Add the `@tfar_voice` folder as a local mod in the Arma 3 launcher, and load it with CBA and TFAR.
2. Start `TFAR Voice.exe` from the same folder, before Arma. Windows may not know the program yet: choose **More info**, then **Run anyway**.
3. Under **Sound and keys**, check your microphone and headphones. Two keys can be set there:

   | Key | Set it? |
   |---|---|
   | Microphone off and on | Recommended |
   | Talk (push-to-talk) | Only if the microphone should open while you hold a key. Then you must |

4. Close TeamSpeak. Arma can only talk to one of the two.
5. Join the Arma server. The program finds its voice server by itself, and remembers it.

To talk before you were ever on the Arma server, enter the voice server's address and password under **Voice servers**.

Something doesn't work? See [Troubleshooting](docs/troubleshooting.md).

### BattlEye

Players' games load no extension except TFAR's own, so BattlEye can probably stay on. This is still being tested. If somebody has no voice with it, turn it off on the server (`BattlEye = 0;`) and in the launcher.

## Admin panel

A page for running the voice server. The **super admin**, whoever runs the server, opens it on the server. They can make players **admins**, who get an **Admin** tab in their own program.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/players-dark.png">
  <img alt="Part of the admin panel: the rules, and the players with buttons to mute, move, kick and ban them" src="docs/images/players-light.png" width="720">
</picture>

- **Open it:** click the blue microphone next to the clock on the server, or open `http://127.0.0.1:9988` there. It has no password, because it can only be opened on the server itself.
- **Make someone an admin:** click **Promote** next to them, or enter their Steam ID.

| | Super admin | Admins |
|---|---|---|
| Mute, move, kick and ban players | ✔ | ✔ |
| Gather everyone in one channel | ✔ | ✔ |
| Briefing by side, by squad, or in the channels | ✔ | ✔ |
| Keep everyone in the channels, even during a mission | ✔ | ✔ |
| Voice quality | ✔ | ✔ |
| Where everyone goes after a mission, and whether the dead hear the living | ✔ | – |
| Channels, password, address, admins | ✔ | – |

Admins can't undo what the super admin did, and can't mute, move, kick or ban each other. The [guide to the admin panel](docs/admin-panel.md) has the details.

## Documentation

| Page | For |
|---|---|
| [Players](docs/players.md) | The program, microphone and keys, who hears whom |
| [Server](docs/server.md) | Setup, several voice servers, bandwidth, updating |
| [Admin panel](docs/admin-panel.md) | Channels, rules, kicks and bans |
| [Troubleshooting](docs/troubleshooting.md) | When something doesn't work, and known problems |
| [Test checklist](docs/testing.md) | Trying a version in the game |
| [How it works](docs/how-it-works.md) | What happens behind the scenes |
| [Development](docs/development.md) | Building, tests, releases, updates from the original |
| [Changelog](CHANGELOG.md) | What changed in each version |

## Credits and license

- [TFAR Voice](https://github.com/Aniflexer/tfar-voice) by Aniflexer: the mod this version is based on. GNU GPL v3.
- [YARD](https://github.com/BrettMayson/yard) by BrettMayson: the voice stack. GNU GPL v3.
- [TFAR](https://github.com/michail-nikolaev/task-force-arma-3-radio) by Michail Nikolaev and the TFAR team: the plugin logic ported in `rust/tfar/ext`, its bridge to the game, and the radio sounds. Arma Public License Share Alike (APL-SA).
- [CBA A3](https://github.com/CBATeam/CBA_A3).
- The programs also contain [Opus](https://opus-codec.org) (BSD), the RNNoise port [nnnoiseless](https://github.com/jneem/nnnoiseless) (BSD) and the open source libraries listed in `rust/Cargo.lock`, under their own licenses.

The code is released under the GNU GPL v3, see [LICENSE](LICENSE). The parts adapted from TFAR (`rust/tfar/ext/src/plugin`, `rust/tfar/ext/src/dsp`, `rust/tfar/ext/sounds`, `rust/tfar/app/src/bridge.rs`) also remain under TFAR's APL-SA terms.
