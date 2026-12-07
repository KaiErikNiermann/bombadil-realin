//! A Chrome DevTools Protocol proxy that can carry out mouse input through the window system.
//!
//! The proxy sits between a CDP client (Bombadil) and Chrome's remote debugging port and
//! forwards every message unchanged, except input in [`InputMode::X11`]:
//! `Input.dispatchMouseEvent`, `Input.dispatchKeyEvent` and `Input.insertText` become
//! [`Pointer`] steps on the display Chrome runs on, and are answered once the page has seen the
//! resulting DOM events. Input with no X equivalent stays on CDP.

use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{BufWriter, Write as _};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex as StdMutex, PoisonError};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail};
use axum::Router;
use axum::body::Bytes;
use axum::extract::ws::{Message as DownMessage, WebSocket};
use axum::extract::{Request, State, WebSocketUpgrade};
use axum::http::{HeaderMap, Method, StatusCode, Uri, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{any, get};
use axum::serve::ListenerExt as _;
use futures_util::{SinkExt as _, StreamExt as _};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio::sync::{Mutex, mpsc, oneshot};
use tokio::task::JoinHandle;
use tokio_tungstenite::tungstenite::Message as UpMessage;
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;
use tracing::{info, warn};

use crate::eis::EisPointer;
use crate::health::Problems;
use crate::keys::{KeyEventParams, KeyTranslation, TextPiece, translate_key, translate_text};
use crate::translate::{DomEvent, MouseEventParams, ScreenPoint, Step, Translation, translate};
use crate::xinput::{Pointer, XCookie, XTestPointer};

/// How mouse and key events reach the browser.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum, serde::Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum InputMode {
    /// Forwarded to Chrome over CDP unchanged.
    Cdp,
    /// Carried out as XTest pointer and key events on Chrome's X display.
    X11,
    /// Carried out as EIS (libei) device events in the Wayland compositor Chrome runs in.
    Wayland,
}

impl InputMode {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Cdp => "cdp",
            Self::X11 => "x11",
            Self::Wayland => "wayland",
        }
    }
}

/// What the proxy connects to and how it handles mouse input.
#[derive(Debug, Clone)]
pub struct ProxyConfig {
    /// Chrome's remote debugging address.
    pub upstream: SocketAddr,
    pub mode: InputMode,
    /// The X display Chrome runs on; required in [`InputMode::X11`].
    pub display: Option<String>,
    /// Where to append one JSON line per CDP input event, if anywhere.
    pub event_log: Option<PathBuf>,
    /// The display's auth cookie; without one, the usual `XAUTHORITY` lookup applies.
    pub cookie: Option<XCookie>,
    /// The D-Bus address of the compositor's session bus; required in [`InputMode::Wayland`].
    pub eis_bus: Option<String>,
    /// Where to append what pages post to the event sink path (`/__realin/log`), if anywhere.
    pub page_events: Option<PathBuf>,
    /// Where the proxy records input it could not carry out and connections that broke.
    pub problems: Problems,
}

/// Installed in every document of every page session the proxy injects into. It counts
/// trusted mouse and key events by type, so the proxy can tell when an injected event has
/// reached the page, and keeps the last mouse event's client coordinates for calibration.
/// `doc` changes on navigation.
pub const PROBE_SOURCE: &str = include_str!("probe.js");

/// The CDP binding the probe talks to the proxy through: page input requests and sink posts.
pub const BINDING: &str = "__realinBinding";

/// The CDP methods the input worker handles; everything else is forwarded as it comes.
const INPUT_METHODS: [&str; 3] = [
    "Input.dispatchMouseEvent",
    "Input.dispatchKeyEvent",
    "Input.insertText",
];
/// How long the proxy waits for the page to see an injected event.
pub const WAIT_TIMEOUT: Duration = Duration::from_secs(2);
const CALL_TIMEOUT: Duration = Duration::from_secs(10);
const POLL_INTERVAL: Duration = Duration::from_millis(5);
const CALIBRATION_POINT: ScreenPoint = (37, 41);
/// Least time between two presses. The X server stamps events in whole milliseconds, and
/// Chrome gives a press with the same timestamp as the one before that press's click count,
/// wherever it lands (Chromium `ui/events/event.cc`, `MouseEvent::GetRepeatCount`), so two
/// presses in one millisecond make no double click. 2 ms keeps them apart on a 1 ms clock.
const MIN_PRESS_GAP: Duration = Duration::from_millis(2);

/// Keeps presses at least [`MIN_PRESS_GAP`] apart.
#[derive(Debug, Default)]
struct PressPacer {
    last: Option<Instant>,
}

impl PressPacer {
    /// How long to wait at `now` before the next press.
    fn wait_before(&self, now: Instant) -> Duration {
        self.last.map_or(Duration::ZERO, |last| {
            MIN_PRESS_GAP.saturating_sub(now - last)
        })
    }

    fn pressed(&mut self, at: Instant) {
        self.last = Some(at);
    }
}

/// The pointer and the time of its last press.
struct PacedPointer {
    pointer: Box<dyn Pointer>,
    pacer: PressPacer,
}
/// The proxy's own CDP command ids start here, far above any client's.
const PRIVATE_ID_BASE: u64 = 2_000_000_000;

