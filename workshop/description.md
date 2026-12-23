# TFAR Voice

Voice for your Arma 3 group before, during and after the mission, without TeamSpeak. Outside a mission you talk in channels. In a mission, Task Force Arrowhead Radio decides whom you hear. It switches by itself.

This is a modified version of **TFAR Voice** by Aniflexer, which is built on **YARD** by BrettMayson. The voice stack comes from YARD, and TFAR's TeamSpeak plugin logic is ported into the players' program. TFAR itself stays unchanged.

Load it with CBA A3 and TFAR 1.0, and start **TFAR Voice.exe** from the mod's folder before Arma. Close TeamSpeak while playing.

## Features

- Channels before and after the mission, also while Arma is closed
- Direct speech and all TFAR radios: SW, LR, airborne, underwater, speakers, intercom, antennas
- TFAR's radio filters, effects and tangent sounds, ported from its plugin
- In the briefing you hear only your own side, or only your squad
- Dead players talk with dead players, and come back to the living when they respawn
- An admin panel: channels, mute, move, kick, ban, and calling everyone together
- Voice is only sent to players who can hear it
- Voice activation with noise suppression and speech detection, or push-to-talk
- Automatic gain control, microphone and output device selection, keys that work in every window

## For server administrators

- Load the mod on the server with -mod (clients need it too) and copy the bikey
- Start **TFAR Voice Server.exe** from the mod's folder, and set a password
- Open UDP port 9987
- Players' games load no extension of this mod, so BattlEye can probably stay on. This is still being tested
- The server and all players need the same version

## Links

- Source and documentation: [github.com/R6BKK/tfar-voice](https://github.com/R6BKK/tfar-voice)
- Original TFAR Voice: [github.com/Aniflexer/tfar-voice](https://github.com/Aniflexer/tfar-voice)
- YARD: [github.com/BrettMayson/yard](https://github.com/BrettMayson/yard)
- TFAR: [github.com/michail-nikolaev/task-force-arma-3-radio](https://github.com/michail-nikolaev/task-force-arma-3-radio)

Based on TFAR Voice and YARD (GNU GPL v3) and TFAR (APL-SA). Not affiliated with or endorsed by the YARD or TFAR teams.
