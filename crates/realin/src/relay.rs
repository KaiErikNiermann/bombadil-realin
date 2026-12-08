//! The WebSocket relay the CDP proxy ([`crate::proxy`]) and the BiDi proxy ([`crate::bidi`])
//! are built on.
//!
//! A client's WebSocket and the browser's are joined through two queues, one per direction, and
//! each proxy decides per message what to pass on through its [`Ends`]. A proxy also sends
//! commands of its own on the same connection ([`Wire::call`]), with ids from
//! [`PRIVATE_ID_BASE`] up, so their replies can be told from the client's.

use std::collections::HashMap;
use std::future::Future;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex as StdMutex, PoisonError};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use axum::Router;
use axum::extract::ws::{Message as DownMessage, WebSocket};
use axum::extract::{State, WebSocketUpgrade};
use axum::http::Uri;
use axum::response::Response;
use axum::serve::ListenerExt as _;
use futures_util::{SinkExt as _, StreamExt as _};
use serde_json::{Value, json};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, oneshot};
use tokio_tungstenite::tungstenite::Message as UpMessage;
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};
use tracing::{info, warn};

use crate::health::Problems;
use crate::inject::EventLog;
use crate::proxy::{InputMode, ProxyConfig, ProxyHandle};

/// How long a proxy's own command, or Chrome's `/json` endpoints, may take to answer.
pub(crate) const CALL_TIMEOUT: Duration = Duration::from_secs(10);
/// A proxy's own command ids start here, far above a client's and within `u32`.
pub(crate) const PRIVATE_ID_BASE: u64 = 2_000_000_000;

/// The number at the start of `rest`, as in a message's `"id":` field.
pub(crate) fn leading_id(rest: &str) -> Option<u64> {
    let end = rest.find(|c: char| !c.is_ascii_digit())?;
    rest[..end].parse().ok()
}

/// Serve `app` on `listener` until the returned handle shuts it down. The proxy's address for
/// clients is `url` of the listener's address.
///
/// # Errors
///
/// The listener has no local address.
pub(crate) fn serve(
    listener: TcpListener,
    app: Router,
    log: EventLog,
    url: impl FnOnce(SocketAddr) -> String,
) -> Result<ProxyHandle> {
    let addr = listener.local_addr()?;
    let (tx, rx) = oneshot::channel::<()>();
    let task = tokio::spawn(async move {
        // Both protocols are many small request/response messages; with Nagle's algorithm on,
        // each CDP action waited on delayed ACKs (~315 ms per Bombadil action in a first
        // version).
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
    Ok(ProxyHandle::new(addr, url(addr), log, tx, task))
}

/// One proxy's side of the relay: what it keeps per client connection and how it carries out
/// the input it queues there.
pub(crate) trait Proxy: Send + Sync + 'static {
    /// One client connection joined to one browser connection.
    type Link: Ends + Send + Sync;
    /// What the proxy queues for its input worker.
    type Input: Send;
    /// The browser's name in messages.
    const BROWSER: &'static str;

    fn config(&self) -> &ProxyConfig;

    /// The link for a new connection, sending on `wire` and queueing input on `input`.
    fn link(self: Arc<Self>, wire: Wire, input: mpsc::UnboundedSender<Self::Input>) -> Self::Link;

    /// Carry out one queued input, in the order it was queued.
    fn work(link: &Self::Link, input: Self::Input) -> impl Future<Output = Result<()>> + Send;
}

/// The route that accepts a client's WebSocket and bridges it to the same path on the browser,
/// recording a broken connection as a problem.
pub(crate) async fn route<P: Proxy>(
    State(proxy): State<Arc<P>>,
    uri: Uri,
    ws: WebSocketUpgrade,
) -> Response {
    let path = uri.path_and_query().map_or("/", |p| p.as_str());
    let url = format!("ws://{}{path}", proxy.config().upstream);
    ws.max_message_size(usize::MAX)
        .max_frame_size(usize::MAX)
        .on_upgrade(move |socket| async move {
            info!(%url, "bridging");
            let problems = proxy.config().problems.clone();
            if let Err(err) = bridge(proxy, socket, &url).await {
                warn!(%err, "bridge ended with an error");
                problems.record(
                    "proxy",
                    format!(
                        "the connection between Bombadil and {} broke: {err:#}",
                        P::BROWSER
                    ),
                    false,
                    None,
                );
            }
        })
}

async fn bridge<P: Proxy>(proxy: Arc<P>, down: WebSocket, url: &str) -> Result<()> {
    let (up, wire, queues) = connect(url).await?;
    // Unbounded for the reason the wire's queues are (see `Wire::new`).
    // nosemgrep: rcp-unbounded-channel
    let (input_tx, mut input_rx) = mpsc::unbounded_channel();
    let link = proxy.link(wire, input_tx);
    let worker = async {
        // One worker keeps input in the order the client sent it.
        while let Some(input) = input_rx.recv().await {
            P::work(&link, input).await?;
        }
        Ok(())
    };
    pump(&link, up, down, queues, worker).await
}

/// The browser's side of a bridged connection.
pub(crate) type Upstream = WebSocketStream<MaybeTlsStream<TcpStream>>;

/// Open the browser's WebSocket at `url`, with no limit on message size (screenshots are
/// large), and the wire for it.
async fn connect(url: &str) -> Result<(Upstream, Wire, Queues)> {
    let config = WebSocketConfig::default()
        .max_message_size(None)
        .max_frame_size(None);
    let (up, _) = tokio_tungstenite::connect_async_with_config(url, Some(config), true)
        .await
        .with_context(|| format!("cannot connect to {url}"))?;
    let (wire, queues) = Wire::new();
    Ok((up, wire, queues))
}

/// The queues to both sides of one bridged connection, and the proxy's own commands on it.
pub(crate) struct Wire {
    /// Messages to the browser.
    pub(crate) up_tx: mpsc::UnboundedSender<String>,
    /// Messages to the client.
    pub(crate) down_tx: mpsc::UnboundedSender<String>,
    pending: StdMutex<HashMap<u64, oneshot::Sender<Value>>>,
    next_id: AtomicU64,
}

/// The receiving ends of a [`Wire`]'s queues, which [`pump`] drains.
pub(crate) struct Queues {
    up_rx: mpsc::UnboundedReceiver<String>,
    down_rx: mpsc::UnboundedReceiver<String>,
}

impl Wire {
    pub(crate) fn new() -> (Self, Queues) {
        // Unbounded on purpose: a message waits here only while the local Bombadil or browser
        // on the other side stops reading. A bounded queue would block the browser reader when
        // the down queue is full, so the replies the input worker waits for would stop
        // arriving.
        // nosemgrep: rcp-unbounded-channel
        let (up_tx, up_rx) = mpsc::unbounded_channel();
        // nosemgrep: rcp-unbounded-channel
        let (down_tx, down_rx) = mpsc::unbounded_channel();
        let wire = Self {
            up_tx,
            down_tx,
            pending: StdMutex::new(HashMap::new()),
            next_id: AtomicU64::new(PRIVATE_ID_BASE),
        };
        (wire, Queues { up_rx, down_rx })
    }

    /// An id for a command whose reply is dropped rather than passed to the client.
    pub(crate) fn private_id(&self) -> u64 {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (tx, _) = oneshot::channel();
        self.pending
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(id, tx);
        id
    }

    /// Send `msg`, a command with no id yet, to the browser and wait for its whole reply.
    pub(crate) async fn call(&self, method: &str, mut msg: Value) -> Result<Value> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        msg["id"] = json!(id);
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
        Ok(reply?)
    }

    /// Hand the reply `text`, with id `id`, to the proxy's command that waits for it. `false`
    /// when no command of the proxy's has that id.
    pub(crate) fn take_reply(&self, id: u64, text: &str) -> Result<bool> {
        if id < PRIVATE_ID_BASE {
            return Ok(false);
        }
        let waiter = self
            .pending
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&id);
        let Some(tx) = waiter else {
            return Ok(false);
        };
        let _ = tx.send(serde_json::from_str(text)?);
        Ok(true)
    }
}