/// A running proxy.
pub struct ProxyHandle {
    pub addr: SocketAddr,
    log: EventLog,
    shutdown: Option<oneshot::Sender<()>>,
    task: JoinHandle<std::io::Result<()>>,
}

impl ProxyHandle {
    /// The URL to give a CDP client, such as `bombadil --remote-debugger`.
    #[must_use]
    pub fn url(&self) -> String {
        format!("http://{}", self.addr)
    }

    /// Write a line for one of Bombadil's actions to the event log, on the same clock as the
    /// input events, so the events that follow it can be told apart from the next action's.
    ///
    /// `index` counts actions from 0 and `line` is the action's line in Bombadil's output.
    pub fn note_action(&self, index: usize, line: &str) {
        self.log
            .write(json!({ "kind": "action", "index": index, "line": line }));
    }

    /// Whether the proxy has stopped on its own (it runs until [`Self::shutdown`]).
    #[must_use]
    pub fn finished(&self) -> bool {
        self.task.is_finished()
    }

    /// Stop accepting connections and wait briefly for open ones to end.
    pub async fn shutdown(mut self) {
        if let Some(tx) = self.shutdown.take() {
            let _ = tx.send(());
        }
        if tokio::time::timeout(Duration::from_secs(2), &mut self.task)
            .await
            .is_err()
        {
            self.task.abort();
        }
    }
}

/// Start the proxy on `listener`, connecting to the X display or the compositor when the mode
/// needs it.
///
/// # Errors
///
/// [`InputMode::X11`] without a display, [`InputMode::Wayland`] without a bus address, or a
/// display or compositor that cannot be reached.
pub async fn start(config: ProxyConfig, listener: TcpListener) -> Result<ProxyHandle> {
    let pointer: Option<Box<dyn Pointer>> = match config.mode {
        InputMode::Cdp => None,
        InputMode::X11 => {
            let display = config
                .display
                .as_deref()
                .context("x11 input mode needs an X display")?;
            Some(Box::new(XTestPointer::connect(
                display,
                config.cookie.as_ref(),
            )?))
        }
        InputMode::Wayland => {
            let bus = config
                .eis_bus
                .as_deref()
                .context("wayland input mode needs the compositor's D-Bus address")?;
            Some(Box::new(EisPointer::connect(bus).await?))
        }
    };
    start_with_pointer(config, listener, pointer)
}

/// Start the proxy with a given pointer (`None` in [`InputMode::Cdp`]).
///
/// # Errors
///
/// The event log cannot be opened, or the listener has no local address.
pub fn start_with_pointer(
    config: ProxyConfig,
    listener: TcpListener,
    pointer: Option<Box<dyn Pointer>>,
) -> Result<ProxyHandle> {
    if config.mode != InputMode::Cdp && pointer.is_none() {
        bail!("{} input mode needs a pointer", config.mode.as_str());
    }
    let addr = listener.local_addr()?;
    let log = EventLog::open(config.event_log.as_ref())?;
    let shared = Arc::new(Shared {
        log: log.clone(),
        page_events: PageEvents::open(config.page_events.as_ref())?,
        pointer: pointer.map(|pointer| {
            Mutex::new(PacedPointer {
                pointer,
                pacer: PressPacer::default(),
            })
        }),
        // Chrome's /json endpoints answer at once; a Chrome that accepts and never answers
        // must not hold Bombadil's request forever.
        http: reqwest::Client::builder().timeout(CALL_TIMEOUT).build()?,
        config,
    });
    let app = Router::new()
        .route("/json", any(forward_http))
        .route("/json/{*rest}", any(forward_http))
        .route("/devtools/{*rest}", get(devtools))
        .layer(middleware::from_fn(local_clients_only))
        .with_state(shared);
    let (tx, rx) = oneshot::channel::<()>();
    let task = tokio::spawn(async move {
        // CDP is many small request/response messages; with Nagle's algorithm on, each
        // action waited on delayed ACKs (~315 ms per Bombadil action in a first version).
        let listener = listener.tap_io(|tcp| {
            if let Err(err) = tcp.set_nodelay(true) {
                warn!(%err, "cannot set TCP_NODELAY");
            }
        });
        axum::serve(listener, app)
            .with_graceful_shutdown(async {
                let _ = rx.await;
            })
            .await
    });
    Ok(ProxyHandle {
        addr,
        log,
        shutdown: Some(tx),
        task,
    })
}

struct Shared {
    config: ProxyConfig,
    page_events: PageEvents,
    pointer: Option<Mutex<PacedPointer>>,
    log: EventLog,
    http: reqwest::Client,
}

/// Appends one JSON object per line, with seconds since the proxy started as `t`; clones write
/// to the same file on the same clock.
#[derive(Clone)]
struct EventLog {
    t0: Instant,
    file: Option<Arc<StdMutex<BufWriter<File>>>>,
}

impl EventLog {
    fn open(path: Option<&PathBuf>) -> Result<Self> {
        let file = open_append(path, "event log")?;
        Ok(Self {
            t0: Instant::now(),
            file: file.map(|f| Arc::new(StdMutex::new(BufWriter::new(f)))),
        })
    }

