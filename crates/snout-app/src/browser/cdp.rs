//! A client of Chromium's debugging protocol: JSON messages over one WebSocket to the browser,
//! which carries every page of it, each under a session of its own.
//!
//! Two threads own the socket, so nothing on the UI thread waits for the browser: one writes
//! what [`Client::send`] is given, the other reads, makes the pictures ready to draw, and hands
//! everything on as [`Event`]s. A picture is acknowledged only once it is ready: the browser
//! holds the next ones back until then, so a slow machine gets fewer pictures, not late ones.

use std::collections::HashMap;
use std::io::{Read as _, Write as _};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak, mpsc};
use std::time::Duration;

use base64::Engine as _;
use futures::channel::mpsc::{UnboundedReceiver, unbounded};
use gpui::{Image, ImageFormat, RenderImage, SvgRenderer};
use serde_json::{Value, json};
use snout_host::Host;
use tungstenite::protocol::Role;
use tungstenite::{Message, WebSocket};

/// A picture of a page, ready to draw.
pub struct Frame {
    pub session: String,
    pub image: Arc<RenderImage>,
    /// The page's size it shows, in the page's own pixels.
    pub width: f32,
    pub height: f32,
}

pub enum Event {
    /// The answer to the message [`Client::send`] gave this id.
    Answer {
        id: u64,
        result: Result<Value, String>,
    },
    Frame(Frame),
    /// The picture [`Client::shoot`] asked for with this id, if the page could be taken.
    Shot {
        id: u64,
        frame: Option<Frame>,
    },
    /// Anything else the browser tells of.
    Notice {
        session: Option<String>,
        method: String,
        params: Value,
    },
    /// The browser is gone, or let go of us. Nothing comes after it.
    Closed,
}

/// The page a picture was asked of, and the size it was given.
type Asked = (String, (f32, f32));

struct Inner {
    out: mpsc::Sender<String>,
    next: AtomicU64,
    closed: AtomicBool,
    /// The pictures asked for and not here yet, by the message's id.
    shots: Mutex<HashMap<u64, Asked>>,
}

impl Inner {
    fn new(out: mpsc::Sender<String>) -> Self {
        Self { out, next: AtomicU64::new(1), closed: AtomicBool::new(false), shots: Mutex::default() }
    }

    fn send(&self, session: Option<&str>, method: &str, params: Value) -> u64 {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        self.send_as(id, session, method, params);
        id
    }

    fn send_as(&self, id: u64, session: Option<&str>, method: &str, params: Value) {
        let mut message = json!({ "id": id, "method": method, "params": params });
        if let Some(s) = session {
            message["sessionId"] = s.into();
        }
        let _ = self.out.send(message.to_string());
    }
}

/// The connection. It closes when the last clone goes.
#[derive(Clone)]
pub struct Client(Arc<Inner>);

impl Client {
    /// Connect to the browser listening on `port` of `host`, at `path` when it is known. Waits
    /// for the browser, so not on the UI thread.
    pub fn connect(
        host: &dyn Host,
        port: u16,
        path: Option<&str>,
        svg: SvgRenderer,
    ) -> Result<(Client, UnboundedReceiver<Event>), String> {
        let path = match path {
            Some(p) => p.to_owned(),
            None => browser_path(host, port)?,
        };
        let stream = host.connect_tcp(port, Duration::from_secs(2)).map_err(|e| e.to_string())?;
        let writer = stream.try_clone().map_err(|e| e.to_string())?;
        let (mut reader, _) =
            tungstenite::client(format!("ws://127.0.0.1:{port}{path}"), stream).map_err(|e| e.to_string())?;
        let (out, messages) = mpsc::channel::<String>();
        let inner = Arc::new(Inner::new(out));
        std::thread::spawn(move || {
            let mut socket = WebSocket::from_raw_socket(writer, Role::Client, None);
            while let Ok(text) = messages.recv() {
                if socket.send(Message::text(text)).is_err() {
                    break;
                }
            }
            // No client is left: this ends the reader too.
            let _ = socket.get_ref().shutdown();
        });
        let (tx, events) = unbounded();
        // Not a client itself, or the connection would hold itself open.
        let weak = Arc::downgrade(&inner);
        std::thread::spawn(move || {
            loop {
                match reader.read() {
                    Ok(Message::Text(text)) => {
                        if let Some(event) = read(&text, &svg, &weak)
                            && tx.unbounded_send(event).is_err()
                        {
                            break;
                        }
                    }
                    Ok(Message::Close(_)) | Err(_) => break,
                    Ok(_) => {}
                }
            }
            if let Some(inner) = weak.upgrade() {
                inner.closed.store(true, Ordering::Release);
            }
            let _ = tx.unbounded_send(Event::Closed);
        });
        Ok((Client(inner), events))
    }

