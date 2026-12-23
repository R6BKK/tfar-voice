//! Who is heard outside a mission: the people in our channel, or in the briefing those on the list.

use std::collections::BTreeSet;
use std::time::{Duration, Instant};

use acre2_voice_client::audio::{Renderer, StereoFrame, StreamInfo};
use acre2_voice_codec::FrameKind;
use acre2_voice_proto::{ChannelKey, MatchedTarget, PeerId, Target, TxId};
use tfar_voice::plugin::{Action, Place, commands, render::TfarRenderer, state};
use tfar_voice::routing;

/// Whether we hear someone with that Steam ID who talks into that voice server channel.
fn hears(uid: &str, channel: &str) -> bool {
    let info = StreamInfo {
        speaker: PeerId(7),
        speaker_external_id: uid.into(),
        tx: TxId(0),
        matched: vec![MatchedTarget::Channel(ChannelKey::new(channel).unwrap())],
        metadata: vec![],
    };
    let mut out = StereoFrame::new(4);
    TfarRenderer::new().render(&info, FrameKind::Audio, &mut [0.5; 4], &mut out);
    out.left.iter().any(|s| *s != 0.0)
}

fn list(uids: &[&str]) -> Vec<Action> {
    commands::briefing("Alpha", uids.iter().map(ToString::to_string))
}

/// Where our voice goes, and what we listen to.
fn routes() -> (Vec<String>, Vec<String>) {
    let st = state();
    let to = routing::targets(&st, "me", None).into_iter().map(|t| match t {
        Target::Channel(k) => k.to_string(),
        Target::Spatial { .. } => panic!(),
    });
    (to.collect(), routing::channels(&st, &BTreeSet::new()).into_iter().collect())
}

/// Where we are, and whether that is in a briefing or mission.
fn here() -> (Place, bool) {
    let st = state();
    (st.place(), st.playing())
}

#[test]
fn voice_follows_the_game() {
    assert_eq!(here(), (Place::Channel, false));
    assert_eq!(routes(), (vec![], vec![]), "in no channel yet: silence");
    assert!(!hears("111", "l:1;"));

    state().channel = Some("l:1;".into());
    assert_eq!(routes(), (vec!["l:1;".into()], vec!["l:1;".into()]));
    assert!(hears("111", "l:1;"));
    assert!(!hears("111", "l:2;") && !hears("111", "l:11;") && !hears("111", "v:111"));
    state().channel_volume = 0.0;
    assert!(!hears("111", "l:1;"));
    state().channel_volume = 1.0;

    // ---- the briefing starts
    let actions = list(&["111", "222"]);
    assert!(actions.contains(&Action::Identity { nick: "Alpha".into(), volume: 20 }), "the microphone needs a name");
    assert!(list(&["111", "222"]).is_empty(), "same name: nothing to announce again");
    assert_eq!(here(), (Place::Briefing, true));
    assert_eq!(routes(), (vec!["v:me".into()], vec!["v:111".into(), "v:222".into()]));
    assert!(hears("111", "v:111"), "same side");
    assert!(!hears("333", "v:333"), "other side");
    list(&["333"]);
    assert!(!hears("111", "v:111") && hears("333", "v:333"), "the list follows a side switch");
    list(&[]);
    assert_eq!(here().0, Place::Briefing, "alone on a side is a briefing too");

    // ---- left it again
    state().briefing.as_mut().unwrap().1 = Instant::now().checked_sub(Duration::from_secs(6)).unwrap();
    assert_eq!(here(), (Place::Channel, false));
    assert!(!hears("333", "v:333") && hears("333", "l:1;"));

    // ---- the mission
    list(&["111"]);
    commands::call("DFRAME~");
    assert_eq!(here(), (Place::Mission, true));
    assert!(!hears("111", "v:111") && !hears("111", "l:1;"), "TFAR decides now, not the list or the channel");
    assert_eq!(routes().0, ["v:me"]);

    // ---- an admin calls everyone into the channels
    state().channels_only = true;
    assert_eq!(here(), (Place::Channel, true));
    assert!(hears("111", "l:1;"));
    assert_eq!(routes().1, ["l:1;"]);
    state().channels_only = false;

    // ---- the mission ends, or Arma crashes
    state().briefing = None;
    commands::call("MISSIONEND~");
    assert_eq!(here(), (Place::Channel, false));
    assert!(state().mission_ended);
    assert!(hears("111", "l:1;"));
    commands::call("DFRAME~");
    assert!(!state().mission_ended);
    state().last_command = Instant::now().checked_sub(Duration::from_secs(60)).unwrap();
    commands::tick(&mut Vec::new());
    assert_eq!(here(), (Place::Channel, false));
    assert!(!state().mission_ended, "not the end, only gone");
}
