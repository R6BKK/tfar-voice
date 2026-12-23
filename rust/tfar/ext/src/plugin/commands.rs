//! The text protocol TFAR's SQF sends with callExtension (CommandProcessor.cpp), and the
//! plugin commands other players send (plugin.cpp processPluginCommand).

use std::time::{Duration, Instant};

use super::state::{Antenna, ClientData, INVALID_DATA_FRAME, PendingRelease, Receiving, Sending, State, UNDERWATER_LEVEL, parse_net_id};
use super::types::{Subtype, VehicleDescriptor, convert_nickname, is_true, parse_int, parse_num, parse_v3};
use super::{Action, Broadcast, sounds, state};
use crate::dsp::spatial::volume_multiplier;

/// Reported as the plugin version (TS_INFO VERSION). TFAR only checks it is at least 1.0.339.
pub const PLUGIN_VERSION: &str = "1.1.9000";

fn speaking_status(st: &State, nick: &str) -> &'static str {
    let Some(c) = st.clients.get(&convert_nickname(nick)) else {
        return "00";
    };
    let receiving = c.receiving_transmission > 0;
    let talking = c.talking_now || c.tangent_over != Sending::None;
    match (talking, receiving) {
        (true, true) => "11",
        (true, false) => "10",
        (false, true) => "01",
        (false, false) => "00",
    }
}

/// One callExtension call. Returns the answer and what the network side has to do.
pub fn call(input: &str) -> (String, Vec<Action>) {
    let mut actions = Vec::new();
    if input.is_empty() {
        return (String::new(), actions);
    }
    let mut st = state();
    st.last_command = Instant::now();
    if !st.in_game && !input.starts_with("MISSIONEND") {
        game_connected(&mut st);
    }
    if let Some(cmd) = input.strip_suffix('~') {
        let answer = if cmd.starts_with('D') && cmd.starts_with("DFRAME") && st.needs_refresh {
            "NEEDCFG"
        } else {
            "OK"
        };
        if cmd.starts_with("MISSIONEND") {
            game_disconnected(&mut st, true, &mut actions);
            return (String::new(), actions);
        }
        process_async(&mut st, cmd, &mut actions);
        return (answer.to_string(), actions);
    }
    let tokens: Vec<&str> = input.splitn(2, '\t').collect();
    let answer = match tokens[0] {
        "TS_INFO" if tokens.len() >= 2 => match tokens[1] {
            "SERVER" => "TFAR Voice".to_string(),
            "SERVERUID" => "tfar-voice".to_string(),
            "CHANNEL" => {
                if st.settings.serious_channel_name.is_empty() {
                    "TaskForceRadio".to_string()
                } else {
                    st.settings.serious_channel_name.clone()
                }
            }
            "CHANNELID" => "1".to_string(),
            "PING" => "PONG".to_string(),
            "VERSION" => PLUGIN_VERSION.to_string(),
            _ => "FAIL".to_string(),
        },
        "IS_SPEAKING" if tokens.len() >= 2 => {
            let nick = tokens[1].trim_end_matches('\t');
            speaking_status(&st, nick).to_string()
        }
        "IS_SPEAKING_BULK" => {
            let all: Vec<&str> = input.split('\t').collect();
            let mut out = String::new();
            for n in &all[1..] {
                out.push_str(speaking_status(&st, n));
                out.push('\t');
            }
            out
        }
        "POS" => {
            process_async(&mut st, input, &mut actions);
            let nick = input.split('\t').nth(1).unwrap_or_default();
            speaking_status(&st, nick).to_string()
        }
        _ => "UNKNOWN COMMAND".to_string(),
    };
    (answer, actions)
}

/// Who we hear until the mission starts. The name is needed because the microphone isn't sent
/// without one, and TFAR only gives it in the mission.
pub fn briefing(name: &str, uids: impl IntoIterator<Item = String>) -> Vec<Action> {
    let mut st = state();
    st.briefing = Some((uids.into_iter().collect(), Instant::now()));
    let old = st.my_nick.clone();
    st.set_my_nick(&convert_nickname(name));
    if st.my_nick == old {
        return Vec::new();
    }
    vec![
        Action::Identity {
            nick: st.my_nick.clone(),
            volume: st.my_voice_volume,
        },
        Action::Broadcast(Broadcast::Presence {
            nick: st.my_nick.clone(),
            volume: st.my_voice_volume,
        }),
    ]
}