    /// Send a message to the page of `session` (none: to the browser). Its answer comes as an
    /// [`Event::Answer`] with the id returned.
    pub fn send(&self, session: Option<&str>, method: &str, params: Value) -> u64 {
        self.0.send(session, method, params)
    }

    /// Ask for a picture of the page of `session` as it is now, `size` big: it comes as an
    /// [`Event::Shot`]. The pictures the page sends by itself are fast, but the last one of a
    /// change is not certain to come.
    pub fn shoot(&self, session: &str, size: (f32, f32)) -> u64 {
        let id = self.0.next.fetch_add(1, Ordering::Relaxed);
        // Noted first: the answer comes on another thread.
        if let Ok(mut shots) = self.0.shots.lock() {
            shots.insert(id, (session.to_owned(), size));
        }
        let how = json!({ "format": "jpeg", "quality": 85, "optimizeForSpeed": true });
        self.0.send_as(id, Some(session), "Page.captureScreenshot", how);
        id
    }

    /// A client of a browser the test plays: what is sent arrives at the receiver.
    #[cfg(test)]
    pub fn played() -> (Client, mpsc::Receiver<String>) {
        let (out, sent) = mpsc::channel();
        (Client(Arc::new(Inner::new(out))), sent)
    }

    pub fn closed(&self) -> bool {
        self.0.closed.load(Ordering::Acquire)
    }
}

/// What a message from the browser says.
fn read(text: &str, svg: &SvgRenderer, client: &Weak<Inner>) -> Option<Event> {
    let mut v: Value = serde_json::from_str(text).ok()?;
    if let Some(id) = v["id"].as_u64() {
        let shot = client.upgrade().and_then(|c| c.shots.lock().ok()?.remove(&id));
        if let Some((session, (width, height))) = shot {
            let image = picture(&v["result"], svg);
            return Some(Event::Shot { id, frame: image.map(|image| Frame { session, image, width, height }) });
        }
        let result = match v.get("error") {
            Some(e) => Err(e["message"].as_str().unwrap_or_default().to_owned()),
            None => Ok(v["result"].take()),
        };
        return Some(Event::Answer { id, result });
    }
    let method = v["method"].as_str()?.to_owned();
    let session = v["sessionId"].as_str().map(str::to_owned);
    let params = v["params"].take();
    if method != "Page.screencastFrame" {
        return Some(Event::Notice { session, method, params });
    }
    let session = session?;
    let image = picture(&params, svg);
    // Also for one that could not be read: the browser would wait for it for ever.
    if let Some(client) = client.upgrade() {
        client.send(Some(&session), "Page.screencastFrameAck", json!({ "sessionId": params["sessionId"] }));
    }
    let size = |name: &str| params["metadata"][name].as_f64().unwrap_or_default() as f32;
    let (width, height) = (size("deviceWidth"), size("deviceHeight"));
    (width > 0. && height > 0.).then_some(())?;
    Some(Event::Frame(Frame { session, image: image?, width, height }))
}

/// The JPEG in the `data` of `v`, ready to draw.
fn picture(v: &Value, svg: &SvgRenderer) -> Option<Arc<RenderImage>> {
    let bytes = base64::engine::general_purpose::STANDARD.decode(v["data"].as_str()?).ok()?;
    Image::from_bytes(ImageFormat::Jpeg, bytes).to_image_data(svg.clone()).ok()
}

/// Where the browser on `port` of `host` answers for itself, as it says over HTTP.
fn browser_path(host: &dyn Host, port: u16) -> Result<String, String> {
    let mut stream = host.connect_tcp(port, Duration::from_millis(500)).map_err(|e| e.to_string())?;
    let ask = format!("GET /json/version HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n");
    stream.write_all(ask.as_bytes()).map_err(|e| e.to_string())?;
    let mut answer = Vec::new();
    let mut buf = [0; 4096];
    // It may keep the connection open after the answer: its JSON ends it.
    while answer.len() < 64 * 1024 {
        match stream.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => answer.extend_from_slice(&buf[..n]),
        }
        if let Some(path) = path_in(&String::from_utf8_lossy(&answer)) {
            return Ok(path);
        }
    }
    Err("not a browser's debugging port".to_owned())
}

/// The browser's path in the answer to `/json/version`, once all of it is there.
pub(crate) fn path_in(answer: &str) -> Option<String> {
    let (_, body) = answer.split_once("\r\n\r\n")?;
    let v: Value = serde_json::from_str(body.trim()).ok()?;
    let url = v["webSocketDebuggerUrl"].as_str()?;
    url.find("/devtools/").map(|at| url[at..].to_owned())
}
