//! When the program ends, its windows hear of it and close.

use std::io::{Read, Write};
use std::sync::Arc;
use std::time::{Duration, Instant};

use tfar_voice_link::web::{Site, goodbye, serve};

struct Page;
impl Site for Page {
    fn page(&self) -> &'static str {
        "KEY = \"__KEY__\""
    }
    fn colour(&self) -> [u8; 3] {
        [0; 3]
    }
    fn get(&self, _: &str) -> Option<String> {
        Some("{}".into())
    }
    fn run(&self, _: &[String]) -> Result<String, String> {
        Ok(String::new())
    }
}

fn status(port: u16, key: &str, line: &str) -> String {
    let mut s = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
    write!(s, "{line} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nX-Key: {key}\r\n\r\n").unwrap();
    let mut out = String::new();
    s.read_to_string(&mut out).unwrap();
    out
}

#[test]
fn windows_hear_that_the_program_ends() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let port = serve(rt.handle(), &[0], Arc::new(Page)).unwrap();
    let start = Instant::now();
    goodbye();
    assert!(start.elapsed() < Duration::from_millis(100), "nobody has a window open, so nothing to wait for");
    let page = status(port, "", "GET /");
    let key = page.split('"').nth(1).unwrap().to_string();
    assert!(status(port, &key, "GET /api/state").starts_with("HTTP/1.1 200"));

    // Two windows that ask twice a second, and somebody without the key.
    let windows: Vec<_> = [100, 300]
        .map(|wait| {
            let key = key.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(wait));
                (status(port, &key, "GET /api/state"), status(port, "", "GET /api/state"))
            })
        })
        .into_iter()
        .collect();
    let start = Instant::now();
    goodbye();
    let took = start.elapsed();
    assert!(took > Duration::from_millis(300) && took < Duration::from_millis(900), "{took:?}");
    for w in windows {
        let (with_key, without) = w.join().unwrap();
        assert!(with_key.starts_with("HTTP/1.1 410") && without.starts_with("HTTP/1.1 401"), "{with_key} {without}");
    }
}
