# Changelog

Downloads are on the [releases page](https://github.com/R6BKK/tfar-voice/releases).

## [2.0.1] - 2026-12-23

### Added

- The voice server finds its public IP by itself. What you enter on the admin panel or in Arma still comes first.

### Fixed

- Players in the same house as the server get in even if their router doesn't let them use the public address: their program goes on to the server's address in the house.
- When a voice server didn't answer, the program could save the address of another one for it.
- The programs' windows close when you quit the program, and show its own icon on the taskbar.

## [2.0.0] - 2026-12-23

Two small programs take over from TeamSpeak completely: one for every player, one for the server. It can't connect to older versions (protocol version 103): the server and every player need this one. Settings, admins and mutes from 1.1 aren't carried over.

### Added

- Channels: talk before and after the mission, and while Arma is closed. Voice follows the game into the briefing, the mission, and back.
- `TFAR Voice.exe` for players: channels, microphone, keys that work in every window, several voice servers. It can start with Windows.
- `TFAR Voice Server.exe`: runs around the clock, for one or several Arma servers. Several voice servers can run on one computer.
- A password for newcomers. Whoever joined the Arma server is recognised by their Steam account and needs none.
- Admin panel: channels, kick, ban, move players, gather everyone, call everyone into the channels during a mission, and where everyone goes afterwards. It works without a running mission, and admins have it in their own program.
- Room for 200 players on one voice server, tested with simulated ones.

### Changed

- Players' games no longer load an extension of this mod, and TFAR runs unmodified. BattlEye can probably stay on; that is still being tested.
- Microphone, headphones and keys are set in the program instead of in Arma. Arma keeps two keys for sticks and pedals.
- Nobody can listen to a mission without being on its Arma server. The voice server itself makes sure of that.

### Fixed

- Whoever joins a running mission hears the people next to them at once, instead of after up to 3 seconds.

### Removed

- The voice server inside the Arma server, and the page in the browser of promoted admins.

## [1.1.2] - 2026-12-22

### Changed

- The super admin's page has no password any more, because it can only be opened on the server itself. The file `tfar_voice_dashboard_password.txt` is no longer used, and you can delete it.

## [1.1.1] - 2026-12-22

The first version of this edition with a download.

### Fixed

- A headset that was unplugged during the game is used again once it is plugged back in. Meanwhile voice moves to Windows' default device. Voice also follows when the Windows default device changes.
- A player who pressed a radio key while muted is heard again as soon as an admin unmutes them.
- Players with IPv6 can connect when the server's address is a name that has an IPv6 address as well.
- The dashboard password may contain any letters, and the password and admin files work however Notepad saves them. A file that can't be read is no longer replaced.
- A push-to-talk key held when a mission ended no longer keeps the microphone open in the next one, and a muted microphone is shown as muted there.
- Dashboard: old connection messages disappear, a page left open recovers by itself when Arma is started again, and the chat says so if an admin's page can't start.

## [1.1.0] - 2026-12-22

First version of this modified edition, based on [Aniflexer/tfar-voice](https://github.com/Aniflexer/tfar-voice) 1.0.0. It can't connect to version 1.0.0 (protocol version 102 instead of 101): the server and every player need this version.

### Added

- The briefing is split: players hear only their own side, or only their squad. In the lobby, and after the mission, nobody hears anyone.
- Players can talk in the first briefing after starting the game. Before, nobody was heard until the first mission ran.
- Dead players are heard only by other dead players, with or without a spectator screen, until they respawn.
- Admin dashboard: a web page on the server for the super admin, and one on the PCs of the admins they promote. It shows who is on voice, mutes and reconnects players, and changes the briefing split, whether dead players hear the living, voice quality, address and port.
- Server setting *Briefing voice*: own side or own squad.
- Documentation in `docs`.

### Changed

- The server sends a voice only to players who could hear it: in earshot, on the same radio frequency, or on the same side in the briefing. Before, everyone was sent every voice. With 200 players and 20 talking, upload drops from about 190 Mbit/s to 17 in a spread-out mission, 42 in one big fight and 100 in a briefing by side.
- Settings, keys and messages are in English.

### Fixed

- A voice connection lost during the briefing comes back within seconds, not only after the mission starts. The same goes for restarting the voice server.

### Removed

- The Steam Workshop id of the original mod, so this version can't be mistaken for it or published over it.

## [1.0.0] - 2026-12-12

By Aniflexer.

### Added

- Voice for TFAR 1.0 without TeamSpeak: the Arma server hosts the voice server.
- Port of TFAR's TeamSpeak plugin logic: direct speech, SW/LR/airborne/underwater radios, speakers, intercom, antennas, spectators, radio filters and effects, tangent sounds.
- Voice activation with noise suppression and speech detection, or push-to-talk; automatic gain; microphone and output device selection.
- Push-to-talk, mute and connection status keybinds.
