//! What the plugin knows about the game and the other players (clientData, gameData,
//! AntennaManager) and who hears whom over which radio (clientData::isOverRadio).

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::time::{Duration, Instant};

use acre2_voice_proto::PeerId;

use super::types::{
    Settings, StereoMode, V3, Vec3Ext, VehicleDescriptor, parse_int, parse_num, parse_v3,
};

pub const INVALID_DATA_FRAME: i32 = i32::MAX;
pub const MILLIS_TO_EXPIRE: Duration = Duration::from_millis(4000);
/// The briefing list is resent every second; an older one means we left the briefing.
pub const BRIEFING_EXPIRE: Duration = Duration::from_secs(5);
pub const DD_MIN_DISTANCE: f32 = 70.0;
pub const DD_MAX_DISTANCE: f32 = 300.0;
pub const UNDERWATER_LEVEL: f32 = -1.1;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sending {
    Sw,
    Lr,
    Dd,
    None,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Receiving {
    Sw,
    Lr,
    None,
    Ground,
    Intercom,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FreqSettings {
    pub volume: i32,
    pub stereo: StereoMode,
    pub radio_classname: String,
}

/// helpers::parseFrequencies: ["freq|vol|stereo|class", …]
#[must_use]
pub fn parse_frequencies(s: &str) -> BTreeMap<String, FreqSettings> {
    let mut out = BTreeMap::new();
    if s.len() < 2 {
        return out;
    }
    let sub = &s[1..s.len() - 1];
    if sub.is_empty() {
        return out;
    }
    for xs in sub.split(',') {
        if xs.len() < 2 {
            continue;
        }
        let parts: Vec<&str> = xs[1..xs.len() - 1].split('|').collect();
        if parts.len() == 3 || parts.len() == 4 {
            out.insert(
                parts[0].to_string(),
                FreqSettings {
                    volume: parse_int(parts[1]),
                    stereo: StereoMode::from_int(parse_int(parts[2])),
                    radio_classname: parts.get(3).map(|s| (*s).to_string()).unwrap_or_default(),
                },
            );
        }
    }
    out
}

#[derive(Debug, Clone)]
pub struct ClientData {
    pub nickname: String,
    pub position: V3,
    pub view_dir: V3,
    pub last_position_update: Instant,
    pub current_tx_freq: String,
    pub current_tx_subtype: String,
    pub vehicle: VehicleDescriptor,
    pub velocity: V3,
    pub tangent_over: Sending,
    pub voice_volume: i32,
    pub range: i32,
    pub can_speak: bool,
    pub talking_now: bool,
    pub data_frame: i32,
    pub can_use_sw: bool,
    pub can_use_lr: bool,
    pub can_use_dd: bool,
    pub terrain_interception: i32,
    pub object_interception: i32,
    pub voice_volume_multiplier: f32,
    pub is_spectating: bool,
    pub is_enemy: bool,
    pub receiving_transmission: u8,
    pub receiving_frequencies: BTreeSet<String>,
    /// Bumped when the client starts talking or transmitting (requestStateReset).
    pub effect_generation: u32,
}

impl ClientData {
    #[must_use]
    pub fn new(nickname: &str) -> Self {
        Self {
            nickname: nickname.to_string(),
            position: [0.0; 3],
            view_dir: [0.0, 1.0, 0.0],
            last_position_update: Instant::now() - Duration::from_secs(3600),
            current_tx_freq: String::new(),
            current_tx_subtype: String::new(),
            vehicle: VehicleDescriptor::none(),
            velocity: [0.0; 3],
            tangent_over: Sending::None,
            voice_volume: 20,
            range: 0,
            can_speak: true,
            talking_now: false,
            data_frame: 0,
            can_use_sw: false,
            can_use_lr: false,
            can_use_dd: false,
            terrain_interception: 0,
            object_interception: 0,
            voice_volume_multiplier: 1.0,
            is_spectating: false,
            is_enemy: false,
            receiving_transmission: 0,
            receiving_frequencies: BTreeSet::new(),
            effect_generation: 0,
        }
    }

    /// getClientPosition: extrapolated with the vehicle's velocity (at most 8 s).
    #[must_use]
    pub fn pos(&self) -> V3 {
        if self.velocity.is_null() {
            return self.position;
        }
        let dt = self.last_position_update.elapsed().min(MILLIS_TO_EXPIRE * 2).as_secs_f32();
        self.position.add(self.velocity.scale(dt))
    }

    pub fn request_state_reset(&mut self) {
        self.effect_generation = self.effect_generation.wrapping_add(1);
    }
}

#[derive(Debug, Clone)]
pub struct Antenna {
    pub id: (i32, i32),
    pub pos: V3,
    pub range: f32,
}

impl Antenna {
    fn loss_to(&self, to: V3) -> f32 {
        if self.range == 0.0 {
            return 1.0;
        }
        let d = self.pos.distance(to);
        if d > self.range { 1.0 } else { d / self.range }
    }
    fn loss_from(&self, from: V3, max: f32) -> f32 {
        if max == 0.0 {
            return 1.0;
        }
        let d = self.pos.distance(from);
        if d > max { 1.0 } else { d / max }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AntennaConnection {
    pub loss: f32,
    pub antenna_pos: V3,
}

impl Default for AntennaConnection {
    fn default() -> Self {
        Self {
            loss: 7.0,
            antenna_pos: [0.0; 3],
        }
    }
}

impl AntennaConnection {
    #[must_use]
    pub fn is_null(&self) -> bool {
        self.loss == 7.0
    }
}

/// netId "creator:objId"
#[must_use]
pub fn parse_net_id(s: &str) -> (i32, i32) {
    match s.split_once(':') {
        Some((a, b)) => (parse_int(a), parse_int(b)),
        None => (0, 0),
    }
}

#[derive(Debug, Clone)]
pub struct SpeakerData {
    pub radio_id: String,
    pub owner: Option<String>,
    pub pos: V3,
    pub volume: i32,
    pub vehicle: VehicleDescriptor,
    pub wave_z: f32,
}

#[derive(Debug, Clone)]
pub struct ListedInfo {
    pub over: Sending,
    pub on: Receiving,
    pub volume: i32,
    pub stereo: StereoMode,
    pub radio_id: String,
    pub pos: V3,
    pub wave_z: f32,
    pub vehicle: VehicleDescriptor,
    pub antenna: AntennaConnection,
}

/// A local tangent release waiting for its deadline (pttDelay + tangentReleaseDelay).
#[derive(Debug, Clone)]
pub struct PendingRelease {
    pub broadcast: String,
    pub deadline: Instant,
}

/// What decides whom we hear.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    /// The voice server's channel we are in.
    Channel,
    /// The list the game sends.
    Briefing,
    /// TFAR.
    Mission,
}

#[derive(Debug)]
pub struct State {
    pub settings: Settings,
    pub needs_refresh: bool,
    pub sw_freqs: BTreeMap<String, FreqSettings>,
    pub lr_freqs: BTreeMap<String, FreqSettings>,
    /// std::multimap<frequency, speaker>, insertion order kept per frequency.
    pub speakers: Vec<(String, SpeakerData)>,
    pub my_voice_volume: i32,
    pub alive: bool,
    pub waves_level: f32,
    pub terrain_coef: f32,
    pub global_volume: f32,
    pub recv_dist_mult: f32,
    pub speaker_distance: f32,
    pub current_data_frame: i32,
    pub current_transmitting_radio: String,
    pub tangent_pressed: bool,
    pub clients: HashMap<String, ClientData>,
    pub my_nick: String,
    pub peers: HashMap<PeerId, String>,
    pub antennas: Vec<Antenna>,
    pub in_game: bool,
    pub last_command: Instant,
    pub pending_release: Option<PendingRelease>,
    pub last_pressed_broadcast: String,
    /// Voice forced on by a held (or delayed-released) tangent.
    pub voice_forced: bool,
    /// Steam IDs we hear in the briefing, and when the game sent them.
    pub briefing: Option<(HashSet<String>, Instant)>,
    /// Steam IDs of the others on our Arma server.
    pub uids: HashMap<PeerId, String>,
    /// The Arma server we play on, as the voice server numbers them.
    pub game: u64,
    /// The channel we are in, by the voice server's name for it.
    pub channel: Option<String>,
    pub channel_volume: f32,
    /// An admin keeps everyone in the channels, whatever the game does.
    pub channels_only: bool,
    /// The last mission was over, not just interrupted.
    pub mission_ended: bool,
}

impl Default for State {
    fn default() -> Self {
        Self {
            settings: Settings::default(),
            needs_refresh: true,
            sw_freqs: BTreeMap::new(),
            lr_freqs: BTreeMap::new(),
            speakers: Vec::new(),
            my_voice_volume: 20,
            alive: false,
            waves_level: 0.0,
            terrain_coef: 7.0,
            global_volume: 1.0,
            recv_dist_mult: 1.0,
            speaker_distance: 20.0,
            current_data_frame: INVALID_DATA_FRAME,
            current_transmitting_radio: String::new(),
            tangent_pressed: false,
            clients: HashMap::new(),
            my_nick: String::new(),
            peers: HashMap::new(),
            antennas: Vec::new(),
            in_game: false,
            last_command: Instant::now(),
            pending_release: None,
            last_pressed_broadcast: String::new(),
            voice_forced: false,
            briefing: None,
            uids: HashMap::new(),
            game: 0,
            channel: None,
            channel_volume: 1.0,
            channels_only: false,
            mission_ended: false,
        }
    }
}

#[must_use]
pub fn data_frames_adjacent(a: i32, b: i32) -> bool {
    (i64::from(a) - i64::from(b)).abs() <= 1
}

impl State {
    #[must_use]
    pub fn place(&self) -> Place {
        if self.channels_only {
            Place::Channel
        } else if self.in_game {
            Place::Mission
        } else if self.briefing_list().is_some() {
            Place::Briefing
        } else {
            Place::Channel
        }
    }

    /// In a briefing or mission, wherever our voice goes.
    #[must_use]
    pub fn playing(&self) -> bool {
        self.in_game || self.briefing_list().is_some()
    }

    #[must_use]
    pub fn briefing_list(&self) -> Option<&HashSet<String>> {
        self.briefing.as_ref().filter(|(_, sent)| sent.elapsed() < BRIEFING_EXPIRE).map(|(uids, _)| uids)
    }

    #[must_use]
    pub fn briefing_hears(&self, uid: &str) -> bool {
        self.briefing_list().is_some_and(|uids| uids.contains(uid))
    }

    pub fn me(&self) -> Option<&ClientData> {
        if self.my_nick.is_empty() {
            return None;
        }
        self.clients.get(&self.my_nick)
    }

    pub fn me_mut(&mut self) -> Option<&mut ClientData> {
        if self.my_nick.is_empty() {
            return None;
        }
        self.clients.get_mut(&self.my_nick)
    }

    pub fn client_mut(&mut self, nick: &str) -> &mut ClientData {
        self.clients
            .entry(nick.to_string())
            .or_insert_with(|| ClientData::new(nick))
    }

    /// Renames our own entry when the game reports another name for us (FREQ).
    pub fn set_my_nick(&mut self, nick: &str) {
        if nick.is_empty() || nick == self.my_nick {
            return;
        }
        if nick == "Error: No unit" || nick == "Error: No vehicle" || nick == "any" {
            return;
        }
        let old = std::mem::take(&mut self.my_nick);
        let mut data = self
            .clients
            .remove(&old)
            .unwrap_or_else(|| ClientData::new(nick));
        data.nickname = nick.to_string();
        // Keep data someone else's POS already created for this name.
        if let Some(existing) = self.clients.remove(nick) {
            data.position = existing.position;
            data.view_dir = existing.view_dir;
            data.last_position_update = existing.last_position_update;
            data.data_frame = existing.data_frame;
        }
        self.clients.insert(nick.to_string(), data);
        self.my_nick = nick.to_string();
        tracing::info!(nick, "in-game name");
    }

    /// distanceForDiverRadio
    #[must_use]
    pub fn distance_for_diver_radio(&self) -> f32 {
        DD_MIN_DISTANCE + (DD_MAX_DISTANCE - DD_MIN_DISTANCE) * (1.0 - self.waves_level)
    }

    /// clientData::effectiveDistanceTo
    #[must_use]
    pub fn effective_distance(&self, from: &ClientData, other: &ClientData) -> f32 {
        let d = from.pos().distance(other.pos());
        let ti = other.terrain_interception as f32 * self.terrain_coef;
        (d + ti + ti * (d / 2000.0)) * self.recv_dist_mult
    }

    /// clientData::isAlive
    #[must_use]
    pub fn is_alive(&self, c: &ClientData) -> bool {
        if c.data_frame == INVALID_DATA_FRAME {
            return false;
        }
        let timeout = c.last_position_update.elapsed() > MILLIS_TO_EXPIRE * 5
            || !data_frames_adjacent(self.current_data_frame, c.data_frame);
        !timeout
    }

    /// AntennaManager::findConnection
    #[must_use]
    pub fn find_antenna(&self, from: V3, max_dist: f32, to: V3) -> AntennaConnection {
        let max_sq = max_dist * max_dist;
        let mut best: Option<&Antenna> = None;
        let mut lowest = 1.0f32;
        for a in &self.antennas {
            if a.pos.sub(from).length_sqr() >= max_sq || a.pos.sub(to).length_sqr() >= a.range * a.range {
                continue;
            }
            let loss = a.loss_to(to) + a.loss_from(from, max_dist);
            if loss < lowest {
                best = Some(a);
                lowest = loss;
            }
        }
        best.map_or_else(AntennaConnection::default, |a| AntennaConnection {
            loss: lowest,
            antenna_pos: a.pos,
        })
    }

    /// clientData::isOverLocalRadio: sender heard on one of the radios we carry.
    fn over_local_radio(
        &self,
        sender: &ClientData,
        me: &ClientData,
        ignore_sw: bool,
        ignore_lr: bool,
        antenna: AntennaConnection,
    ) -> ListedInfo {
        let mut result = ListedInfo {
            over: Sending::None,
            on: Receiving::None,
            volume: 0,
            stereo: StereoMode::Stereo,
            radio_id: String::new(),
            pos: [0.0; 3],
            wave_z: 1.0,
            vehicle: VehicleDescriptor::none(),
            antenna: AntennaConnection::default(),
        };
        let my_pos = me.pos();
        let client_pos = sender.pos();
        let receiver_underwater = my_pos[2] < 0.0 && !me.can_use_sw;
        let sender_underwater = client_pos[2] < 0.0 && !sender.can_use_sw;

        if (sender.tangent_over == Sending::Sw || ignore_sw) && (sender.can_use_sw || sender.can_use_dd) {
            result.over = if sender_underwater { Sending::Dd } else { Sending::Sw };
        } else if (sender.tangent_over == Sending::Lr || ignore_lr) && sender.can_use_lr {
            result.over = Sending::Lr;
        } else {
            return result;
        }
        result.radio_id = "local_radio".into();
        result.vehicle = me.vehicle.clone();
        let freq = &sender.current_tx_freq;
        let on_lr = self.lr_freqs.contains_key(freq);
        let on_sw = self.sw_freqs.contains_key(freq);
        if !on_sw && !on_lr {
            return result;
        }
        let range = sender.range as f32;
        let mut effective = self.effective_distance(me, sender);
        if receiver_underwater || sender_underwater {
            let uw = my_pos.distance_underwater(client_pos);
            effective = uw * (range / self.distance_for_diver_radio()) + (effective - uw);
            if effective > range && !antenna.is_null() {
                effective = 0.0;
            }
        }
        if effective > range {
            if antenna.is_null() {
                return result;
            }
            let ant_uw = client_pos.distance_underwater(antenna.antenna_pos);
            let ant_total = client_pos.distance(antenna.antenna_pos);
            let to_antenna = ant_uw * (range / self.distance_for_diver_radio()) + (ant_total - ant_uw);
            if to_antenna > range {
                return result;
            }
        }
        result.antenna = antenna;
        let half_duplex_radio = (!self.settings.full_duplex).then_some(&self.current_transmitting_radio);
        if on_lr && me.can_use_lr {
            let Some(f) = self.lr_freqs.get(freq) else {
                return result;
            };
            if half_duplex_radio.is_some_and(|r| *r == f.radio_classname) {
                return result;
            }
            result.on = Receiving::Lr;
            result.volume = f.volume;
            result.stereo = f.stereo;
        } else if on_sw && me.can_use_sw {
            let Some(f) = self.sw_freqs.get(freq) else {
                return result;
            };
            if half_duplex_radio.is_some_and(|r| *r == f.radio_classname) {
                return result;
            }
            result.on = Receiving::Sw;
            result.volume = f.volume;
            result.stereo = f.stereo;
        }
        result
    }

    /// clientData::isOverRadio: every way we hear the sender other than direct speech.
    #[must_use]
    pub fn over_radio(&self, sender: &ClientData, me: &ClientData, ignore_sw: bool, ignore_lr: bool) -> Vec<ListedInfo> {
        let mut result = Vec::new();
        let is_me = sender.nickname == me.nickname;
        let veh = &sender.vehicle;
        let my_veh = &me.vehicle;
        if self.settings.intercom_enabled
            && sender.tangent_over == Sending::None
            && veh.name != "no"
            && !veh.name.is_empty()
            && veh.name == my_veh.name
            && veh.intercom_slot != -1
            && veh.intercom_slot == my_veh.intercom_slot
        {
            result.push(ListedInfo {
                over: Sending::Sw,
                on: Receiving::Intercom,
                volume: 7,
                stereo: StereoMode::Stereo,
                radio_id: "intercom".into(),
                pos: [0.0; 3],
                wave_z: 0.0,
                vehicle: veh.clone(),
                antenna: AntennaConnection::default(),
            });
        }
        if sender.range == 0 {
            return result;
        }
        let antenna = if is_me {
            AntennaConnection::default()
        } else {
            self.find_antenna(sender.pos(), sender.range as f32, me.pos())
        };
        if !is_me {
            let local = self.over_local_radio(sender, me, ignore_sw, ignore_lr, antenna);
            if local.on != Receiving::None && local.over != Sending::None {
                result.push(local);
            }
        }
        let effective = self.effective_distance(me, sender);
        if effective > sender.range as f32 && antenna.is_null() {
            return result;
        }
        let sending_sw = sender.can_use_sw && (sender.tangent_over == Sending::Sw || ignore_sw);
        let sending_lr = sender.can_use_lr && (sender.tangent_over == Sending::Lr || ignore_lr);
        if sending_sw || sending_lr {
            let freq = &sender.current_tx_freq;
            for (f, sp) in &self.speakers {
                if f != freq {
                    continue;
                }
                let owner = sp.owner.as_ref().and_then(|n| self.clients.get(n));
                if owner.is_some_and(|o| o.nickname == sender.nickname) {
                    continue;
                }
                let pos = if sp.pos.is_null() {
                    owner.map_or([0.0; 3], ClientData::pos)
                } else {
                    sp.pos
                };
                if pos.is_null() || pos[2] < 0.0 {
                    continue;
                }
                result.push(ListedInfo {
                    over: if sender.tangent_over == Sending::Sw || ignore_sw { Sending::Sw } else { Sending::Lr },
                    on: Receiving::Ground,
                    volume: sp.volume,
                    stereo: StereoMode::Stereo,
                    radio_id: sp.radio_id.clone(),
                    pos,
                    wave_z: sp.wave_z,
                    vehicle: sp.vehicle.clone(),
                    antenna,
                });
            }
        }
        result
    }

    /// setGameClientMuteStatus with TFAR's serious mode on (we are always "in the game channel").
    #[must_use]
    pub fn should_mute(&self, sender: &ClientData, listed: Option<bool>) -> bool {
        if self.settings.disable_automatic_mute {
            return false;
        }
        let Some(me) = self.me() else {
            return true;
        };
        if sender.nickname == me.nickname {
            return false;
        }
        if (self.alive && self.is_alive(sender)) || me.is_spectating {
            let distance = me.pos().distance(sender.pos());
            let mute = distance > (sender.voice_volume + 15) as f32;
            if mute {
                let on_radio = listed.unwrap_or_else(|| !self.over_radio(sender, me, false, false).is_empty());
                return !on_radio;
            }
            false
        } else {
            true
        }
    }

    /// FREQ tokens (gameData::setFreqInfos).
    pub fn set_freq_infos(&mut self, t: &[&str]) {
        self.sw_freqs = parse_frequencies(t[1]);
        self.lr_freqs = parse_frequencies(t[2]);
        self.alive = t[3] == "true";
        self.my_voice_volume = parse_int(t[4]);
        self.waves_level = parse_num(t[6]);
        self.terrain_coef = parse_num(t[7]);
        self.global_volume = parse_num(t[8]);
        self.recv_dist_mult = parse_num(t[9]);
        self.speaker_distance = parse_num(t[10]);
    }

    /// SPEAKERS: radio_id \n freqs \n nickname \n pos \n volume \n vehicle [\n waveZ], \v separated.
    pub fn set_speakers(&mut self, data: &str) {
        let mut speakers = Vec::new();
        for speaker in data.split('\x0B') {
            if speaker.is_empty() {
                continue;
            }
            let parts: Vec<&str> = speaker.split('\x0A').collect();
            if parts.len() < 6 {
                break;
            }
            let nick = super::types::convert_nickname(parts[2]);
            let pos = parse_v3(parts[3]);
            let vehicle = VehicleDescriptor::parse(parts[5]).map(|v| v.0).unwrap_or_default();
            let wave_z = if parts.len() > 6 {
                parse_num(parts[6])
            } else if pos.is_null() {
                1.0
            } else {
                pos[2]
            };
            let data = SpeakerData {
                radio_id: parts[0].to_string(),
                owner: self.clients.contains_key(&nick).then_some(nick),
                pos,
                volume: parse_int(parts[4]),
                vehicle,
                wave_z,
            };
            for freq in parts[1].split('|') {
                speakers.push((freq.to_string(), data.clone()));
            }
        }
        self.speakers = speakers;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn client(n: &str, pos: V3) -> ClientData {
        let mut c = ClientData::new(n);
        c.position = pos;
        c.last_position_update = Instant::now();
        c
    }

    #[test]
    fn heard_on_sw_frequency() {
        let mut st = State::default();
        st.set_my_nick("me");
        st.sw_freqs = parse_frequencies("[\"43.1|7|0|TFAR_anprc152_1\"]");
        let mut me = client("me", [0.0, 0.0, 10.0]);
        me.can_use_sw = true;
        st.clients.insert("me".into(), me.clone());
        let mut s = client("him", [1000.0, 0.0, 10.0]);
        s.can_use_sw = true;
        s.tangent_over = Sending::Sw;
        s.current_tx_freq = "43.1".into();
        s.range = 5000;
        let l = st.over_radio(&s, &me, false, false);
        assert_eq!(l.len(), 1);
        assert_eq!(l[0].on, Receiving::Sw);
        assert_eq!(l[0].volume, 7);
        s.range = 500;
        assert!(st.over_radio(&s, &me, false, false).is_empty());
    }
}