fn game_connected(st: &mut State) {
    st.in_game = true;
    st.mission_ended = false;
    st.current_data_frame = 0;
    sounds().play("on");
    tracing::info!("game connected");
}

/// onGameDisconnected / onGameEnd: release what we transmit, forget the mission.
pub fn game_disconnected(st: &mut State, mission_end: bool, actions: &mut Vec<Action>) {
    if !st.in_game {
        return;
    }
    release_current_transmission(st, actions);
    st.in_game = false;
    st.mission_ended = mission_end;
    st.alive = false;
    st.current_data_frame = INVALID_DATA_FRAME;
    st.needs_refresh = true;
    if mission_end {
        st.antennas.clear();
    }
    sounds().play("off");
    tracing::info!(mission_end, "game disconnected");
}

/// Called every few milliseconds: delayed tangent releases, game timeout.
pub fn tick(actions: &mut Vec<Action>) {
    let mut st = state();
    if let Some(p) = &st.pending_release
        && Instant::now() >= p.deadline
    {
        send_pending_release(&mut st, true, actions);
    }
    if st.in_game
        && st.last_command.elapsed() > Duration::from_secs_f32(st.settings.plugin_timeout.max(1.0))
    {
        game_disconnected(&mut st, false, actions);
    }
}

fn process_async(st: &mut State, cmd: &str, actions: &mut Vec<Action>) {
    let t: Vec<&str> = cmd.split('\t').collect();
    let min = match t[0] {
        "POS" => 14,
        "FREQ" => 11,
        "TANGENT" | "TANGENT_LR" | "TANGENT_DD" => 5,
        "TRACK" => 4,
        "SETCFG" => 3,
        "KILLED" | "RELEASE_ALL_TANGENTS" | "RadioTwrAdd" | "RadioTwrDel" => 2,
        _ => 1,
    };
    if t.len() < min {
        tracing::warn!(command = %cmd, "ignoring malformed game command");
        return;
    }
    match t[0] {
        "FREQ" => {
            let old = (st.my_nick.clone(), st.my_voice_volume);
            st.set_freq_infos(&t);
            st.set_my_nick(&convert_nickname(t[5]));
            if (st.my_nick.clone(), st.my_voice_volume) != old && !st.my_nick.is_empty() {
                actions.push(Action::Identity {
                    nick: st.my_nick.clone(),
                    volume: st.my_voice_volume,
                });
                actions.push(Action::Broadcast(Broadcast::Presence {
                    nick: st.my_nick.clone(),
                    volume: st.my_voice_volume,
                }));
            }
        }
        "POS" => process_pos(st, &t),
        "KILLED" => {
            let name = convert_nickname(t[1]);
            if let Some(c) = st.clients.get_mut(&name) {
                c.data_frame = INVALID_DATA_FRAME;
                if name == st.my_nick {
                    st.alive = false;
                }
            }
        }
        "DFRAME" => {
            st.current_data_frame = if st.current_data_frame >= INVALID_DATA_FRAME - 1 {
                0
            } else {
                st.current_data_frame + 1
            };
        }
        "SPEAKERS" => {
            if t.len() == 2 {
                st.set_speakers(t[1]);
            } else {
                st.speakers.clear();
            }
        }
        "TANGENT" | "TANGENT_LR" | "TANGENT_DD" => process_tangent(st, &t, cmd, actions),
        "RELEASE_ALL_TANGENTS" => {
            release_current_transmission(st, actions);
            actions.push(Action::Broadcast(Broadcast::ReleaseAll(convert_nickname(t[1]))));
        }
        "SETCFG" => {
            if st.settings.set(t[1], t[2], t.get(3).copied()) {
                st.needs_refresh = false;
            } else {
                tracing::warn!(key = t[1], "unknown plugin setting");
            }
        }
        "RadioTwrAdd" => {
            for element in t[1].split('\n') {
                let a: Vec<&str> = element.split(';').collect();
                if a.len() != 3 {
                    continue;
                }
                let id = parse_net_id(a[0]);
                if id.1 == 0 {
                    continue;
                }
                let ant = Antenna {
                    id,
                    pos: parse_v3(a[2]),
                    range: parse_num(a[1]),
                };
                if let Some(e) = st.antennas.iter_mut().find(|x| x.id == id) {
                    *e = ant;
                } else {
                    st.antennas.push(ant);
                }
            }
        }
        "RadioTwrDel" => {
            for element in t[1].split('\n') {
                let id = parse_net_id(element);
                st.antennas.retain(|a| a.id != id);
            }
        }
        _ => {}
    }
}

