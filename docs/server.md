# For server admins

The voice server is the program **TFAR Voice Server.exe** in the mod's folder. It runs next to the Arma server, and keeps running when Arma restarts.

## Requirements

- A **Windows** server.
- [CBA A3](https://github.com/CBATeam/CBA_A3) and TFAR 1.0.
- One open **UDP port**: 9987, unless you change it.

## Setup

1. Download `tfar_voice_….zip` of the newest version from the [releases page](https://github.com/R6BKK/tfar-voice/releases) (not "Source code"), unzip it, and copy the `@tfar_voice` folder to the server.
2. Copy the `.bikey` from its `keys` folder to the server's own `keys` folder. Delete older `tfar_voice` keys there.
3. Add it to the startup line with `-mod=`, not `-serverMod`, because players need it too:

   ```
   "-mod=@CBA_A3;@TFAR;@tfar_voice"
   ```

4. Keep `verifySignatures = 2;` in the server config. It refuses players with unknown or changed mods.
5. Open UDP port 9987 in the Windows firewall and forward it on the router.
6. Start `TFAR Voice Server.exe`. If Windows asks about the network, choose **Allow**. Its [admin panel](admin-panel.md) opens.
7. On the panel, enter a password, and look at **Players reach it at**: the server finds its [public address](#the-public-address) by itself. Tick **Start with Windows**.

That's all. Arma servers on the same computer connect by themselves. If the program isn't running when an Arma server starts, the mod starts it.

**Start with Windows** means: as soon as you log in. If nobody logs in after a restart of the server, set the program up in Windows' Task Scheduler instead, with `--background` as its argument.

**A rented server without a desktop:** the mod starts the program, which needs no window to work. The settings are in `server.json`, see [Files](#files); edit it while the program isn't running.

### Check that it works

The panel shows your Arma server under **Arma servers**. On the server, `%LOCALAPPDATA%\Arma 3\tfar_voice_server.log` says:

```
connected to the voice server at 127.0.0.1:9987
```

Once a mission is loaded, the Arma server's `.rpt` file has the same line, after `[TFAR Voice]`.

## The public address

Players' programs learn from the Arma server where the voice server is. It uses the first of these it has:

1. What you enter on the admin panel.
2. **Public server address** in Arma, under **Options → Addon Options → Server → TFAR Voice**.
3. The public IP the program finds by itself. If the server is behind a router, it asks Cloudflare, or else Google, at the start and every half hour. They see that IP, and nothing else. If you entered an address, nobody is asked.

If your IP changes often, use a host name from a dynamic DNS service. Players who aren't in the game keep the last address they knew, and would have to join the Arma server once to learn the new one.

The program can't open the UDP port for you: that stays a job for the firewall and the router.

## Several servers

**Several Arma servers on one computer** share one voice server. Everyone meets in the same channels, but each mission has its own radio.

**An Arma server on another computer:** open **An Arma server on another computer** on the panel, and save the line you find there on that computer as `tfar_voice_link.txt` in `%LOCALAPPDATA%\Arma 3`. Keep the line to yourself: whoever has it can let anybody in.

**Several voice servers on one computer,** for groups that have nothing to do with each other: click **Another voice server on this computer** on the panel. It gets its own port, password, channels, admins and bans. Its Arma server has to know which one is meant: set **UDP port** in Arma under **Options → Addon Options → Server → TFAR Voice**. Each needs its own open port.

## Bandwidth

Every voice costs about 65 kbit/s of upload for each player who hears it, at the quality **High**. Measured with 200 players on one voice server:

| | Upload | Server program |
|---|---|---|
| Everyone in one channel, 3 talking | 38 Mbit/s | 26 % of one core, 30 MB |
| 10 channels, 2 talking in each | 25 Mbit/s | 25 % of one core, 31 MB |
| In a mission, 20 talking at once, everyone within earshot of 39 others | 55 Mbit/s | 35 % of one core, 35 MB |

No voice was lost, and all 200 could connect in the same moment. These were simulated players on one PC, without Arma running and without the internet in between.

A voice is only sent to those who could hear it. If upload is short, choose a lower **voice quality** on the panel, or use more channels.

## Files

`%LOCALAPPDATA%` belongs to the Windows user the server runs as.

| Where | What |
|---|---|
| `%LOCALAPPDATA%\TFAR Voice Server\main\server.json` | Settings, channels, admins, bans, and who was here |
| `%LOCALAPPDATA%\TFAR Voice Server\main\identity` | What players recognise the server by. If it is lost, they are asked whether they trust the server |
| `%LOCALAPPDATA%\TFAR Voice Server\main\log.txt` | The program's log |
| `%LOCALAPPDATA%\Arma 3\tfar_voice_server.log` | The log of the Arma server's side |

Back up the folder `main`, and you can move the voice server to another computer.

## Updating

**Coming from 1.1?** Version 2.0 works differently, so follow [Setup](#setup) from the start. Settings, admins and mutes aren't carried over.

1. Download the new version from the [releases page](https://github.com/R6BKK/tfar-voice/releases).
2. Stop the Arma server, and quit the voice server: right-click the blue microphone next to the clock.
3. Replace the `@tfar_voice` folder. Settings and bans aren't in it, so they stay.
4. Delete the old `tfar_voice_….bikey` from the server's `keys` folder and copy the new one there. Every build has a key of its own, so do this even if the file name is the same.
5. Start both again, and have every player quit their program and replace their folder.
