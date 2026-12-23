//! How other players sound: plugin.cpp processVoiceData, run per received stream.

use std::collections::HashMap;

use acre2_voice_client::audio::{Renderer, StereoFrame, StreamInfo};
use acre2_voice_codec::FrameKind;
use acre2_voice_proto::MatchedTarget;

use super::playback::{CANT_SPEAK_GAIN, SPEAKER_GAIN};
use super::state::{ClientData, ListedInfo, Receiving, Sending, State, UNDERWATER_LEVEL};
use super::types::{StereoMode, Subtype, Vec3Ext};
use super::{Place, TxMeta, my_peer, sounds, state};
use crate::dsp::SAMPLE_RATE;
use crate::dsp::buffer::{StereoBuf, process_compressor, process_filter_stereo, process_radio_effect};
use crate::dsp::effects::{Compressor, Itd, RadioEffect, SimpleRadioEffect, UnderWaterRadioEffect};
use crate::dsp::filter::{Design, Filter};
use crate::dsp::spatial::{direct_speech_gains, simple_ild, volume_attenuation, volume_multiplier};

/// clientDataEffects: per speaker filter and effect state, created on use.
#[derive(Default)]
struct SpeakerFx {
    compressor: Compressor,
    radio_compressor: Compressor,
    sw: HashMap<String, SimpleRadioEffect>,
    lr: HashMap<String, SimpleRadioEffect>,
    airborne: HashMap<String, SimpleRadioEffect>,
    dd: HashMap<String, UnderWaterRadioEffect>,
    clunks: HashMap<String, Itd>,
    cant_speak: HashMap<String, Filter>,
    vehicle: HashMap<(String, i32), Filter>,
    speaker: HashMap<String, Filter>,
    phone: HashMap<String, Filter>,
    oi: HashMap<u8, Filter>,
    oi_strength: f32,
    oi_in_use: Option<u8>,
    oi_buffer: StereoBuf,
}

impl SpeakerFx {
    fn sw(&mut self, key: &str, generation: u32) -> &mut SimpleRadioEffect {
        let e = self.sw.entry(key.to_string()).or_insert_with(SimpleRadioEffect::personal);
        e.reset_if_new_transmission(generation);
        e
    }
    fn lr(&mut self, key: &str, generation: u32) -> &mut SimpleRadioEffect {
        let e = self.lr.entry(key.to_string()).or_insert_with(SimpleRadioEffect::long_range);
        e.reset_if_new_transmission(generation);
        e
    }
    fn airborne(&mut self, key: &str, generation: u32) -> &mut SimpleRadioEffect {
        let e = self.airborne.entry(key.to_string()).or_insert_with(SimpleRadioEffect::airborne);
        e.reset_if_new_transmission(generation);
        e
    }
    fn dd(&mut self, key: &str, generation: u32) -> &mut UnderWaterRadioEffect {
        let e = self.dd.entry(key.to_string()).or_default();
        e.reset_if_new_transmission(generation);
        e
    }
    fn clunk(&mut self, key: &str, generation: u32) -> &mut Itd {
        let e = self.clunks.entry(key.to_string()).or_default();
        e.reset_if_new_transmission(generation);
        e
    }
    fn cant_speak(&mut self, key: &str) -> &mut Filter {
        self.cant_speak
            .entry(key.to_string())
            .or_insert_with(|| Filter::new(Design::butterworth_low_pass(4, SAMPLE_RATE, 100.0), 2))
    }
    fn vehicle(&mut self, key: &str, loss: f32) -> &mut Filter {
        let lk = (loss * 1_000_000.0).round() as i32;
        self.vehicle.entry((key.to_string(), lk)).or_insert_with(|| {
            Filter::new(
                Design::butterworth_low_pass(2, SAMPLE_RATE, 20000.0 * (1.0 - f64::from(loss)) / 4.0),
                2,
            )
        })
    }
    fn speaker(&mut self, key: &str) -> &mut Filter {
        self.speaker
            .entry(key.to_string())
            .or_insert_with(|| Filter::new(Design::butterworth_band_pass(1, SAMPLE_RATE, 2000.0, 1000.0), 2))
    }
    fn phone(&mut self, key: &str) -> &mut Filter {
        self.phone
            .entry(key.to_string())
            .or_insert_with(|| Filter::new(Design::butterworth_band_pass(2, SAMPLE_RATE, 1850.0, 1550.0), 2))
    }
    fn reset_voices(&mut self) {
        self.cant_speak.clear();
        self.vehicle.clear();
    }
}

