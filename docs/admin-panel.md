# Admin panel

The **super admin** is whoever runs the server. They open the panel on the server: with a click on the blue microphone next to the clock, or at `http://127.0.0.1:9988` in a browser there. It has no password, because it can only be opened on the server itself.

**Admins** are players the super admin promoted. They have an **Admin** tab in their own program, wherever they are and whether Arma runs or not.

<details>
<summary>What the whole panel looks like</summary>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="images/panel-dark.png">
  <img alt="The admin panel from top to bottom: status, set up, channels, rules, players, bans, admins, this program, and what happened lately" src="images/panel-light.png" width="720">
</picture>

</details>

## Set up

| | |
|---|---|
| Public IP or host name, UDP port | Where players reach the voice server. Leave the address empty, and it finds its [public IP](server.md#the-public-address) by itself. A new port has to be open in the firewall and on the router too |
| Name players see | The voice server's name in the players' programs |
| Password | For players who were never on your Arma server. Whoever was there with the mod gets in without it. Empty: nobody else gets in |

Change the password if somebody shouldn't have it any more. It is then asked of everyone who was never on the Arma server.

## Channels

Add, rename, sort and remove them at any time. New people start in the first one. If you remove a channel, the people in it go to the first one.

## Rules

| Rule | Choices |
|---|---|
| Who hears whom in the briefing | Own side, own squad, or the own channel |
| Voice during a mission | Follows the mission, or everyone stays in the channels. The second works at once, for example for a break |
| Voice quality | More quality needs more upload |
| After a mission, everyone is | Back in their own channel, or all in one, for example for a debriefing |
| Dead players hear the living | Only shown while an Arma server runs a mission. This is TFAR's own setting |

## Players

The list shows everyone who is connected, and players on your Arma server who have no voice.

| Button | What it does |
|---|---|
| Mute | Nobody hears them, in the channels and in the game. They still hear the others. It lasts until you undo it or the program restarts |
| Move to… | Into another channel. During a mission it counts for afterwards |
| Kick | Disconnects them. They can come back, but not by themselves: they have to click **Connect again**. In a briefing or mission, though, they are back after a few seconds: see [known problems](troubleshooting.md#known-problems) |
| Ban | Disconnects them, and they can't come back until you lift it |
| Promote | Makes them an admin. The button is only next to players who have been on your Arma server |
| Gather everyone in | Moves everyone into one channel, except those who are in a mission |

**Bans follow the Steam account.** Whoever was on your Arma server is known by their Steam ID, so a new program doesn't help them. Someone without a Steam ID yet is banned by their program only. If they know the password, change it as well.

A ban is about voice. To keep somebody off your Arma server, use Arma's own ban list too.

## Admins

Click **Promote** next to a player, or enter their Steam ID. They keep the rights until you remove them.

| | Super admin | Admins |
|---|---|---|
| Mute, move, kick and ban players, lift bans | ✔ | ✔ |
| Gather everyone in one channel | ✔ | ✔ |
| The first three rules | ✔ | ✔ |
| The other rules | ✔ | – |
| Channels, password, address, name | ✔ | – |
| Promote and remove admins | ✔ | – |
| See sides, squads, who is alive, and who did what | ✔ | – |

- An admin can't undo a mute or lift a ban by the super admin, and can't mute, move, kick or ban another admin.
- Admins don't see who is alive or on which side, because they may be playing themselves.

## Security

- The panel listens on `127.0.0.1` only, so other computers can't reach it. A web site opened in the same browser can't use it either.
- Whoever can use the server machine, or run programs on it, can use the panel. Protect the server's Windows login.
- The connection is encrypted. The password itself is never sent, and players' programs don't store it.
- Nobody can listen to a mission from outside: the voice server only passes on radio and direct speech to players who are on that Arma server.
- After five wrong passwords, a player has to wait a minute.
