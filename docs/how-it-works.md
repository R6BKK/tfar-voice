# How it works

## The parts

TFAR's scripts talk to TeamSpeak through TFAR's own extension, and TFAR's TeamSpeak plugin decides who hears whom and adds the radio effects. TFAR Voice takes TeamSpeak's place at the other end of that extension. TFAR itself stays as it is.

| Part | Runs | Does |
|---|---|---|
| `TFAR Voice.exe` | On every player's PC | Microphone, headphones, channels, and TFAR's plugin logic, ported to Rust |
| `TFAR Voice Server.exe` | On the server, around the clock | Passes voices on, knows the players, channels, rules and bans |
| `addons` | In Arma, everywhere | Asks the Arma server for passes, and tells the program who is in the briefing |
| `tfar_voice_x64.dll` | In the Arma server only | Connects the Arma server to the voice server |

Players' games never load the DLL. That is why BattlEye has nothing new to object to there. The exception is somebody who hosts a game from Arma's own menu: then their game is the server.

## Arma and the program

TFAR's extension and TeamSpeak's plugin share a piece of memory, guarded by a lock, a so-called mutex. The program creates the same memory and answers in the plugin's place.

If one side kept the lock, Arma would stand still. So the program only holds it to copy a message, never while it works on one, and takes over cleanly if Arma crashes while holding it. In tests, all of TFAR's messages together took less than 0.1 ms per frame on average.

Only one program can answer Arma. If TeamSpeak's plugin is already there, the program says so, keeps its hands off, and takes over once TeamSpeak is closed.

## Who somebody is

1. Each player's program makes a key for itself when it first starts, and proves with it that it is the same program as last time.
2. The first time, the voice server also wants the password, or a pass from the Arma server.
3. When a player joins the Arma server, their game asks it for a pass. The Arma server checks their Steam ID and gives them one that works once.
4. With that pass, the voice server links the program to the Steam account. From then on the program gets in by itself.

Along with the pass comes the voice server's [address](server.md#the-public-address). Behind a router there are two: the public one, and the one in the house. The program tries the second if the first doesn't answer, and remembers the one that worked.

The connection is encrypted (QUIC), and voice is sent as Opus. The program remembers a voice server by its key, so nobody else can pose as it later.

## Channel, briefing, mission

The program follows the game. Its connection to the voice server stays the same throughout.

| | From | Until |
|---|---|---|
| **Channel** | Always, when there is nothing else | |
| **Briefing** | The addon's list of who is on the same side or squad, sent every second | The list is 5 seconds old, or the mission starts |
| **Mission** | TFAR's first message, once the mission runs | The mission ends, or 4 seconds pass without a message, for example after a crash |

## Who is sent what

Everyone in a mission speaks on a channel of their own, and also on the channel of a radio frequency while they hold that radio key. Each program subscribes to what it may need, ten times a second:

- **In the briefing**, the players on the list.
- **In the mission**, the players who could be in earshot, with a margin of 125 m, those in the same vehicle, and every frequency their radios or a loudspeaker near them are tuned to.
- **When dead**, the other dead players, and the living around the camera if that is allowed.

The voice server sends nothing else. It also checks each subscription: only players on the same Arma server get direct speech and radio, and only people in a channel get that channel. What arrives still goes through TFAR's rules, which decide what is really audible and how it sounds. Subscribing only leaves out what those rules would have thrown away; a [test](development.md#tests) compares the two.

Each Arma server has frequencies of its own, so two missions on one voice server never mix.

## Death and respawn

When a player dies, the addon switches them to TFAR's spectator mode, usually within a tenth of a second. TFAR lets spectators hear each other at any distance, and the living never hear them. TFAR itself ends the mode on respawn.

Other players learn of it with TFAR's next update. That is usually within a second, and at worst about 4 seconds.

## Versions

The connection starts with a protocol version: 103 since version 2.0.0. If it differs, the voice server refuses the connection with a clear message instead of failing silently. The program also compares its version with the mod's when a mission starts. Builds of the mod are kept apart by Arma's signature check, because every build has a key of its own.