fn process_pos(st: &mut State, t: &[&str]) {
    let nick = convert_nickname(t[1]);
    let is_me = nick == st.my_nick;
    let frame = st.current_data_frame;
    let c = st.client_mut(&nick);
    c.position = parse_v3(t[2]);
    c.view_dir = parse_v3(t[3]);
    c.can_speak = is_true(t[4]);
    if is_me {
        c.can_use_sw = is_true(t[5]);
        c.can_use_lr = is_true(t[6]);
        c.can_use_dd = is_true(t[7]);
    }
    if let Some((veh, vel)) = VehicleDescriptor::parse(t[8]) {
        c.vehicle = veh;
        c.velocity = vel;
    }
    c.terrain_interception = parse_int(t[9]);
    c.voice_volume_multiplier = parse_num(t[10]);
    c.object_interception = parse_int(t[11]);
    c.is_spectating = is_true(t[12]);
    c.is_enemy = is_true(t[13]);
    c.last_position_update = Instant::now();
    c.data_frame = frame;
}

fn tangent_broadcast(cmd: &str, me: &ClientData) -> String {
    format!(
        "{cmd}\t{}\t{}\t{}",
        if me.can_use_sw { "1" } else { "0" },
        if me.can_use_dd { "1" } else { "0" },
        me.nickname
    )
}

fn play_tangent_sound(st: &State, frequency: &str, subtype: &str, pressed: bool) {
    let sub = Subtype::parse(subtype);
    let Some(name) = super::playback::radio_sound(sub, pressed, false) else {
        return;
    };
    let map = if sub == Subtype::Digital { &st.sw_freqs } else { &st.lr_freqs };
    let mut snd = sounds();
    match map.get(frequency) {
        Some(f) => snd.play_stereo(name, volume_multiplier(f.volume as f32) * st.global_volume, f.stereo),
        None => snd.play(name),
    }
}

/// CommandProcessor::processTangent: our own PTT.
fn process_tangent(st: &mut State, t: &[&str], cmd: &str, actions: &mut Vec<Action>) {
    if st.me().is_none() {
        return;
    }
    let pressed = t[1] == "PRESSED";
    if st.tangent_pressed == pressed {
        return;
    }
    st.tangent_pressed = pressed;
    let lr = t[0] == "TANGENT_LR";
    let broadcast = {
        let me = st.me_mut().expect("checked above");
        me.current_tx_subtype = t[4].to_string();
        if pressed {
            me.range = parse_int(t[3]);
            if me.tangent_over == Sending::None {
                me.request_state_reset();
            }
            me.tangent_over = if lr { Sending::Lr } else { Sending::Sw };
            me.current_tx_freq = t[2].to_string();
        } else {
            me.range = 0;
            me.tangent_over = Sending::None;
            me.current_tx_freq = format!("prev_{}", t[2]);
        }
        tangent_broadcast(cmd, me)
    };
    play_tangent_sound(st, t[2], t[4], pressed);

    if !pressed {
        if !st.settings.full_duplex {
            st.current_transmitting_radio.clear();
        }
        let delay = Duration::from_millis(st.settings.tangent_release_delay.max(0.0) as u64);
        st.pending_release = Some(PendingRelease {
            broadcast,
            deadline: Instant::now() + delay,
        });
        return;
    }
    if !st.settings.full_duplex && t.len() == 6 {
        st.current_transmitting_radio = t[5].to_string();
    }
    if st.pending_release.is_some() {
        if broadcast == st.last_pressed_broadcast {
            st.pending_release = None;
            return;
        }
        send_pending_release(st, false, actions);
    }
    actions.push(Action::Radio(Some(t[2].to_string())));
    if !st.voice_forced {
        st.voice_forced = true;
        actions.push(Action::ForceVoice(true));
    }
    st.last_pressed_broadcast = broadcast.clone();
    actions.push(Action::Broadcast(Broadcast::Tangent(broadcast)));
}

fn send_pending_release(st: &mut State, restore_vad: bool, actions: &mut Vec<Action>) {
    let Some(release) = st.pending_release.take() else {
        return;
    };
    st.last_pressed_broadcast.clear();
    if restore_vad && st.voice_forced {
        st.voice_forced = false;
        actions.push(Action::ForceVoice(false));
    }
    actions.push(Action::Radio(None));
    actions.push(Action::Broadcast(Broadcast::Tangent(release.broadcast)));
}