/// What a proxy does with each text message from either side.
pub(crate) trait Ends: Sync {
    fn browser_sent(&self, text: &str) -> Result<()>;
    fn client_sent(&self, text: &str) -> Result<()>;
}

/// Relay between the client's socket `down` and the browser's `up` until either side closes or
/// fails, or `worker` ends.
async fn pump(
    ends: &impl Ends,
    up: Upstream,
    down: WebSocket,
    queues: Queues,
    worker: impl Future<Output = Result<()>>,
) -> Result<()> {
    let Queues {
        mut up_rx,
        mut down_rx,
    } = queues;
    let (mut up_sink, mut up_stream) = up.split();
    let (mut down_sink, mut down_stream) = down.split();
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
                UpMessage::Text(text) => ends.browser_sent(text.as_str())?,
                UpMessage::Close(_) => break,
                _ => {}
            }
        }
        Ok(())
    };
    let down_reader = async {
        while let Some(msg) = down_stream.next().await {
            match msg? {
                DownMessage::Text(text) => ends.client_sent(text.as_str())?,
                DownMessage::Close(_) => break,
                _ => {}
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
        r = worker => r,
    }
}

/// Record input that could not be carried out on the input route and goes to the browser over
/// its own protocol instead (`route`, such as "Chrome over CDP"): a line in `input.jsonl` and
/// a fatal problem, since from here on the run is not testing with real input.
pub(crate) fn fall_back(
    log: &EventLog,
    problems: &Problems,
    kind: &str,
    mode: InputMode,
    route: &str,
    value: &Value,
    err: &anyhow::Error,
) {
    let mode = mode.as_str();
    log.write(json!({
        "kind": kind,
        "mode": mode,
        "method": value.get("method"),
        "params": value.get("params"),
        "error": format!("{err:#}"),
        "fell_back": true,
    }));
    problems.record(
        "input",
        format!(
            "{mode} input could not be carried out, so it went to {route} instead; see `error` in input.jsonl"
        ),
        true,
        None,
    );
}
