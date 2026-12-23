//! Who is sent whose voice. In a channel, everyone talks and listens there. In a briefing or
//! mission, everyone speaks on a voice server channel of their own, and on the channel of the
//! frequency while a tangent is held; everyone subscribes to the players they may hear and to
//! the frequencies they are tuned to. So the server sends nobody else's voice.
//!
//! This only leaves out what the renderer would have thrown away: it still decides what is heard.

use std::collections::BTreeSet;

use acre2_voice_proto::{ChannelKey, Target};

use crate::plugin::state::ClientData;
use crate::plugin::types::Vec3Ext;
use crate::plugin::{Place, State};

/// The loudest TFAR voice (yelling), and what the renderer adds to it.
const LOUDEST: i32 = 60;
const RENDERER_EXTRA: f32 = 15.0;
/// Positions of far players are up to 4 seconds old, so subscribe well before they are in
/// earshot, and don't flap at the edge.
const MARGIN: f32 = 125.0;
const KEEP_MARGIN: f32 = 175.0;
/// The voice server's limit.
const MAX_CHANNELS: usize = 256;

fn player(uid: &str) -> String {
    format!("v:{uid}")
}

/// Several Arma servers can use one voice server, each with its own radio.
fn frequency(st: &State, freq: &str) -> String {
    format!("f:{}:{freq}", st.game)
}

/// Where our voice goes. `freq` is the frequency we hold a tangent for.
#[must_use]
pub fn targets(st: &State, my_uid: &str, freq: Option<&str>) -> Vec<Target> {
    let keys = match st.place() {
        Place::Channel => vec![st.channel.clone()],
        Place::Briefing | Place::Mission => vec![Some(player(my_uid)), freq.map(|f| frequency(st, f))],
    };
    keys.into_iter().flatten().filter_map(|k| ChannelKey::new(k).ok().map(Target::Channel)).collect()
}

/// Whether direct speech or intercom of this player could reach us.
fn may_hear(st: &State, me: &ClientData, c: &ClientData, subscribed: bool) -> bool {
    if st.settings.disable_automatic_mute {
        return true;
    }
    if c.is_spectating {
        return me.is_spectating;
    }
    if me.is_spectating {
        let deaf = if c.is_enemy {
            st.settings.spectator_not_hear_enemies
        } else {
            !st.settings.spectator_can_hear_friendlies
        };
        // A living spectator still hears the intercom.
        if deaf && !st.alive {
            return false;
        }
    } else if !st.alive {
        return false;
    }
    if c.vehicle.name == me.vehicle.name && me.vehicle.name != "no" && !me.vehicle.name.is_empty() {
        return true;
    }
    let margin = if subscribed { KEEP_MARGIN } else { MARGIN };
    me.pos().distance(c.pos()) <= c.voice_volume.max(LOUDEST) as f32 + RENDERER_EXTRA + margin
}

/// The channels to subscribe to. `current` are the ones we have.
#[must_use]
pub fn channels(st: &State, current: &BTreeSet<String>) -> BTreeSet<String> {
    match st.place() {
        Place::Channel => return st.channel.iter().cloned().collect(),
        Place::Briefing => {
            let uids = st.briefing_list().into_iter().flatten();
            return uids.filter(|u| !u.is_empty()).map(|u| player(u)).take(MAX_CHANNELS).collect();
        }
        Place::Mission => {}
    }
    let mut out = BTreeSet::new();
    out.extend(st.sw_freqs.keys().chain(st.lr_freqs.keys()).map(|f| frequency(st, f)));
    out.extend(st.speakers.iter().map(|(f, _)| frequency(st, f)));
    let Some(me) = st.me() else { return out };
    for (peer, uid) in &st.uids {
        let key = player(uid);
        let hear = match st.peers.get(peer).and_then(|nick| st.clients.get(nick)) {
            Some(c) => may_hear(st, me, c, current.contains(&key)),
            // Connected, but we don't know yet who it is.
            None => st.alive || me.is_spectating,
        };
        if hear && out.len() < MAX_CHANNELS {
            out.insert(key);
        }
    }
    out
}