/// CommandProcessor::releaseCurrentTransmission
fn release_current_transmission(st: &mut State, actions: &mut Vec<Action>) {
    if st.pending_release.is_some() {
        send_pending_release(st, false, actions);
    } else if st.tangent_pressed && !st.last_pressed_broadcast.is_empty() {
        let p: Vec<String> = st.last_pressed_broadcast.split('\t').map(str::to_string).collect();
        if p.len() >= 5
            && let Some(me) = st.me()
        {
            let released = format!("{}\tRELEASED\t{}\t{}\t{}", p[0], p[2], p[3], p[4]);
            let b = tangent_broadcast(&released, me);
            actions.push(Action::Broadcast(Broadcast::Tangent(b)));
            actions.push(Action::Radio(None));
            play_tangent_sound(st, &p[2], &p[4], false);
        }
    }
    if st.voice_forced {
        st.voice_forced = false;
        actions.push(Action::ForceVoice(false));
    }
    st.last_pressed_broadcast.clear();
    st.tangent_pressed = false;
    if !st.settings.full_duplex {
        st.current_transmitting_radio.clear();
    }
    if let Some(me) = st.me_mut() {
        if me.tangent_over != Sending::None {
            me.current_tx_freq = format!("prev_{}", me.current_tx_freq);
        }
        me.range = 0;
        me.tangent_over = Sending::None;
    }
}

// ---- from other players -------------------------------------------------------------------------

/// A broadcast from another player.
pub fn remote(peer: acre2_voice_proto::PeerId, msg: Broadcast) {
    let mut st = state();
    match msg {
        Broadcast::Presence { nick, volume } => {
            let nick = convert_nickname(&nick);
            st.peers.insert(peer, nick.clone());
            if nick != st.my_nick {
                st.client_mut(&nick).voice_volume = volume;
            }
        }
        Broadcast::Tangent(cmd) => remote_tangent(&mut st, &cmd),
        Broadcast::ReleaseAll(nick) => remote_release_all(&mut st, &convert_nickname(&nick)),
    }
}

/// processTangentPress
fn remote_tangent(st: &mut State, command: &str) {
    let t: Vec<&str> = command.split('\t').collect();
    if !(t.len() == 8 || t.len() == 9) || !matches!(t[0], "TANGENT" | "TANGENT_LR" | "TANGENT_DD") {
        return;
    }
    let nick = convert_nickname(t[t.len() - 1]);
    if nick == st.my_nick || st.me().is_none() {
        return;
    }
    let pressed = t[1] == "PRESSED";
    let sending = if t[0] == "TANGENT_LR" { Sending::Lr } else { Sending::Sw };
    let frequency = t[2].to_string();
    let range = parse_int(t[3]);
    let subtype = t[4].to_string();
    let can_sw = t[t.len() - 3] == "1";
    let can_dd = t[t.len() - 2] == "1";

    let mut listed = Vec::new();
    if !pressed
        && let (Some(s), Some(me)) = (st.clients.get(&nick), st.me())
    {
        listed = st.over_radio(s, me, s.can_use_sw, s.can_use_lr);
    }
    let play_pressed = {
        let s = st.client_mut(&nick);
        s.last_position_update = Instant::now().max(s.last_position_update);
        s.current_tx_subtype = subtype.clone();
        if sending == Sending::Lr {
            s.can_use_lr = true;
        }
        s.can_use_sw = can_sw;
        s.can_use_dd = can_dd;
        let play_pressed = (s.tangent_over != Sending::None) != pressed && pressed;
        if play_pressed {
            s.request_state_reset();
        }
        if pressed {
            s.tangent_over = sending;
            s.current_tx_freq = frequency.clone();
        } else {
            s.tangent_over = Sending::None;
            s.current_tx_freq = format!("prev_{frequency}");
        }
        s.range = if pressed { range } else { 0 };
        play_pressed
    };
    if pressed
        && let (Some(s), Some(me)) = (st.clients.get(&nick), st.me())
    {
        listed = st.over_radio(s, me, s.can_use_sw, s.can_use_lr);
    }
    let alive = st.alive;
    let mut counted = false;
    let my_vehicle = st.me().map(|m| m.vehicle.clone()).unwrap_or_default();
    for info in &listed {
        if !(alive && info.on != Receiving::None && info.on != Receiving::Intercom) {
            continue;
        }
        let (loss, vehicle_check) = if info.on == Receiving::Ground {
            (
                (my_vehicle.isolation + info.vehicle.isolation).clamp(0.0, 0.99),
                my_vehicle.name == info.vehicle.name,
            )
        } else {
            (0.0, true)
        };
        let gain = volume_multiplier(info.volume as f32) * st.global_volume;
        if play_pressed && !counted {
            if let Some(me) = st.me_mut() {
                me.receiving_transmission = me.receiving_transmission.saturating_add(1);
                me.receiving_frequencies.insert(frequency.clone());
            }
            counted = true;
        }
        if let Some(name) = super::playback::radio_sound(Subtype::parse(&subtype), play_pressed, true) {
            sounds().play_positional(
                st,
                name,
                gain,
                info.pos,
                info.on == Receiving::Ground,
                info.volume,
                info.wave_z < UNDERWATER_LEVEL,
                loss,
                vehicle_check,
                info.stereo,
            );
        }
    }
    if !play_pressed && let Some(me) = st.me_mut() && me.receiving_frequencies.remove(&frequency) {
        me.receiving_transmission = me.receiving_transmission.saturating_sub(1);
    }
}

