//! A page on this computer, for this computer only. The page brings a random key that every
//! request has to carry, so other web sites opened in the same browser can't use it.

use std::io;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::runtime::Handle;

use crate::icon::{Colour, ico};

const MAX_HEAD: usize = 16_384;
const MAX_BODY: usize = 65_536;

pub trait Site: Send + Sync + 'static {
    /// `/*common.css*/` and `/*common.js*/` in it are replaced by what the programs' pages share,
    /// and `__ICON__` by the program's icon in this colour.
    fn page(&self) -> &'static str;
    fn colour(&self) -> Colour;
    /// GET /api/<what>: JSON, or None if there is no such thing.
    fn get(&self, what: &str) -> Option<String>;
    /// POST /api/do with a JSON list of texts: the action and what belongs to it. The answer is
    /// shown to the user.
    fn run(&self, words: &[String]) -> Result<String, String>;
}

static ENDING: AtomicBool = AtomicBool::new(false);
/// When a page last asked for something.
static ASKED: Mutex<Option<Instant>> = Mutex::new(None);

/// The program ends, so its windows close. They hear of it the next time they ask, which is why
/// this waits a moment if there are any.
pub fn goodbye() {
    let asked = || ASKED.lock().ok().and_then(|a| *a);
    if asked().is_none_or(|t| t.elapsed() > Duration::from_secs(4)) {
        return;
    }
    ENDING.store(true, Relaxed);
    let start = Instant::now();
    // A little longer after the first one: there may be a second window.
    let told = || asked().is_some_and(|t| t > start && t.elapsed() > Duration::from_millis(250));
    while start.elapsed() < Duration::from_millis(1500) && !told() {
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Serves the page on the first free port of the list and returns it.
pub fn serve(runtime: &Handle, ports: &[u16], site: Arc<dyn Site>) -> io::Result<u16> {
    let mut last = io::Error::from(io::ErrorKind::InvalidInput);
    for port in ports {
        let listener = std::net::TcpListener::bind(("127.0.0.1", *port)).and_then(|l| l.set_nonblocking(true).map(|()| l));
        match listener {
            Ok(l) => {
                let port = l.local_addr()?.port();
                let _inside = runtime.enter();
                let listener = TcpListener::from_std(l)?;
                let key: Arc<str> = crate::login::secret().into();
                runtime.spawn(accept(listener, port, key, site));
                return Ok(port);
            }
            Err(e) => last = io::Error::new(e.kind(), format!("127.0.0.1:{port}: {e}")),
        }
    }
    Err(last)
}

async fn accept(listener: TcpListener, port: u16, key: Arc<str>, site: Arc<dyn Site>) {
    loop {
        if let Ok((stream, _)) = listener.accept().await {
            let (key, site) = (key.clone(), site.clone());
            tokio::spawn(tokio::time::timeout(Duration::from_secs(10), handle(stream, port, key, site)));
        } else {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }
}

struct Request {
    line: String,
    head: String,
    body: Vec<u8>,
}

impl Request {
    async fn read(stream: &mut TcpStream) -> io::Result<Option<Self>> {
        let mut buf = Vec::new();
        let end = loop {
            if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                break i;
            }
            if buf.len() > MAX_HEAD || stream.read_buf(&mut buf).await? == 0 {
                return Ok(None);
            }
        };
        let head = String::from_utf8_lossy(&buf[..end]).into_owned();
        let mut request = Self {
            line: head.lines().next().unwrap_or_default().to_string(),
            head,
            body: buf.split_off(end + 4),
        };
        let length = request.header("content-length").parse::<usize>().unwrap_or(0).min(MAX_BODY);
        while request.body.len() < length {
            if stream.read_buf(&mut request.body).await? == 0 {
                break;
            }
        }
        Ok(Some(request))
    }

    fn header(&self, name: &str) -> &str {
        self.head
            .lines()
            .skip(1)
            .filter_map(|l| l.split_once(':'))
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map_or("", |(_, v)| v.trim())
    }
}

fn base64(data: &[u8]) -> String {
    const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for three in data.chunks(3) {
        let n = three.iter().fold(0, |n, b| n << 8 | u32::from(*b)) << (8 * (3 - three.len()));
        for i in 0..4 {
            out.push(if i <= three.len() { LETTERS[(n >> (18 - 6 * i) & 63) as usize].into() } else { '=' });
        }
    }
    out
}

fn answer(r: &Request, port: u16, key: &str, site: &dyn Site) -> (&'static str, &'static str, String) {
    if r.header("host") != format!("127.0.0.1:{port}") && r.header("host") != format!("localhost:{port}") {
        // A web site whose name was pointed at 127.0.0.1.
        return ("403 Forbidden", "text/plain", "wrong host".into());
    }
    let mut words = r.line.split(' ');
    let (method, path) = (words.next().unwrap_or_default(), words.next().unwrap_or_default());
    if method == "GET" && path == "/" {
        let page = site.page().replace("/*common.css*/", include_str!("common.css"));
        let page = page.replace("/*common.js*/", include_str!("common.js"));
        let page = page.replace("__ICON__", &format!("data:image/x-icon;base64,{}", base64(&ico(site.colour()))));
        return ("200 OK", "text/html", page.replace("__KEY__", key));
    }
    if r.header("x-key") != key {
        return ("401 Unauthorized", "text/plain", "wrong key".into());
    }
    if let Ok(mut asked) = ASKED.lock() {
        *asked = Some(Instant::now());
    }
    if ENDING.load(Relaxed) {
        return ("410 Gone", "text/plain", String::new());
    }
    match (method, path) {
        ("GET", p) if p.starts_with("/api/") => {
            if let Some(json) = site.get(&p["/api/".len()..]) {
                return ("200 OK", "application/json", json);
            }
        }
        ("POST", "/api/do") => {
            return match serde_json::from_slice::<Vec<String>>(&r.body) {
                Ok(words) => match site.run(&words) {
                    Ok(text) => ("200 OK", "text/plain", text),
                    Err(e) => ("400 Bad Request", "text/plain", e),
                },
                Err(e) => ("400 Bad Request", "text/plain", e.to_string()),
            };
        }
        _ => {}
    }
    ("404 Not Found", "text/plain", "not found".into())
}

async fn handle(mut stream: TcpStream, port: u16, key: Arc<str>, site: Arc<dyn Site>) -> io::Result<()> {
    let Some(request) = Request::read(&mut stream).await? else { return Ok(()) };
    // Clicks may take a moment, e.g. to open a sound device.
    let (status, kind, text) = tokio::task::spawn_blocking(move || answer(&request, port, &key, site.as_ref()))
        .await
        .unwrap_or(("500 Internal Server Error", "text/plain", "that went wrong, see the log".into()));
    let response = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {kind}; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\
         Cache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nX-Frame-Options: DENY\r\n\
         Content-Security-Policy: default-src 'none'; style-src 'unsafe-inline'; script-src 'unsafe-inline'; \
         img-src data:; connect-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'\r\n\r\n{text}",
        text.len()
    );
    stream.write_all(response.as_bytes()).await?;
    stream.shutdown().await
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};

    use super::*;

    struct Test;
    impl Site for Test {
        fn page(&self) -> &'static str {
            "<link href=\"__ICON__\"><script>const KEY = \"__KEY__\";</script>"
        }
        fn colour(&self) -> Colour {
            [1, 2, 3]
        }
        fn get(&self, what: &str) -> Option<String> {
            (what == "state").then(|| "{\"a\":1}".into())
        }
        fn run(&self, words: &[String]) -> Result<String, String> {
            match words {
                [a, b] if a == "say" => Ok(b.clone()),
                _ => Err("what?".into()),
            }
        }
    }

    fn http(port: u16, host: &str, key: &str, line: &str, body: &str) -> String {
        let mut s = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        write!(s, "{line} HTTP/1.1\r\nHost: {host}\r\nX-Key: {key}\r\nContent-Length: {}\r\n\r\n{body}", body.len()).unwrap();
        let mut out = String::new();
        s.read_to_string(&mut out).unwrap();
        out
    }

    #[test]
    fn only_the_page_itself_gets_in() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let port = serve(rt.handle(), &[0], Arc::new(Test)).unwrap();
        let host = format!("127.0.0.1:{port}");
        let page = http(port, &host, "", "GET /", "");
        let key = page.split("KEY = \"").nth(1).unwrap().split('"').next().unwrap();
        assert!(page.starts_with("HTTP/1.1 200") && key.len() == 32);
        assert!(!page.to_lowercase().contains("access-control"));
        // The start of every .ico file with five pictures.
        assert!(page.contains("href=\"data:image/x-icon;base64,AAABAAUAEBAAAAEAIA"), "{}", &page[..700]);
        assert_eq!(["", "M", "Ma", "Man"].map(|t| base64(t.as_bytes())), ["", "TQ==", "TWE=", "TWFu"]);

        assert!(http(port, &host, key, "GET /api/state", "").ends_with("{\"a\":1}"));
        assert!(http(port, &host, key, "POST /api/do", "[\"say\",\"é \\\"x\\\"\\n\"]").ends_with("é \"x\"\n"));
        assert!(http(port, &host, key, "POST /api/do", "[\"other\"]").starts_with("HTTP/1.1 400"));
        assert!(http(port, &host, key, "POST /api/do", "say\nx").starts_with("HTTP/1.1 400"));
        assert!(http(port, &host, key, "GET /api/other", "").starts_with("HTTP/1.1 404"));

        for wrong in ["", "guess", "__KEY__"] {
            for line in ["GET /api/state", "POST /api/do", "OPTIONS /api/do"] {
                let a = http(port, &host, wrong, line, "[\"say\",\"x\"]");
                assert!(a.starts_with("HTTP/1.1 401") && !a.to_lowercase().contains("access-control"), "{a}");
            }
        }
        for line in ["GET /", "GET /api/state", "POST /api/do"] {
            let a = http(port, "evil.example", key, line, "[\"say\",\"x\"]");
            assert!(a.starts_with("HTTP/1.1 403") && !a.contains(key));
        }

        // Taken ports are skipped.
        let next = serve(rt.handle(), &[port, 0], Arc::new(Test)).unwrap();
        assert_ne!(next, port);
        assert!(serve(rt.handle(), &[port], Arc::new(Test)).unwrap_err().to_string().contains(&port.to_string()));
    }
}
