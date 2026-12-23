# For players

You need two things: the mod in Arma, and the program **TFAR Voice.exe** next to it. The program is your voice, in the game and outside it. It takes the place TeamSpeak had.

## Install

1. Get the version your server uses from its admin, or download its `tfar_voice_….zip` from the [releases page](https://github.com/R6BKK/tfar-voice/releases) (not "Source code"). Unzip it and put the `@tfar_voice` folder somewhere permanent.
2. In the Arma 3 launcher, open **Mods** and add it as a local mod. Load it together with **CBA A3** and **TFAR 1.0**.
3. Start `TFAR Voice.exe` in that folder. If Windows doesn't know the program yet, choose **More info**, then **Run anyway**.
4. Close TeamSpeak, or at least turn off its TFAR plugin.

Start the program before Arma. Under **Voice servers** you can let it start with Windows. Closing its window doesn't end it: it lives next to the clock, as a microphone.

| Microphone next to the clock | Means |
|---|---|
| Green | Connected |
| Grey | Not connected |
| Red, crossed out | Your microphone is off |

Click it to open the window. Right-click it to turn the microphone off, or to quit.

## Finding your voice server

**Join the Arma server once.** The program then knows its voice server, and the voice server knows your Steam account. From then on you can also talk when Arma is closed, without a password.

**To talk before that,** open **Voice servers**, enter the address and the password you got from the admin, and click **Connect**.

If you play on several servers, the program remembers all of them. When you join an Arma server, it switches to the right one.

## Who hears whom

| When | You hear |
|---|---|
| Arma closed, menu, slot selection | Your channel |
| Briefing | Your own side, your squad, or your channel: the admin decides |
| In the mission, talking | Anyone near you, friend or enemy |
| In the mission, radio | Players on a frequency you are tuned to |
| Dead | Other dead players, from every side. Also the living around your camera, unless the admin turned that off |
| After the mission, or when Arma crashed | Your channel, or the one the admin chose for everyone |

An admin can also call everyone into the channels in the middle of a mission.

## Sound and keys

| Setting | What it does |
|---|---|
| Device | Microphone and headphones. If one is unplugged, voice moves to Windows' default one, and back again when you plug it in |
| The microphone opens | When you speak, or while you hold a key |
| Level, Opens above | Speak normally: the bar has to pass the mark. When you only type, it shouldn't |
| Remove background noise | Others don't hear your fan |
| Open for speech only | The microphone stays closed for sounds that aren't speech, such as keys |
| Even out how loud I am | Makes quiet voices louder and loud ones quieter |
| Loudness in the channels | How loud others are outside a mission. In a mission, TFAR decides |

The two keys work in every window, also in Arma. Click a key, press the new one, and it is set. For sticks and pedals, the same two are in Arma under **Options → Controls → Configure Addons → TFAR Voice**.

While you hold a radio key in the game, your microphone is open, unless you turned it off.

Something doesn't work? See [troubleshooting](troubleshooting.md).