/// processAllTangentRelease
fn remote_release_all(st: &mut State, nick: &str) {
    if nick == st.my_nick {
        return;
    }
    let Some(c) = st.clients.get_mut(nick) else {
        return;
    };
    let was = c.tangent_over != Sending::None;
    c.tangent_over = Sending::None;
    if !was {
        return;
    }
    let freq = c.current_tx_freq.clone();
    c.range = 0;
    c.current_tx_freq = format!("prev_{freq}");
    if let Some(me) = st.me_mut()
        && me.receiving_frequencies.remove(&freq)
    {
        me.receiving_transmission = me.receiving_transmission.saturating_sub(1);
    }
}

/// A voice transmission from another player started (their "VOLUME ... true").
pub fn remote_talk(peer: acre2_voice_proto::PeerId, meta: Option<super::TxMeta>, talking: bool) {
    let mut st = state();
    let nick = match meta {
        Some(m) => {
            let nick = convert_nickname(&m.nick);
            st.peers.insert(peer, nick.clone());
            if nick != st.my_nick {
                st.client_mut(&nick).voice_volume = m.volume;
            }
            Some(nick)
        }
        None => st.peers.get(&peer).cloned(),
    };
    let Some(nick) = nick else { return };
    if nick == st.my_nick {
        return;
    }
    let c = st.client_mut(&nick);
    if talking && !c.talking_now {
        c.request_state_reset();
    }
    c.talking_now = talking;
}

/// Our own microphone opened or closed.
pub fn local_talk(talking: bool) {
    let mut st = state();
    if let Some(me) = st.me_mut() {
        if talking && !me.talking_now {
            me.request_state_reset();
        }
        me.talking_now = talking;
    }
}

/// A peer left the voice server.
pub fn peer_gone(peer: acre2_voice_proto::PeerId) {
    let mut st = state();
    st.uids.remove(&peer);
    if let Some(nick) = st.peers.remove(&peer)
        && let Some(c) = st.clients.get_mut(&nick)
    {
        c.talking_now = false;
        c.tangent_over = Sending::None;
        c.range = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn protocol_basics() {
        let (a, _) = call("TS_INFO\tPING");
        assert_eq!(a, "PONG");
        let (a, _) = call("DFRAME~");
        assert_eq!(a, "NEEDCFG");
        let (a, _) = call("SETCFG\tfull_duplex\ttrue\tBOOL~");
        assert_eq!(a, "OK");
        let (a, _) = call("DFRAME~");
        assert_eq!(a, "OK");
        let (_, acts) = call("FREQ\t[\"43.1|7|0|r1\"]\t[]\ttrue\t20\tAlpha\t0\t7\t1\t1\t20~");
        assert!(acts.iter().any(|a| matches!(a, Action::Identity { .. })));
        call("POS\tAlpha\t[0,0,10]\t[0,1,0]\ttrue\ttrue\tfalse\tfalse\tno\t0\t1\t0\tfalse\tfalse~");
        let (a, _) = call("IS_SPEAKING\tAlpha\t");
        assert_eq!(a, "00");
        let (_, acts) = call("TANGENT\tPRESSED\t43.1\t5000\tdigital~");
        assert!(acts.contains(&Action::ForceVoice(true)));
        let (a, _) = call("IS_SPEAKING\tAlpha\t");
        assert_eq!(a, "10");
        call("TANGENT\tRELEASED\t43.1\t5000\tdigital~");
        let mut acts = Vec::new();
        tick(&mut acts);
        assert!(acts.contains(&Action::ForceVoice(false)));
    }
}