fn effect_error_from_distance(over: Sending, distance: f32, sender: &ClientData) -> f32 {
    let max = match over {
        Sending::Sw | Sending::Lr => sender.range as f32,
        _ => 1.0,
    };
    distance / max
}

#[derive(Default)]
pub struct TfarRenderer {
    fx: HashMap<String, SpeakerFx>,
    buf: StereoBuf,
    orig: StereoBuf,
    radio: StereoBuf,
}

impl TfarRenderer {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// processVoiceData. Leaves the processed audio in self.buf; false for silence.
    fn process_voice(&mut self, st: &State, sender: &ClientData, me: &ClientData, from_mic: bool) -> bool {
        let s = &st.settings;
        let is_me = sender.nickname == me.nickname;
        let alive = st.alive;
        let generation = sender.effect_generation;
        let fx = self.fx.entry(sender.nickname.clone()).or_default();
        let buf = &mut self.buf;

        if s.mute_spectators && me.is_spectating && sender.is_spectating {
            return false;
        }
        let not_hearable_np = me.is_spectating
            && ((sender.is_enemy && s.spectator_not_hear_enemies)
                || (!sender.is_enemy && !s.spectator_can_hear_friendlies));
        let hearable_pure = me.is_spectating && sender.is_spectating;
        let hearable_spec = hearable_pure || !not_hearable_np;
        if !hearable_spec && (!alive || !st.is_alive(sender)) {
            return false;
        }
        let my_pos = me.pos();
        buf.apply_gain(sender.voice_volume_multiplier);

        let listed: Vec<ListedInfo> = if sender.is_spectating {
            Vec::new()
        } else {
            st.over_radio(sender, me, false, false)
        };
        if !from_mic && !is_me && st.should_mute(sender, Some(!listed.is_empty())) {
            fx.reset_voices();
            return false;
        }
        let has_radio = listed
            .iter()
            .any(|i| !(from_mic && i.on == Receiving::Intercom));
        if has_radio {
            self.orig.copy_from(buf);
        }
        let should_hear = sender.can_speak && me.can_speak;
        let my_veh = &me.vehicle;
        let his_veh = &sender.vehicle;
        let vehicle_loss = (my_veh.isolation + his_veh.isolation).clamp(0.0, 0.99);
        let same_vehicle = my_veh.name == his_veh.name && my_veh.name != "no";
        let sender_pos = sender.pos();
        let distance = my_pos.distance(sender_pos) + 2.0 * sender.object_interception as f32;

        // ---- direct speech
        if !is_me && !sender.is_spectating && !not_hearable_np && distance <= (sender.voice_volume + 15) as f32 {
            if should_hear {
                if vehicle_loss < 0.01 || same_vehicle {
                    if !same_vehicle && sender.object_interception > 0 {
                        let strength = s.object_interception_strength;
                        if strength != fx.oi_strength {
                            fx.oi.clear();
                            fx.oi_strength = strength;
                        }
                        let count = sender.object_interception.clamp(0, 5) as u8;
                        let created = !fx.oi.contains_key(&count);
                        let cutoff = (2000.0 - f64::from(count) * f64::from(strength)).max(50.0);
                        let filter = fx
                            .oi
                            .entry(count)
                            .or_insert_with(|| Filter::new(Design::butterworth_low_pass(2, SAMPLE_RATE, cutoff), 2));
                        let needs_seed = created || fx.oi_in_use != Some(count);
                        fx.oi_in_use = Some(count);
                        if needs_seed && !fx.oi_buffer.is_empty() {
                            let mut seed = fx.oi_buffer.clone();
                            process_filter_stereo(&mut seed, 1.0, filter, false);
                        }
                        fx.oi_buffer.copy_from(buf);
                        process_filter_stereo(buf, 1.0, filter, true);
                    } else {
                        fx.oi_in_use = None;
                        fx.oi_buffer.copy_from(buf);
                    }
                } else {
                    let g = volume_attenuation(distance, should_hear, sender.voice_volume as f32, 1.0 - vehicle_loss)
                        * (1.0 - vehicle_loss).powf(1.2);
                    process_filter_stereo(buf, g, fx.vehicle("local_vehicle", vehicle_loss), true);
                }
            } else {
                let g = volume_attenuation(distance, should_hear, sender.voice_volume as f32, 1.0) * CANT_SPEAK_GAIN;
                process_filter_stereo(buf, g, fx.cant_speak("local_cantspeak"), true);
            }
            let rel = my_pos.direction_to(sender_pos);
            let view = me.view_dir;
            fx.clunk("voice_clunk", generation).process(buf, rel, view.to_angle());
            let (gl, gr) = direct_speech_gains(
                my_pos,
                view,
                sender_pos,
                sender.view_dir,
                should_hear,
                sender.voice_volume,
                s.voice_cone,
            );
            buf.apply_stereo_gain(gl, gr);
            process_compressor(&mut fx.compressor, buf);
        } else if !hearable_pure {
            buf.set_null();
        }

        // ---- radios and speakers
        if has_radio {
            process_compressor(&mut fx.radio_compressor, &mut self.orig);
        }
        let radio_distance = if has_radio { st.effective_distance(me, sender) } else { 0.0 };
        let subtype = Subtype::parse(&sender.current_tx_subtype);
        for info in &listed {
            if from_mic && info.on == Receiving::Intercom {
                continue;
            }
            let radio = &mut self.radio;
            radio.copy_from(&self.orig);
            let mut volume = volume_multiplier(info.volume as f32);
            if matches!(info.on, Receiving::Sw | Receiving::Lr) {
                if s.headset_lowered {
                    volume *= 0.1;
                }
                let loss = info.antenna.loss;
                match subtype {
                    Subtype::Digital => {
                        if info.over == Sending::Sw {
                            let err = loss.min(effect_error_from_distance(info.over, radio_distance, sender));
                            let e = fx.sw(&info.radio_id, generation);
                            e.set_error_level(err);
                            process_radio_effect(radio, volume * 0.35, e, info.stereo);
                        } else {
                            let uw = my_pos.distance_underwater(sender_pos);
                            let nd = my_pos.distance(sender_pos);
                            let range = sender.range as f32;
                            let err = ((uw * (range / st.distance_for_diver_radio()) + (nd - uw)) / range).min(loss);
                            let e = fx.dd(&info.radio_id, generation);
                            e.set_error_level(err);
                            process_radio_effect(radio, volume * 0.35, e, info.stereo);
                        }
                    }
                    Subtype::Airborne => {
                        let err = loss.min(effect_error_from_distance(info.over, radio_distance, sender));
                        let e = fx.airborne(&info.radio_id, generation);
                        e.set_error_level(err);
                        process_radio_effect(radio, volume * 0.35, e, info.stereo);
                    }
                    Subtype::DigitalLr => {
                        let err = loss.min(effect_error_from_distance(info.over, radio_distance, sender));
                        let e = fx.lr(&info.radio_id, generation);
                        e.set_error_level(err);
                        process_radio_effect(radio, volume * 0.35, e, info.stereo);
                    }
                    Subtype::Phone => {
                        process_filter_stereo(radio, volume * 10.0, fx.phone(&info.radio_id), true);
                    }
                    _ => radio.set_null(),
                }
            }
            if info.on == Receiving::Ground {
                let from_radio = my_pos.distance(info.pos);
                let same_as_me = my_veh.name == info.vehicle.name;
                let radio_loss = if same_as_me {
                    0.0
                } else {
                    (my_veh.isolation + info.vehicle.isolation).clamp(0.0, 0.99)
                };
                process_filter_stereo(radio, SPEAKER_GAIN, fx.speaker(&info.radio_id), true);
                let speaker_distance = if info.volume < 20 {
                    (info.volume as f32 / 10.0) * st.speaker_distance
                } else {
                    info.volume as f32 * 1.9
                };
                if radio_loss < 0.01 || same_vehicle {
                    radio.apply_gain(volume_attenuation(from_radio, should_hear, speaker_distance, 1.0));
                } else {
                    let g = volume_attenuation(from_radio, should_hear, speaker_distance, 1.0 - radio_loss)
                        * (1.0 - radio_loss).powf(1.2);
                    process_filter_stereo(radio, g, fx.vehicle(&info.radio_id, radio_loss), true);
                }
                if info.wave_z < UNDERWATER_LEVEL {
                    process_filter_stereo(radio, CANT_SPEAK_GAIN, fx.cant_speak(&info.radio_id), true);
                }
                let err = info.antenna.loss.min(effect_error_from_distance(info.over, radio_distance, sender));
                let e = fx.sw(&info.radio_id, generation);
                e.set_error_level(err);
                process_radio_effect(radio, volume * 0.35, e, info.stereo);
                let rel = my_pos.direction_to(info.pos);
                let view_angle = me.view_dir.to_angle();
                fx.clunk(&info.radio_id, generation).process(radio, rel, view_angle);
                let (gl, gr) = simple_ild(rel, view_angle);
                radio.apply_stereo_gain(gl, gr);
            } else if info.on == Receiving::Intercom {
                let mut iv = s.intercom_volume;
                if s.headset_lowered {
                    iv *= 0.1;
                }
                if listed.iter().any(|x| x.on == Receiving::Lr && x.volume > 2) {
                    iv *= 1.0 - s.intercom_ducking;
                }
                let e = fx.lr("intercom", generation);
                e.set_error_level(0.0);
                process_radio_effect(radio, iv, e, StereoMode::Stereo);
            }
            radio.mix_into(&mut self.buf);
        }
        self.buf.apply_gain(st.global_volume);
        true
    }
}