    fn write(&self, mut event: Value) {
        let Some(file) = &self.file else { return };
        if let Some(obj) = event.as_object_mut() {
            let t = (self.t0.elapsed().as_secs_f64() * 1e4).round() / 1e4;
            obj.insert("t".into(), json!(t));
        }
        let mut file = file.lock().unwrap_or_else(PoisonError::into_inner);
        if let Err(err) = writeln!(file, "{event}").and_then(|()| file.flush()) {
            warn!(%err, "cannot write the event log");
        }
    }
}

/// Open `path` for appending, if there is one; `what` names it in the error.
fn open_append(path: Option<&PathBuf>, what: &str) -> Result<Option<File>> {
    path.map(|p| {
        File::options()
            .create(true)
            .append(true)
            .open(p)
            .with_context(|| format!("cannot open {what} {}", p.display()))
    })
    .transpose()
}

/// What pages post to the event sink, one line per post, as the page server's sink writes it.
struct PageEvents {
    file: Option<StdMutex<File>>,
}

impl PageEvents {
    fn open(path: Option<&PathBuf>) -> Result<Self> {
        Ok(Self {
            file: open_append(path, "page events")?.map(StdMutex::new),
        })
    }

    fn write(&self, body: &str) {
        let (Some(file), Some(line)) = (&self.file, sink_line(body)) else {
            return;
        };
        let mut file = file.lock().unwrap_or_else(PoisonError::into_inner);
        if let Err(err) = file.write_all(line.as_bytes()) {
            warn!(%err, "cannot write page events");
        }
    }
}

/// One post to the event sink as a line of `page-events.jsonl`, or `None` for an empty post.
#[must_use]
pub fn sink_line(body: &str) -> Option<String> {
    let line = body.replace('\n', " ");
    let line = line.trim();
    (!line.is_empty()).then(|| format!("{line}\n"))
}

/// A request a page made through the binding, to settle once it is carried out.
struct PageRequest {
    seq: u64,
    session: Option<String>,
}

/// An input event for the worker: from the client, or from a page through the binding.
struct Queued {
    value: Value,
    from_page: Option<PageRequest>,
}

/// What a page sends over [`BINDING`].
#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
enum BindingCall {
    Input { seq: u64, params: Value },
    Log { body: String },
}

/// Whether a request may reach the browser.
///
/// The proxy refuses what Chrome's own debugging port refuses, since it bypasses those
/// checks: a non-local `Host` means DNS rebinding, and an `Origin` header means a web page
/// (browsers always send one on WebSocket upgrades; CDP clients such as Bombadil send none).
///
/// # Errors
///
/// The reason the request is refused.
pub fn check_client(host: Option<&str>, has_origin: bool) -> Result<(), String> {
    let host = host.ok_or("no Host header")?;
    let name = match host.strip_prefix('[') {
        Some(rest) => rest.split(']').next().map_or("", |h| h),
        None => host.split(':').next().unwrap_or_default(),
    };
    if !matches!(name, "127.0.0.1" | "localhost" | "::1") {
        return Err(format!("Host {host:?} is not local"));
    }
    if has_origin {
        return Err("requests from web pages are refused".into());
    }
    Ok(())
}

async fn local_clients_only(request: Request, next: Next) -> Response {
    let host = request
        .headers()
        .get(header::HOST)
        .and_then(|h| h.to_str().ok());
    match check_client(host, request.headers().contains_key(header::ORIGIN)) {
        Ok(()) => next.run(request).await,
        Err(reason) => (StatusCode::FORBIDDEN, reason).into_response(),
    }
}

/// Point the WebSocket URLs in a `/json` response at the proxy instead of Chrome.
#[must_use]
pub fn rewrite_hosts(body: &str, upstream: SocketAddr, host: &str) -> String {
    body.replace(&upstream.to_string(), host)
        .replace(&format!("localhost:{}", upstream.port()), host)
}

async fn forward_http(
    State(shared): State<Arc<Shared>>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let host = headers
        .get(header::HOST)
        .and_then(|h| h.to_str().ok())
        .unwrap_or_default()
        .to_owned();
    let path = uri.path_and_query().map_or("/", |p| p.as_str());
    let url = format!("http://{}{path}", shared.config.upstream);
    let result = async {
        let resp = shared.http.request(method, url).body(body).send().await?;
        let status = resp.status();
        let content_type = resp.headers().get(header::CONTENT_TYPE).cloned();
        let text = resp.text().await?;
        Ok::<_, reqwest::Error>((status, content_type, text))
    }
    .await;
    match result {
        Ok((status, content_type, text)) => {
            let mut response =
                (status, rewrite_hosts(&text, shared.config.upstream, &host)).into_response();
            if let Some(ct) = content_type {
                response.headers_mut().insert(header::CONTENT_TYPE, ct);
            }
            response
        }
        Err(err) => (StatusCode::BAD_GATEWAY, err.to_string()).into_response(),
    }
}

async fn devtools(State(shared): State<Arc<Shared>>, uri: Uri, ws: WebSocketUpgrade) -> Response {
    let path = uri.path_and_query().map_or("/", |p| p.as_str());
    let url = format!("ws://{}{path}", shared.config.upstream);
    ws.max_message_size(usize::MAX)
        .max_frame_size(usize::MAX)
        .on_upgrade(move |socket| async move {
            info!(%url, "bridging");
            let problems = shared.config.problems.clone();
            if let Err(err) = bridge(shared, socket, &url).await {
                warn!(%err, "bridge ended with an error");
                problems.record(
                    "proxy",
                    format!("the connection between Bombadil and Chrome broke: {err:#}"),
                    false,
                    None,
                );
            }
        })
}

