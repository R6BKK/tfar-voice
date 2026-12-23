# Troubleshooting

The program says what is wrong at the top of its window, and in the game's chat.

## Players

### "The program isn't running, so you have no voice"

Start `TFAR Voice.exe` from the mod's folder. You can do that in the middle of a mission.

If it is running, look at the program itself:

- **"TeamSpeak with the TFAR plugin is running"**: close TeamSpeak.
- **"TFAR Voice runs as administrator, so Arma can't reach it"**: quit it and start it normally.

### The program can't connect

| It says | Do this |
|---|---|
| This voice server runs another version of TFAR Voice | Get the version the server uses. Mod and program come together |
| Can't reach the voice server | Check the address. If it is right, the admin should check that UDP port 9987 is open in the firewall and on the router |
| The password is wrong | Ask the admin. Or join their Arma server once, then you don't need it |
| Only players who have been on this server's Arma server can come in | Join it once |
| This isn't the voice server that was there before | Ask the admin whether they set it up anew. Only then click **Trust it** |
| You connected from another computer or program | Your program is running somewhere else too, with the same Steam account. Only one can be connected |
| The voice server's public address isn't set | It didn't find its public IP by itself. The admin has to enter it on the [admin panel](admin-panel.md#set-up) |

**You live in the same house as the server?** Not every router lets you use its public address from inside. The program then tries the server's address in the house, which takes about 10 seconds the first time. If you never joined the Arma server, add that address by hand under **Voice servers**, for example `192.168.1.20`.

### "Not signed by a key accepted by this server"

Arma says this when you join, and names `tfar_voice_main.pbo`. It tells you to remove the mod, but that isn't the answer: you and the server have different builds of it.

- **Players:** get the version the server uses, and turn off any other copy of TFAR Voice.
- **Admins:** replace the `tfar_voice_….bikey` in the server's `keys` folder with the one from the mod's own `keys` folder, even if the file name is the same. Then restart the Arma server.

### Nobody hears me, or I hear nobody

1. Is the microphone next to the clock red? Then yours is off. Click **Microphone off** in the program.
2. Open **Sound and keys** and speak normally. The bar has to pass the mark.
3. Does the bar not move at all? Choose another device. In Windows, look under **Settings → Privacy & security → Microphone** whether desktop apps may use it.
4. In a mission TFAR decides: radios have to be on the same frequency, and people near enough.
5. Did an admin mute you? The program says so.

### The program's keys don't work in Arma

Then Arma probably runs as administrator, and Windows keeps other programs from seeing its keys. Start Arma normally, or set the two keys in Arma instead: **Options → Controls → Configure Addons → TFAR Voice**.

### Windows doesn't let me start the program

Windows warns about programs few people have used yet, and this one isn't signed. Choose **More info**, then **Run anyway**. If a virus scanner removes it, [report it](#reporting-a-problem) with the name of the scanner.

## Admins

### The Arma server doesn't reach a voice server

On the server, `%LOCALAPPDATA%\Arma 3\tfar_voice_server.log` says why. Once a mission is loaded, the Arma server's `.rpt` file does too: look for `[TFAR Voice]`.

| It says | Do this |
|---|---|
| `connected to the voice server at …` | All is well |
| `no voice server is running on this computer` | Start `TFAR Voice Server.exe` |
| `… isn't in the mod's folder` | Copy the whole `@tfar_voice` folder again |
| `there are voice servers on the ports …, but none on …` | Set **UDP port** in Arma under **Options → Addon Options → Server → TFAR Voice** to one of them |
| `no connection to the voice server at …` | It runs on another computer: its UDP port has to be open there, and the line in `tfar_voice_link.txt` has to be the current one from its panel |
| Nothing new, or there is no such file | The mod isn't loaded on the server. Check its startup line |

### The voice server isn't running

- **"UDP port 9987 is used by another program"**: often a TeamSpeak server, which uses the same port. Quit it, or choose another port on the panel. It can also be a voice server that the Arma server started under another Windows account. Then quit the one you just started, and open `http://127.0.0.1:9988` on the server.
- **"Not known: enter it below"** at the top of the panel: the server couldn't find out its public IP, for example because a firewall doesn't let it ask. Look it up on the server, on any "what is my IP" web site, and enter it.
- **The panel doesn't open:** look for the blue microphone next to the clock and click it. If it isn't there, start the program again. Its log is [here](server.md#files).

## Known problems

| Problem | What to do |
|---|---|
| The first 4 seconds of a briefing are silent in missions with TFAR radio towers | Nothing, it comes back by itself |
| **Dead players hear the living** is back to its old value in the next mission | It is also set in the server's `cba_settings.sqf`, which wins. Change it there |
| Whoever hosts a game from Arma's own menu needs BattlEye off | Use a dedicated server |
| Someone you kick during a briefing or mission is back after a few seconds | Ban them, and lift the ban later |
| A banned player who joins the Arma server is told so in the chat every few seconds, and once that the Arma server doesn't reach a voice server | Nothing, only they see it |

## Reporting a problem

Send the `.rpt` file and the program's log. Each log starts anew with the program; the one before is `log.old.txt`.

| Log | Where |
|---|---|
| A player's program | `%APPDATA%\TFAR Voice\log.txt` |
| The voice server | `%LOCALAPPDATA%\TFAR Voice Server\main\log.txt` |
| The Arma server's side | `%LOCALAPPDATA%\Arma 3\tfar_voice_server.log` |
| Arma | `.rpt` files in `%LOCALAPPDATA%\Arma 3`, or in the folder given with `-profiles=` |

Logs contain names, Steam IDs and IP addresses, so don't post them in public.
