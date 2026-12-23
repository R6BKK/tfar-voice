//! The hosted voice server relays broadcasts and channel voice between two players.

use std::net::SocketAddr;
use std::time::Duration;

use acre2_voice_client::{Authority, Client, ClientEvent};
use acre2_voice_proto::{ChannelKey, ServerMsg, Target, TxId};
use acre2_voice_server::{Config, Identity, Server};
use tfar_voice::plugin::{Broadcast, TxMeta};

async fn next_msg(rx: &mut tokio::sync::mpsc::Receiver<ClientEvent>) -> ServerMsg {
    loop {
        match tokio::time::timeout(Duration::from_secs(5), rx.recv()).await.expect("timeout").expect("closed") {
            ClientEvent::Message(m) => return m,
            _ => {}
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn broadcast_and_voice_relay() {
    let identity = Identity::generate().unwrap();
    let mut config = Config::new("secret-for-tests");
    config.bind = SocketAddr::from(([127, 0, 0, 1], 0));
    let server = Server::start(config, &identity).unwrap();
    let addr = format!("127.0.0.1:{}", server.local_addr().unwrap().port());
    let (auth, _ev) = Authority::connect(&addr, Some(identity.fingerprint()), "secret-for-tests").await.unwrap();
    let ta = auth.issue_token("A".to_string()).await.unwrap().token;
    let tb = auth.issue_token("B".to_string()).await.unwrap().token;
    let (a, mut _arx) = Client::connect(&addr, identity.fingerprint(), ta).await.unwrap();
    // By a name that has an IPv6 address as well, while the server listens on IPv4.
    let by_name = addr.replace("127.0.0.1", "localhost");
    let (b, mut brx) = Client::connect(&by_name, identity.fingerprint(), tb).await.unwrap();
    let key = ChannelKey::new("tfar").unwrap();
    a.set_subscriptions(vec![key.clone()]).unwrap();
    b.set_subscriptions(vec![key.clone()]).unwrap();
    tokio::time::sleep(Duration::from_millis(200)).await;

    let msg = Broadcast::Tangent("TANGENT\tPRESSED\t43.1\t5000\tdigital\t1\t0\tAlpha".into());
    a.broadcast(msg.encode()).unwrap();
    match next_msg(&mut brx).await {
        ServerMsg::Broadcast { speaker, data, .. } => {
            assert_eq!(speaker, a.peer_id());
            assert_eq!(Broadcast::decode(&data), Some(msg));
        }
        other => panic!("{other:?}"),
    }

    let meta = TxMeta { nick: "Alpha".into(), volume: 20 };
    a.start_transmission(TxId(0), vec![Target::Channel(key)], meta.encode()).unwrap();
    match next_msg(&mut brx).await {
        ServerMsg::TransmissionStarted { speaker, metadata, .. } => {
            assert_eq!(speaker, a.peer_id());
            assert_eq!(TxMeta::decode(&metadata), Some(meta));
        }
        other => panic!("{other:?}"),
    }
    a.send_voice(TxId(0), 0, 0, bytes::Bytes::from_static(&[0xf8, 0xff, 0xfe])).unwrap();
    let got_voice = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if let Some(ClientEvent::Voice(v)) = brx.recv().await {
                return v.speaker;
            }
        }
    })
    .await
    .unwrap();
    assert_eq!(got_voice, a.peer_id());
    drop((a, b));
    server.shutdown().await;
}