impl Renderer for TfarRenderer {
    fn render(&mut self, info: &StreamInfo, _kind: FrameKind, mono: &mut [f32], out: &mut StereoFrame) {
        let st = state();
        let from_mic = my_peer() == Some(info.speaker);
        // Outside a mission, everyone we hear sounds the same.
        let plain = match st.place() {
            Place::Mission => None,
            Place::Briefing => Some(st.briefing_hears(&info.speaker_external_id)),
            Place::Channel => Some(
                info.matched.iter().any(|m| matches!(m, MatchedTarget::Channel(c) if Some(c.as_str()) == st.channel.as_deref())),
            ),
        };
        if let Some(heard) = plain {
            if heard && !from_mic {
                let gain = 0.7 * st.channel_volume;
                out.add_mono(mono, gain, gain);
            }
            return;
        }
        let nick = if from_mic {
            Some(st.my_nick.clone())
        } else {
            st.peers
                .get(&info.speaker)
                .cloned()
                .or_else(|| TxMeta::decode(&info.metadata).map(|m| super::types::convert_nickname(&m.nick)))
        };
        let Some(nick) = nick else { return };
        let (Some(sender), Some(me)) = (st.clients.get(&nick), st.me()) else {
            return;
        };
        if from_mic && (!st.alive || st.speakers.is_empty()) {
            return;
        }
        self.buf.set_mono(mono);
        if self.process_voice(&st, sender, me, from_mic) {
            for (o, s) in out.left.iter_mut().zip(&self.buf.l) {
                *o += s / 32768.0;
            }
            for (o, s) in out.right.iter_mut().zip(&self.buf.r) {
                *o += s / 32768.0;
            }
        }
    }

    fn finish(&mut self, out: &mut StereoFrame) {
        sounds().mix(&mut out.left, &mut out.right);
    }

    fn stream_removed(&mut self, info: &StreamInfo) {
        let st = state();
        if let Some(nick) = st.peers.get(&info.speaker)
            && !st.clients.contains_key(nick)
        {
            self.fx.remove(nick);
        }
    }
}
