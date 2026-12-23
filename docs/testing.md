# Test checklist

For trying a version in the game. Install it on the [server](server.md#setup) with its `.bikey` and on [every PC](players.md#install), and start from a **fresh launch of Arma**, as on a real evening.

You need three players: A and B on one side, C on the other. With two, do the steps marked ★.

**Leave BattlEye on** for the first round, on the server and in every launcher. If voice doesn't work in the game, note it, turn BattlEye off and go on.

## Before the mission

| # | Do this | Expected |
|---|---|---|
| 1 ★ | Start `TFAR Voice Server.exe` on the server, and set a password | The panel says **Running** and shows the right public address. Once the Arma server is up, it is listed |
| 2 ★ | With Arma closed, A enters the address and password under **Voice servers** | A is in the first channel |
| 3 ★ | B doesn't enter anything, and joins the Arma server | B's program finds the voice server by itself, without a password |
| 4 ★ | A and B talk in one channel, C goes to another one | A and B hear each other, C hears neither |
| 5 ★ | Talk while a mission loads | The voice doesn't stop |

## Briefing and mission

| # | Do this | Expected |
|---|---|---|
| 6 ★ | Talk in the briefing | A and B hear each other. C hears neither, and they don't hear C |
| 7 | B takes a slot on C's side | B hears C, and no longer A |
| 8 ★ | Start the mission and stand close together | Everyone hears everyone nearby, with direction and distance |
| 9 | Walk towards someone who is talking | Their voice fades in, it doesn't pop in |
| 10 ★ | End the mission | Everyone is back in their channel within about 5 seconds |

## Radio

| # | Do this | Expected |
|---|---|---|
| 11 ★ | A and B, far apart, talk on the same short range frequency | They hear each other, from the first word |
| 12 ★ | A changes frequency | They no longer hear each other |
| 13 ★ | B changes to the same frequency | They hear each other again |
| 14 | Steps 11 to 13 with long range radios | The same |
| 15 | Put a radio on loudspeaker and stand next to it | You hear what is said on its frequency |

## Death and respawn

First set **Dead players hear the living** to **No** on the panel.

| # | Do this | Expected |
|---|---|---|
| 16 | A dies | B and C stop hearing A, usually within a second, and A stops hearing them |
| 17 | C dies too | A and C hear each other |
| 18 | A respawns | A talks with the living again, and no longer with C |

## Admin panel

| # | Do this | Expected |
|---|---|---|
| 19 | Promote A | A's program has an **Admin** tab, without sides or who is alive |
| 20 | A mutes B, then unmutes them | Nobody hears B, then everyone does |
| 21 | Switch **Voice during a mission** to the channels and back, during a mission | Everyone is in their channel at once, and then back in the mission |
| 22 | Kick C while their Arma is closed. C then clicks **Connect again** | C is out, then back |
| 23 | Ban C, who then tries to connect. Lift the ban | C can't get in, and then can |
| 24 ★ | Restart the voice server | Everyone is back after a few seconds |
| 25 ★ | Restart the Arma server | Everyone keeps talking in the channels, and the next mission works |

## The program

| # | Do this | Expected |
|---|---|---|
| 26 ★ | Set the key for **Microphone off and on**, and press it in Arma | The microphone next to the clock turns red, and the chat says so |
| 27 ★ | Unplug your headset during the mission and wait five seconds, then plug it in again | Voice moves to Windows' default devices, and then back |
| 28 ★ | Quit the program in the middle of a mission, and start it again | The chat says that it isn't running. Then voice is back within a few seconds |
| 29 | End Arma in the Task Manager while others talk | You are back in your channel within about 5 seconds |
| 30 | Start TeamSpeak with the TFAR plugin first, then the program | The program says that TeamSpeak is in the way. Once it is closed, voice works |

If a step fails, note its number and keep the files listed under [Reporting a problem](troubleshooting.md#reporting-a-problem).