/// The id of a CDP response, read without parsing the whole message.
///
/// Chrome writes `id` first in its responses; events have no id.
#[must_use]
pub fn response_id(text: &str) -> Option<u64> {
    let rest = text.strip_prefix(r#"{"id":"#)?;
    let end = rest.find(|c: char| !c.is_ascii_digit())?;
    rest[..end].parse().ok()
}

async fn bridge(shared: Arc<Shared>, down: WebSocket, url: &str) -> Result<()> {
    let config = WebSocketConfig::default()
        .max_message_size(None)
        .max_frame_size(None);
    let (up, _) = tokio_tungstenite::connect_async_with_config(url, Some(config), true)
        .await
        .with_context(|| format!("cannot connect to {url}"))?;
    let (mut up_sink, mut up_stream) = up.split();
    let (mut down_sink, mut down_stream) = down.split();
    // Unbounded on purpose: a message waits here only while the local Bombadil or Chrome on
    // the other side stops reading. A bounded queue would block the browser reader when the
    // down queue is full, so the replies the input worker waits for would stop arriving.
    // nosemgrep: rcp-unbounded-channel
    let (up_tx, mut up_rx) = mpsc::unbounded_channel::<String>();
    // nosemgrep: rcp-unbounded-channel
    let (down_tx, mut down_rx) = mpsc::unbounded_channel::<String>();
    // nosemgrep: rcp-unbounded-channel
    let (input_tx, mut input_rx) = mpsc::unbounded_channel::<Queued>();
    let link = Arc::new(Link {
        shared,
        up_tx,
        down_tx,
        input_tx,
        known_sessions: StdMutex::new(HashSet::new()),
        pending: StdMutex::new(HashMap::new()),
        next_id: AtomicU64::new(PRIVATE_ID_BASE),
        sessions: Mutex::new(HashMap::new()),
    });

    let up_writer = async {
        while let Some(text) = up_rx.recv().await {
            up_sink.send(UpMessage::text(text)).await?;
        }
        Ok::<_, anyhow::Error>(())
    };
    let down_writer = async {
        while let Some(text) = down_rx.recv().await {
            down_sink.send(DownMessage::text(text)).await?;
        }
        Ok(())
    };
    let up_reader = async {
        while let Some(msg) = up_stream.next().await {
            match msg? {
                UpMessage::Text(text) => link.on_browser_message(text.as_str())?,
                UpMessage::Close(_) => break,
                _ => {}
            }
        }
        Ok(())
    };
    let down_reader = async {
        while let Some(msg) = down_stream.next().await {
            match msg? {
                DownMessage::Text(text) => {
                    let value: Value = serde_json::from_str(text.as_str())?;
                    link.note_session(value.get("sessionId").and_then(Value::as_str))?;
                    let method = value.get("method").and_then(Value::as_str);
                    if method.is_some_and(|m| INPUT_METHODS.contains(&m)) {
                        link.input_tx.send(Queued {
                            value,
                            from_page: None,
                        })?;
                    } else {
                        link.up_tx.send(text.as_str().to_owned())?;
                    }
                }
                DownMessage::Close(_) => break,
                _ => {}
            }
        }
        Ok(())
    };
    let input_worker = async {
        // One worker keeps input events in the order the client sent them.
        while let Some(Queued { value, from_page }) = input_rx.recv().await {
            let delivered = match link.handle_input(&value, from_page.is_none()).await {
                Ok(delivered) => delivered,
                Err(err) => {
                    warn!(%err, "input event failed; forwarding it to Chrome instead");
                    link.fall_back(&value, &err);
                    link.up_tx.send(value.to_string())?;
                    false
                }
            };
            if let Some(request) = from_page {
                link.settle(&request, delivered).await;
            }
        }
        Ok(())
    };
    // Whichever side ends first ends the bridge.
    tokio::select! {
        r = up_writer => r,
        r = down_writer => r,
        r = up_reader => r,
        r = down_reader => r,
        r = input_worker => r,
    }
}

/// The page-side counters read back from `window.__realinSeen`.
#[derive(Debug, Clone, Deserialize)]
struct Seen {
    doc: String,
    mousemove: u64,
    mousedown: u64,
    mouseup: u64,
    #[serde(default)]
    keydown: u64,
    #[serde(default)]
    keyup: u64,
    x: f64,
    y: f64,
}

impl Seen {
    fn count(&self, event: DomEvent) -> u64 {
        match event {
            DomEvent::MouseMove => self.mousemove,
            DomEvent::MouseDown => self.mousedown,
            DomEvent::MouseUp => self.mouseup,
            DomEvent::KeyDown => self.keydown,
            DomEvent::KeyUp => self.keyup,
        }
    }
}

struct Waited {
    seen: Option<Seen>,
    delivered: bool,
}

#[derive(Default)]
struct SessionState {
    offset: Option<(f64, f64)>,
}

/// One client connection joined to one browser connection.
struct Link {
    shared: Arc<Shared>,
    up_tx: mpsc::UnboundedSender<String>,
    down_tx: mpsc::UnboundedSender<String>,
    input_tx: mpsc::UnboundedSender<Queued>,
    /// Sessions the probe and binding were set up in ("" for the connection's own target).
    known_sessions: StdMutex<HashSet<String>>,
    pending: StdMutex<HashMap<u64, oneshot::Sender<Value>>>,
    next_id: AtomicU64,
    sessions: Mutex<HashMap<String, SessionState>>,
}

impl Link {
    fn on_browser_message(&self, text: &str) -> Result<()> {
        if text.contains(r#""method":"Runtime.bindingCalled""#) && self.on_binding(text)? {
            return Ok(());
        }
        if let Some(id) = response_id(text).filter(|id| *id >= PRIVATE_ID_BASE) {
            let waiter = self
                .pending
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .remove(&id);
            if let Some(tx) = waiter {
                let _ = tx.send(serde_json::from_str(text)?);
                return Ok(());
            }
        }
        self.down_tx.send(text.to_owned())?;
        Ok(())
    }

    /// Take a call of [`BINDING`] from a page; `false` when the event is some other binding's.
    fn on_binding(&self, text: &str) -> Result<bool> {
        let event: Value = serde_json::from_str(text)?;
        if event.pointer("/params/name").and_then(Value::as_str) != Some(BINDING) {
            return Ok(false);
        }
        let session = event.get("sessionId").and_then(Value::as_str);
        let payload = event
            .pointer("/params/payload")
            .and_then(Value::as_str)
            .unwrap_or("");
        match serde_json::from_str::<BindingCall>(payload) {
            Ok(BindingCall::Log { body }) => self.shared.page_events.write(&body),
            Ok(BindingCall::Input { seq, params }) => {
                // Only mouse events are taken from pages, and only well-formed ones.
                if let Err(err) = serde_json::from_value::<MouseEventParams>(params.clone()) {
                    warn!(%err, "a page asked for a mouse event realin cannot read; ignoring it");
                    return Ok(true);
                }
                let id = self.private_id();
                let mut value =
                    json!({ "id": id, "method": "Input.dispatchMouseEvent", "params": params });
                if let Some(session) = session {
                    value["sessionId"] = json!(session);
                }
                self.input_tx.send(Queued {
                    value,
                    from_page: Some(PageRequest {
                        seq,
                        session: session.map(str::to_owned),
                    }),
                })?;
            }
            Err(err) => warn!(%err, "a page sent realin's binding something it cannot read"),
        }
        Ok(true)
    }

    /// Set up a session the client uses for the first time: the binding and the probe, in this
    /// page and every document it loads later. Sent ahead of the client's own message, without
    /// waiting; a target that has no page (the browser, a worker) answers with errors, which
    /// are dropped.
    fn note_session(&self, session: Option<&str>) -> Result<()> {
        let key = session.unwrap_or_default();
        let is_new = self
            .known_sessions
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(key.to_owned());
        if !is_new {
            return Ok(());
        }
        self.send_private("Runtime.addBinding", &json!({ "name": BINDING }), session)?;
        self.send_private(
            "Page.addScriptToEvaluateOnNewDocument",
            &json!({ "source": PROBE_SOURCE }),
            session,
        )?;
        self.send_private(
            "Runtime.evaluate",
            &json!({ "expression": PROBE_SOURCE }),
            session,
        )
    }

    /// Tell the page a request it made is carried out, and whether it saw the event.
    async fn settle(&self, request: &PageRequest, delivered: bool) {
        let expression = format!("window.__realin?._settle({}, {delivered})", request.seq);
        if let Err(err) = self
            .call(
                "Runtime.evaluate",
                json!({ "expression": expression }),
                request.session.as_deref(),
            )
            .await
        {
            // The page may have navigated away; nothing waits for the answer then.
            warn!(%err, "cannot settle a page's input request");
        }
    }

    fn private_id(&self) -> u64 {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        // The reply comes back to a waiter nobody listens to, so it is dropped rather than
        // passed to the client.
        let (tx, _) = oneshot::channel();
        self.pending
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(id, tx);
        id
    }

    /// Send the proxy's own CDP command without waiting for its reply.
    fn send_private(&self, method: &str, params: &Value, session: Option<&str>) -> Result<()> {
        let mut msg = json!({ "id": self.private_id(), "method": method, "params": params });
        if let Some(session) = session {
            msg["sessionId"] = json!(session);
        }
        self.up_tx.send(msg.to_string())?;
        Ok(())
    }

    /// Send the proxy's own CDP command to the browser and wait for its result.
    async fn call(&self, method: &str, params: Value, session: Option<&str>) -> Result<Value> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let mut msg = json!({ "id": id, "method": method, "params": params });
        if let Some(session) = session {
            msg["sessionId"] = json!(session);
        }
        let (tx, rx) = oneshot::channel();
        self.pending
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(id, tx);
        self.up_tx.send(msg.to_string())?;
        let Ok(reply) = tokio::time::timeout(CALL_TIMEOUT, rx).await else {
            self.pending
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .remove(&id);
            bail!("{method} got no reply within {CALL_TIMEOUT:?}");
        };
        let reply = reply?;
        if let Some(err) = reply.get("error") {
            bail!("{method} failed: {err}");
        }
        Ok(reply.get("result").cloned().unwrap_or(Value::Null))
    }

    fn pointer(&self) -> Result<&Mutex<PacedPointer>> {
        self.shared
            .pointer
            .as_ref()
            .ok_or_else(|| anyhow!("pointer injection was asked for in cdp input mode"))
    }

    async fn seen(&self, session: Option<&str>) -> Result<Option<Seen>> {
        let result = self
            .call(
                "Runtime.evaluate",
                json!({ "expression": "window.__realinSeen ?? null", "returnByValue": true }),
                session,
            )
            .await?;
        Ok(result
            .pointer("/result/value")
            .filter(|v| v.is_object())
            .map(|v| serde_json::from_value(v.clone()))
            .transpose()?)
    }

    /// Poll the page until it has counted one more `event` than `before`.
    async fn wait(
        &self,
        session: Option<&str>,
        before: Option<Seen>,
        event: DomEvent,
    ) -> Result<Waited> {
        let deadline = Instant::now() + WAIT_TIMEOUT;
        loop {
            let now = self.seen(session).await?;
            let done = match (&before, &now) {
                // Navigated, or no probe to ask: nothing left to wait for.
                (None, _) | (_, None) => true,
                (Some(b), Some(n)) => n.doc != b.doc || n.count(event) > b.count(event),
            };
            if done {
                return Ok(Waited {
                    seen: now,
                    delivered: true,
                });
            }
            if Instant::now() > deadline {
                warn!(?event, "timed out waiting for the page to see the event");
                return Ok(Waited {
                    seen: now,
                    delivered: false,
                });
            }
            tokio::time::sleep(POLL_INTERVAL).await;
        }
    }

    /// Calibrate a page session's viewport offset, once.
    async fn ensure_session(&self, session: Option<&str>) -> Result<(f64, f64)> {
        let mut sessions = self.sessions.lock().await;
        let state = sessions
            .entry(session.unwrap_or_default().to_owned())
            .or_default();
        if let Some(offset) = state.offset {
            return Ok(offset);
        }
        let offset = self.calibrate(session).await?;
        state.offset = Some(offset);
        Ok(offset)
    }

    /// Find the screen offset of the page's viewport from one injected pointer move.
    async fn calibrate(&self, session: Option<&str>) -> Result<(f64, f64)> {
        let mut pointer = self.pointer()?.lock().await;
        let (cx, cy) = CALIBRATION_POINT;
        let target = if pointer.pointer.position() == Some(CALIBRATION_POINT) {
            (cx + 1, cy)
        } else {
            CALIBRATION_POINT
        };
        let before = self.seen(session).await?;
        pointer.pointer.apply(Step::Move(target))?;
        let after = self
            .wait(session, before.clone(), DomEvent::MouseMove)
            .await?;
        let offset = match (before, after.seen) {
            (Some(b), Some(a)) if a.doc == b.doc && a.mousemove > b.mousemove => {
                self.shared.log.write(json!({
                    "kind": "calibration", "screen": [target.0, target.1], "client": [a.x, a.y],
                }));
                (f64::from(target.0) - a.x, f64::from(target.1) - a.y)
            }
            _ => {
                warn!("calibration saw no mousemove; assuming the viewport is at screen (0, 0)");
                (0.0, 0.0)
            }
        };
        info!(?offset, "calibrated viewport offset");
        Ok(offset)
    }

    /// Carry out one input event and log it. A client's event is answered to the client
    /// (`reply`); a page's own request is not. Returns whether the page saw the event.
    async fn handle_input(&self, value: &Value, reply: bool) -> Result<bool> {
        let raw_params = value.get("params").cloned().unwrap_or(Value::Null);
        let method = value.get("method").and_then(Value::as_str).unwrap_or("");
        let session = value.get("sessionId").and_then(Value::as_str);
        let mode = self.shared.config.mode;
        let mut event =
            json!({ "kind": "cdp", "mode": mode.as_str(), "method": method, "params": raw_params });
        if mode == InputMode::Cdp {
            self.forward(value, event)?;
            return Ok(true);
        }
        let offset = self.ensure_session(session).await?;
        let mut pointer = self.pointer()?.lock().await;
        let started = Instant::now();
        let delivered = match method {
            "Input.dispatchMouseEvent" => {
                let params: MouseEventParams = serde_json::from_value(raw_params)?;
                let carried = self
                    .mouse_input(&mut pointer, session, offset, value, &params, &mut event)
                    .await?;
                match carried {
                    Some(delivered) => delivered,
                    None => return Ok(true),
                }
            }
            "Input.dispatchKeyEvent" => {
                let params: KeyEventParams = serde_json::from_value(raw_params)?;
                match translate_key(&params, pointer.pointer.keymap()) {
                    KeyTranslation::Inject(steps) => {
                        event["steps"] = json!(steps.len());
                        self.inject(&mut pointer, session, &steps).await?
                    }
                    KeyTranslation::Swallow => {
                        event["swallowed"] = json!(true);
                        true
                    }
                    KeyTranslation::Forward => {
                        self.forward(value, event)?;
                        return Ok(true);
                    }
                }
            }
            "Input.insertText" => {
                let text = value["params"]["text"].as_str().unwrap_or("").to_owned();
                let pieces = translate_text(&text, pointer.pointer.keymap());
                let mut delivered = true;
                let (mut steps, mut inserted) = (0, String::new());
                for piece in pieces {
                    match piece {
                        TextPiece::Keys(keys) => {
                            steps += keys.len();
                            delivered &= self.inject(&mut pointer, session, &keys).await?;
                        }
                        TextPiece::Insert(rest) => {
                            self.call("Input.insertText", json!({ "text": rest }), session)
                                .await?;
                            inserted.push_str(&rest);
                        }
                    }
                }
                event["steps"] = json!(steps);
                if !inserted.is_empty() {
                    // Characters the keymap has no key for went in over CDP.
                    event["inserted"] = json!(inserted);
                }
                delivered
            }
            _ => {
                self.forward(value, event)?;
                return Ok(true);
            }
        };
        event["waited_ms"] = json!((started.elapsed().as_secs_f64() * 1e4).round() / 10.0);
        event["delivered"] = json!(delivered);
        if !reply {
            event["from_page"] = json!(true);
        }
        self.shared.log.write(event);

        if reply {
            let mut answer = json!({ "id": value.get("id"), "result": {} });
            if let Some(session) = session {
                answer["sessionId"] = json!(session);
            }
            self.down_tx.send(answer.to_string())?;
        }
        Ok(delivered)
    }

    /// Carry out one mouse event, noting in `event` where it went. Returns whether the page saw
    /// it, or `None` when it went on over CDP instead (logged already).
    async fn mouse_input(
        &self,
        pointer: &mut PacedPointer,
        session: Option<&str>,
        offset: (f64, f64),
        value: &Value,
        params: &MouseEventParams,
        event: &mut Value,
    ) -> Result<Option<bool>> {
        let bounds = pointer.pointer.bounds();
        match translate(params, pointer.pointer.position(), offset, bounds) {
            Ok(Translation::Inject {
                screen,
                steps,
                clamped,
            }) => {
                event["screen"] = json!([screen.0, screen.1]);
                if let Some(asked) = clamped {
                    // Off the screen: carried out at the nearest point on it, as a real pointer
                    // pushed past the edge stops there.
                    event["clamped"] = json!([asked.0, asked.1]);
                }
                event["steps"] = json!(steps.len());
                Ok(Some(self.inject(pointer, session, &steps).await?))
            }
            Ok(Translation::Forward) => {
                self.forward(value, std::mem::take(event))?;
                Ok(None)
            }
            Err(err) => {
                warn!(%err, "cannot inject; forwarding the event over CDP");
                event["error"] = json!(err.to_string());
                event["fell_back"] = json!(true);
                self.shared.config.problems.record(
                    "input",
                    format!(
                        "some mouse events have no {} equivalent and went to Chrome over CDP; see `error` in input.jsonl",
                        self.shared.config.mode.as_str()
                    ),
                    false,
                    None,
                );
                self.forward(value, std::mem::take(event))?;
                Ok(None)
            }
        }
    }

    /// Record an input event that could not be carried out on the input route, before it goes to
    /// Chrome over CDP: a line in `input.jsonl` and a fatal problem, since from here on the run
    /// is not testing with real input.
    fn fall_back(&self, value: &Value, err: &anyhow::Error) {
        let mode = self.shared.config.mode.as_str();
        self.shared.log.write(json!({
            "kind": "cdp",
            "mode": mode,
            "method": value.get("method"),
            "params": value.get("params"),
            "error": format!("{err:#}"),
            "fell_back": true,
        }));
        self.shared.config.problems.record(
            "input",
            format!(
                "{mode} input could not be carried out, so events went to Chrome over CDP instead; see `error` in input.jsonl"
            ),
            true,
            None,
        );
    }

    /// Log `event` and send `value` on to Chrome as it is.
    fn forward(&self, value: &Value, event: Value) -> Result<()> {
        self.shared.log.write(event);
        self.up_tx.send(value.to_string())?;
        Ok(())
    }

    /// Carry out `steps` one at a time, each once the page has seen the one before. Returns
    /// whether the page saw them all.
    async fn inject(
        &self,
        pointer: &mut PacedPointer,
        session: Option<&str>,
        steps: &[Step],
    ) -> Result<bool> {
        let mut delivered = true;
        let mut before = self.seen(session).await?;
        for step in steps {
            let press = matches!(step, Step::Press(_));
            if press {
                let wait = pointer.pacer.wait_before(Instant::now());
                if !wait.is_zero() {
                    tokio::time::sleep(wait).await;
                }
            }
            pointer.pointer.apply(*step)?;
            if press {
                pointer.pacer.pressed(Instant::now());
            }
            let waited = self.wait(session, before, step.dom_event()).await?;
            delivered &= waited.delivered;
            before = waited.seen;
        }
        Ok(delivered)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_hosts_without_origin_pass() {
        for host in [
            "127.0.0.1:9222",
            "localhost:9222",
            "[::1]:9222",
            "localhost",
        ] {
            assert_eq!(check_client(Some(host), false), Ok(()), "{host}");
        }
    }

    #[test]
    fn rebinding_hosts_and_web_pages_are_refused() {
        assert!(check_client(Some("evil.example:9222"), false).is_err());
        assert!(check_client(Some("127.0.0.1.evil.example"), false).is_err());
        assert!(check_client(Some("[::2]:9222"), false).is_err());
        assert!(check_client(None, false).is_err());
        assert!(check_client(Some("127.0.0.1:9222"), true).is_err());
    }

    #[test]
    fn rewrites_both_spellings_of_the_upstream() {
        let upstream: SocketAddr = "127.0.0.1:9222".parse().unwrap();
        let body = r#"{"a":"ws://127.0.0.1:9222/devtools/x","b":"ws://localhost:9222/y"}"#;
        assert_eq!(
            rewrite_hosts(body, upstream, "127.0.0.1:5000"),
            r#"{"a":"ws://127.0.0.1:5000/devtools/x","b":"ws://127.0.0.1:5000/y"}"#
        );
    }

    #[tokio::test]
    async fn a_silent_upstream_gives_bad_gateway_after_the_call_timeout() {
        // Chrome stand-in: accepts every connection and never answers.
        let silent = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let upstream = silent.local_addr().unwrap();
        let holder = tokio::spawn(async move {
            let mut held = Vec::new();
            while let Ok((stream, _)) = silent.accept().await {
                held.push(stream);
            }
        });
        let proxy = start(
            ProxyConfig {
                upstream,
                mode: InputMode::Cdp,
                display: None,
                event_log: None,
                cookie: None,
                eis_bus: None,
                page_events: None,
                problems: Problems::default(),
            },
            TcpListener::bind("127.0.0.1:0").await.unwrap(),
        )
        .await
        .unwrap();
        let started = std::time::Instant::now();
        let resp = reqwest::get(format!("{}/json/version", proxy.url()))
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::BAD_GATEWAY);
        let took = started.elapsed();
        assert!(
            took >= CALL_TIMEOUT && took < CALL_TIMEOUT + Duration::from_secs(2),
            "took {took:?}"
        );
        proxy.shutdown().await;
        holder.abort();
    }

    #[test]
    fn the_call_timeout_holds_while_the_wall_clock_jumps() {
        crate::stepped_clock::run_test(
            "proxy::tests::a_silent_upstream_gives_bad_gateway_after_the_call_timeout",
        );
    }

    #[test]
    fn presses_wait_until_the_gap_since_the_last_one_has_passed() {
        let mut pacer = PressPacer::default();
        let t0 = Instant::now();
        assert_eq!(pacer.wait_before(t0), Duration::ZERO);
        pacer.pressed(t0);
        assert_eq!(pacer.wait_before(t0), MIN_PRESS_GAP);
        assert_eq!(
            pacer.wait_before(t0 + Duration::from_micros(500)),
            Duration::from_micros(1500)
        );
        assert_eq!(pacer.wait_before(t0 + MIN_PRESS_GAP), Duration::ZERO);
        assert_eq!(
            pacer.wait_before(t0 + Duration::from_secs(1)),
            Duration::ZERO
        );
    }

    #[test]
    fn a_fallback_to_cdp_is_logged_counted_and_fatal() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("input.jsonl");
        let problems = Problems::default();
        let config = ProxyConfig {
            upstream: "127.0.0.1:9".parse().unwrap(),
            mode: InputMode::X11,
            display: None,
            event_log: Some(log),
            cookie: None,
            eis_bus: None,
            page_events: None,
            problems: problems.clone(),
        };
        let shared = Arc::new(Shared {
            log: EventLog::open(config.event_log.as_ref()).unwrap(),
            page_events: PageEvents::open(None).unwrap(),
            pointer: None,
            http: reqwest::Client::new(),
            config,
        });
        let (up_tx, _up_rx) = mpsc::unbounded_channel();
        let (down_tx, _down_rx) = mpsc::unbounded_channel();
        let (input_tx, _input_rx) = mpsc::unbounded_channel();
        let link = Link {
            shared,
            up_tx,
            down_tx,
            input_tx,
            known_sessions: StdMutex::default(),
            pending: StdMutex::default(),
            next_id: AtomicU64::new(PRIVATE_ID_BASE),
            sessions: Mutex::default(),
        };
        let event = json!({"id": 7, "method": "Input.dispatchMouseEvent", "params": {"type": "mousePressed"}});
        for _ in 0..2 {
            link.fall_back(&event, &anyhow!("the X connection broke"));
        }
        std::fs::write(dir.path().join("bombadil.log"), "").unwrap();
        let summary = crate::report::summarise(dir.path()).unwrap();
        assert_eq!(summary.fell_back, 2);
        let list = problems.snapshot();
        assert_eq!(list.len(), 1, "{list:?}");
        assert_eq!(
            (list[0].source.as_str(), list[0].fatal, list[0].count),
            ("input", true, 2)
        );
    }

    #[test]
    fn reads_response_ids_cheaply() {
        assert_eq!(
            response_id(r#"{"id":2000000001,"result":{}}"#),
            Some(2_000_000_001)
        );
        assert_eq!(
            response_id(r#"{"method":"Page.loadEventFired","params":{}}"#),
            None
        );
        assert_eq!(response_id(r#"{"id":"x"}"#), None);
    }
}
