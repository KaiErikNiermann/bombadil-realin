//! A WebDriver BiDi proxy that carries out input through the window system.
//!
//! The proxy sits between a BiDi client (Bombadil's `bidi test-external`) and a browser's BiDi
//! WebSocket, such as Firefox's `--remote-debugging-port`, and forwards every message unchanged,
//! except input outside [`InputMode::Cdp`]: `input.performActions`, and Bombadil's text
//! insertion (a `script.callFunction` of `document.execCommand("insertText")`, which is not
//! input at all). Pointer moves, presses and releases, key presses and the text's characters
//! become [`Step`]s on the display the browser runs on, each carried out once the page has seen
//! the one before, and the command is answered when all are done. Actions with no window-system
//! equivalent (wheels, several input sources at once, moves relative to an element) go to the
//! browser as they came, and so do characters the keymap has no key for.
//!
//! The page probe ([`PROBE_SOURCE`]) is installed with `script.addPreloadScript` once the
//! client's session starts, and into a document that loaded before that when the proxy first
//! reads it, and is read with `script.evaluate`.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex as StdMutex, PoisonError};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail};
use axum::Router;
use axum::middleware;
use axum::routing::any;
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio::sync::{Mutex, mpsc};
use tracing::warn;

use crate::inject::{self, EventLog, PROBE_SOURCE, PacedPointer, Probe, Seen};
use crate::keys::{TextPiece, translate_key_action, translate_text, webdriver_key};
use crate::proxy::{InputMode, ProxyConfig, ProxyHandle, connect_pointer, local_clients_only};
use crate::relay::{self, Ends, Wire};
use crate::translate::{MouseButton, MouseEventParams, MouseEventType, Translation, translate};

/// Reads the probe's counters as JSON text, so the reply is one string rather than BiDi's
/// serialisation of an object.
const SEEN_EXPRESSION: &str = "JSON.stringify(globalThis.__realinSeen ?? null)";

/// The line that makes a `script.callFunction` Bombadil's `TypeText`, which inserts the text
/// "without key events, like a paste" (`INSERT_TEXT_FUNCTION` in
/// `lib/bombadil-bidi/src/actions.rs` on Bombadil's `bidi` branch at cfb7a60). Chrome's
/// `Input.insertText` is the same over CDP, and both are typed as keys.
const INSERT_TEXT_CALL: &str = r#"document.execCommand("insertText", false, text);"#;

/// The text a `script.callFunction` inserts, when it is Bombadil's `TypeText`: a function of
/// `text` that runs [`INSERT_TEXT_CALL`], called with one string.
fn inserted_text(params: &Value) -> Option<&str> {
    let declaration = params.get("functionDeclaration")?.as_str()?;
    if !declaration.starts_with("(text) =>") || !declaration.contains(INSERT_TEXT_CALL) {
        return None;
    }
    let [argument] = params.get("arguments")?.as_array()?.as_slice() else {
        return None;
    };
    if argument.get("type")?.as_str()? != "string" {
        return None;
    }
    argument.get("value")?.as_str()
}

/// Start the proxy on `listener`, in front of the BiDi WebSocket at `config.upstream`.
///
/// # Errors
///
/// The input mode's pointer cannot be connected (see [`connect_pointer`]), the event log cannot
/// be opened, or the listener has no local address.
pub async fn start(config: ProxyConfig, listener: TcpListener) -> Result<ProxyHandle> {
    let pointer = connect_pointer(&config).await?;
    let log = EventLog::open(config.event_log.as_ref())?;
    let shared = Arc::new(Shared {
        log: log.clone(),
        pointer: pointer.map(|pointer| Mutex::new(PacedPointer::new(pointer))),
        config,
    });
    let app = Router::new()
        .fallback(any(relay::route::<Shared>))
        .layer(middleware::from_fn(local_clients_only))
        .with_state(shared);
    relay::serve(listener, app, log, |addr| format!("ws://{addr}/session"))
}

struct Shared {
    config: ProxyConfig,
    pointer: Option<Mutex<PacedPointer>>,
    log: EventLog,
}

/// The id of a BiDi command response, read without parsing the whole message: Firefox writes
/// `type` and then `id` first. Events have no id.
#[must_use]
pub fn response_id(text: &str) -> Option<u64> {
    relay::leading_id(
        text.strip_prefix(r#"{"type":"success","id":"#)
            .or_else(|| text.strip_prefix(r#"{"type":"error","id":"#))?,
    )
}

impl relay::Proxy for Shared {
    type Link = Link;
    type Input = Value;
    const BROWSER: &'static str = "Firefox";

    fn config(&self) -> &ProxyConfig {
        &self.config
    }

    fn link(self: Arc<Self>, wire: Wire, input_tx: mpsc::UnboundedSender<Value>) -> Link {
        Link {
            shared: self,
            wire,
            input_tx,
            session_new: StdMutex::new(HashSet::new()),
            offsets: Mutex::new(HashMap::new()),
            point: StdMutex::new(None),
        }
    }

    async fn work(link: &Link, value: Value) -> Result<()> {
        let method = value.get("method").and_then(Value::as_str).unwrap_or("");
        let done = if method == "script.callFunction" {
            link.type_text(&value).await
        } else {
            link.perform(&value).await
        };
        if let Err(err) = done {
            if err.is::<ContextGone>() {
                link.shared.log.write(json!({
                    "kind": "bidi", "mode": link.shared.config.mode.as_str(),
                    "method": method, "params": value.get("params"),
                    "forwarded": err.to_string(),
                }));
            } else {
                warn!(%err, "input failed; forwarding it to the browser instead");
                link.fall_back(&value, &err);
            }
            link.wire.up_tx.send(value.to_string())?;
        }
        Ok(())
    }
}

impl Ends for Link {
    fn client_sent(&self, text: &str) -> Result<()> {
        let value: Value = serde_json::from_str(text)?;
        match value.get("method").and_then(Value::as_str) {
            Some("input.performActions") if self.shared.config.mode != InputMode::Cdp => {
                self.input_tx.send(value)?;
                return Ok(());
            }
            Some("script.callFunction")
                if self.shared.config.mode != InputMode::Cdp
                    && value.get("params").and_then(inserted_text).is_some() =>
            {
                self.input_tx.send(value)?;
                return Ok(());
            }
            Some("session.new") => {
                if let Some(id) = value.get("id").and_then(Value::as_u64) {
                    self.session_new
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .insert(id);
                }
            }
            Some("browsingContext.setViewport") => {
                // The viewport may move in the window: calibrate again before the next input.
                if let Some(context) = value.pointer("/params/context").and_then(Value::as_str) {
                    self.offsets.try_lock().map_or_else(
                        |_| warn!("cannot reset a viewport offset while input runs"),
                        |mut offsets| {
                            offsets.remove(context);
                        },
                    );
                }
            }
            _ => {}
        }
        self.wire.up_tx.send(text.to_owned())?;
        Ok(())
    }

    fn browser_sent(&self, text: &str) -> Result<()> {
        if let Some(id) = response_id(text) {
            if self.wire.take_reply(id, text)? {
                return Ok(());
            }
            let started = self
                .session_new
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .remove(&id);
            if started && text.starts_with(r#"{"type":"success""#) {
                // Every document loaded from here on gets the probe before its own scripts.
                self.send_private(
                    "script.addPreloadScript",
                    &json!({ "functionDeclaration": format!("() => {{ {PROBE_SOURCE} }}") }),
                )?;
            }
        }
        self.wire.down_tx.send(text.to_owned())?;
        Ok(())
    }
}

/// One step of an `input.performActions` command the proxy carries out itself.
#[derive(Debug, Clone, PartialEq)]
enum Item {
    /// A pointer move, press or release, as the CDP mouse event it amounts to, and the BiDi
    /// action it came from.
    Mouse(MouseEventParams, Value),
    /// A key going down (`true`) or up.
    Key(String, bool),
    Pause(Duration),
}

/// The browsing context an input command is for has closed, as it does when Bombadil ends its
/// test while an action is on its way. The command goes to the browser, which answers it with
/// its own error, and nothing is recorded as a problem.
#[derive(Debug, thiserror::Error)]
#[error("the browsing context is gone")]
struct ContextGone;

/// Why a command goes to the browser as it came.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
enum Unsupported {
    #[error("{0} input sources in one command; only one at a time is carried out")]
    Sources(usize),
    #[error("{0:?} input source")]
    Source(String),
    #[error("pointer type {0:?}")]
    PointerType(String),
    #[error("a move relative to {0:?}")]
    Origin(String),
    #[error("{0:?} pointer action")]
    PointerAction(String),
    #[error("pointer button {0}")]
    Button(u64),
    #[error("{0:?} key action")]
    KeyAction(String),
    #[error("key {0:?}, which has no key in the keymap")]
    Key(String),
}

/// The CDP mouse button of a WebDriver pointer button.
fn mouse_button(button: u64) -> Option<MouseButton> {
    Some(match button {
        0 => MouseButton::Left,
        1 => MouseButton::Middle,
        2 => MouseButton::Right,
        3 => MouseButton::Back,
        4 => MouseButton::Forward,
        _ => return None,
    })
}

/// The steps of one `input.performActions`, given the pointer's last point in viewport
/// coordinates (where a press with no move before it happens).
fn plan(params: &Value, mut point: (f64, f64)) -> Result<Vec<Item>, Unsupported> {
    let empty = Vec::new();
    let sources = params
        .get("actions")
        .and_then(Value::as_array)
        .unwrap_or(&empty);
    let [source] = sources.as_slice() else {
        return Err(Unsupported::Sources(sources.len()));
    };
    let text = |v: &Value, key: &str| v.get(key).and_then(Value::as_str).unwrap_or("").to_owned();
    let actions = source
        .get("actions")
        .and_then(Value::as_array)
        .unwrap_or(&empty);
    let pause = |action: &Value| {
        Item::Pause(Duration::from_millis(
            action.get("duration").and_then(Value::as_u64).unwrap_or(0),
        ))
    };
    let mut items = Vec::new();
    match text(source, "type").as_str() {
        "pointer" => {
            let pointer_type = source
                .pointer("/parameters/pointerType")
                .and_then(Value::as_str)
                .unwrap_or("mouse");
            if pointer_type != "mouse" {
                return Err(Unsupported::PointerType(pointer_type.to_owned()));
            }
            let mut held = MouseButton::None;
            for action in actions {
                let kind = text(action, "type");
                let event = |kind, button, click_count, (x, y): (f64, f64)| MouseEventParams {
                    kind,
                    x,
                    y,
                    button,
                    click_count,
                };
                match kind.as_str() {
                    "pause" => items.push(pause(action)),
                    "pointerMove" => {
                        let origin = action
                            .get("origin")
                            .map_or("viewport", |o| o.as_str().unwrap_or("element"));
                        if origin != "viewport" {
                            return Err(Unsupported::Origin(origin.to_owned()));
                        }
                        let coordinate =
                            |key| action.get(key).and_then(Value::as_f64).unwrap_or(0.0);
                        if let Some(ms) = action.get("duration").and_then(Value::as_u64)
                            && ms > 0
                        {
                            items.push(Item::Pause(Duration::from_millis(ms)));
                        }
                        point = (coordinate("x"), coordinate("y"));
                        items.push(Item::Mouse(
                            event(MouseEventType::MouseMoved, held, None, point),
                            action.clone(),
                        ));
                    }
                    "pointerDown" | "pointerUp" => {
                        let number = action.get("button").and_then(Value::as_u64).unwrap_or(0);
                        let button = mouse_button(number).ok_or(Unsupported::Button(number))?;
                        let down = kind == "pointerDown";
                        held = if down { button } else { MouseButton::None };
                        let kind = if down {
                            MouseEventType::MousePressed
                        } else {
                            MouseEventType::MouseReleased
                        };
                        items.push(Item::Mouse(
                            event(kind, button, Some(1), point),
                            action.clone(),
                        ));
                    }
                    other => return Err(Unsupported::PointerAction(other.to_owned())),
                }
            }
        }
        "key" => {
            for action in actions {
                match text(action, "type").as_str() {
                    "pause" => items.push(pause(action)),
                    kind @ ("keyDown" | "keyUp") => {
                        items.push(Item::Key(text(action, "value"), kind == "keyDown"));
                    }
                    other => return Err(Unsupported::KeyAction(other.to_owned())),
                }
            }
        }
        other => return Err(Unsupported::Source(other.to_owned())),
    }
    Ok(items)
}

/// One client connection joined to one browser connection.
struct Link {
    shared: Arc<Shared>,
    wire: Wire,
    /// Input commands, in the order the client sent them.
    input_tx: mpsc::UnboundedSender<Value>,
    /// Ids of the client's `session.new` commands whose replies have not come yet.
    session_new: StdMutex<HashSet<u64>>,
    /// Each browsing context's viewport offset on the screen, once calibrated.
    offsets: Mutex<HashMap<String, (f64, f64)>>,
    /// Where the pointer was last moved to, in viewport coordinates.
    point: StdMutex<Option<(f64, f64)>>,
}

impl Link {
    /// Send the proxy's own command without waiting for its reply, which is dropped.
    fn send_private(&self, method: &str, params: &Value) -> Result<()> {
        let id = self.wire.private_id();
        self.wire
            .up_tx
            .send(json!({ "id": id, "method": method, "params": params }).to_string())?;
        Ok(())
    }

    /// Send the proxy's own command and wait for its result.
    async fn call(&self, method: &str, params: Value) -> Result<Value> {
        let reply = self
            .wire
            .call(method, json!({ "method": method, "params": params }))
            .await?;
        if reply.get("error").and_then(Value::as_str) == Some("no such frame") {
            return Err(ContextGone.into());
        }
        if reply.get("type").and_then(Value::as_str) == Some("error") {
            bail!(
                "{method} failed: {} {}",
                reply["error"],
                reply.get("message").and_then(Value::as_str).unwrap_or("")
            );
        }
        Ok(reply.get("result").cloned().unwrap_or(Value::Null))
    }

    /// Evaluate `expression` in the context's page; the result's value if it is a string.
    async fn evaluate(&self, context: &str, expression: &str) -> Result<Option<String>> {
        let result = self
            .call(
                "script.evaluate",
                json!({
                    "expression": expression,
                    "target": { "context": context },
                    "awaitPromise": false,
                }),
            )
            .await?;
        if result.get("type").and_then(Value::as_str) == Some("exception") {
            bail!(
                "the page threw: {}",
                result
                    .pointer("/exceptionDetails/text")
                    .unwrap_or(&Value::Null)
            );
        }
        Ok(result
            .pointer("/result/value")
            .and_then(Value::as_str)
            .map(str::to_owned))
    }

    fn pointer(&self) -> Result<&Mutex<PacedPointer>> {
        self.shared
            .pointer
            .as_ref()
            .ok_or_else(|| anyhow!("pointer injection was asked for in cdp input mode"))
    }

    fn probe<'a>(&'a self, context: &'a str) -> BidiProbe<'a> {
        BidiProbe {
            link: self,
            context,
        }
    }

    /// The context's viewport offset, calibrated on first use.
    async fn offset(&self, context: &str, pointer: &mut PacedPointer) -> Result<(f64, f64)> {
        let mut offsets = self.offsets.lock().await;
        if let Some(offset) = offsets.get(context) {
            return Ok(*offset);
        }
        let offset = inject::calibrate(&self.probe(context), pointer, &self.shared.log).await?;
        offsets.insert(context.to_owned(), offset);
        Ok(offset)
    }

    /// Carry out one `input.performActions`, or send it on when it has an action the window
    /// system cannot carry out, and answer the client.
    async fn perform(&self, value: &Value) -> Result<()> {
        let id = value.get("id").cloned().unwrap_or(Value::Null);
        let params = value.get("params").cloned().unwrap_or(Value::Null);
        let context = params
            .get("context")
            .and_then(Value::as_str)
            .context("input.performActions without a context")?
            .to_owned();
        let mode = self.shared.config.mode;
        let mut pointer = self.pointer()?.lock().await;
        let offset = self.offset(&context, &mut pointer).await?;
        let last = self
            .point
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .or_else(|| {
                pointer
                    .pointer
                    .position()
                    .map(|(x, y)| (f64::from(x) - offset.0, f64::from(y) - offset.1))
            })
            .unwrap_or((0.0, 0.0));
        let items = match plan(&params, last) {
            Ok(items) => items,
            Err(why) => {
                self.shared.log.write(json!({
                    "kind": "bidi", "mode": mode.as_str(), "method": "input.performActions",
                    "params": params, "forwarded": why.to_string(),
                }));
                self.shared.config.problems.record(
                    "input",
                    format!(
                        "some input had no {} equivalent and went to the browser over BiDi; see `forwarded` in input.jsonl",
                        mode.as_str()
                    ),
                    false,
                    None,
                );
                self.wire.up_tx.send(value.to_string())?;
                return Ok(());
            }
        };
        let keymap = pointer.pointer.keymap().clone();
        let probe = self.probe(&context);
        for item in items {
            let started = Instant::now();
            let mut event = json!({ "kind": "bidi", "mode": mode.as_str() });
            let delivered = match item {
                Item::Pause(duration) => {
                    tokio::time::sleep(duration).await;
                    continue;
                }
                Item::Mouse(params, action) => {
                    let bounds = pointer.pointer.bounds();
                    let Translation::Inject {
                        screen,
                        steps,
                        clamped,
                    } = translate(&params, pointer.pointer.position(), offset, bounds)?
                    else {
                        bail!("a pointer action without an equivalent reached the pointer");
                    };
                    *self.point.lock().unwrap_or_else(PoisonError::into_inner) =
                        Some((params.x, params.y));
                    event["method"] = json!("Input.dispatchMouseEvent");
                    event["params"] = mouse_params(&params);
                    event["action"] = action;
                    event["screen"] = json!([screen.0, screen.1]);
                    if let Some(asked) = clamped {
                        event["clamped"] = json!([asked.0, asked.1]);
                    }
                    event["steps"] = json!(steps.len());
                    inject::inject(&probe, &mut pointer, &steps).await?
                }
                Item::Key(key, down) => {
                    let steps = translate_key_action(&key, down, &keymap)
                        .ok_or_else(|| anyhow!(Unsupported::Key(key.clone())))?;
                    let name = webdriver_key(&key).map_or(key.as_str(), |(name, _)| name);
                    event["method"] = json!("Input.dispatchKeyEvent");
                    event["params"] =
                        json!({ "type": if down { "keyDown" } else { "keyUp" }, "key": name });
                    event["steps"] = json!(steps.len());
                    inject::inject(&probe, &mut pointer, &steps).await?
                }
            };
            event["waited_ms"] = json!(inject::waited_ms(started));
            event["delivered"] = json!(delivered);
            self.shared.log.write(event);
        }
        self.wire
            .down_tx
            .send(json!({ "type": "success", "id": id, "result": {} }).to_string())?;
        Ok(())
    }

    /// Type the text of Bombadil's `TypeText` (see [`inserted_text`]) as key presses, the
    /// characters the keymap has no key for through the original function, and answer the
    /// client with what the page's last call returned.
    async fn type_text(&self, value: &Value) -> Result<()> {
        let id = value.get("id").cloned().unwrap_or(Value::Null);
        let params = value.get("params").cloned().unwrap_or(Value::Null);
        let text = inserted_text(&params)
            .context("script.callFunction that inserts no text")?
            .to_owned();
        let context = params
            .pointer("/target/context")
            .and_then(Value::as_str)
            .context("script.callFunction without a context")?
            .to_owned();
        let started = Instant::now();
        let mut pointer = self.pointer()?.lock().await;
        let pieces = translate_text(&text, pointer.pointer.keymap());
        let probe = self.probe(&context);
        let (mut delivered, mut steps, mut inserted, mut result) = (true, 0, String::new(), None);
        for piece in pieces {
            match piece {
                TextPiece::Keys(keys) => {
                    steps += keys.len();
                    delivered &= inject::inject(&probe, &mut pointer, &keys).await?;
                }
                TextPiece::Insert(rest) => {
                    let mut call = params.clone();
                    call["arguments"] = json!([{ "type": "string", "value": rest }]);
                    result = Some(self.call("script.callFunction", call).await?);
                    inserted.push_str(&rest);
                }
            }
        }
        let mut event = json!({
            "kind": "bidi", "mode": self.shared.config.mode.as_str(),
            "method": "Input.insertText", "params": { "text": text }, "steps": steps,
        });
        if !inserted.is_empty() {
            // Characters the keymap has no key for went in through the page's function.
            event["inserted"] = json!(inserted);
        }
        event["waited_ms"] = json!(inject::waited_ms(started));
        event["delivered"] = json!(delivered);
        self.shared.log.write(event);
        let result = match result {
            Some(result) => result,
            // The function returns nothing; an evaluation of `undefined` gives the same reply,
            // with the page's realm in it.
            None => {
                self.call(
                    "script.evaluate",
                    json!({
                        "expression": "undefined",
                        "target": { "context": context },
                        "awaitPromise": false,
                    }),
                )
                .await?
            }
        };
        self.wire
            .down_tx
            .send(json!({ "type": "success", "id": id, "result": result }).to_string())?;
        Ok(())
    }

    /// Record input the input route could not carry out (see [`relay::fall_back`]).
    fn fall_back(&self, value: &Value, err: &anyhow::Error) {
        let config = &self.shared.config;
        relay::fall_back(
            &self.shared.log,
            &config.problems,
            "bidi",
            config.mode,
            "the browser over BiDi",
            value,
            err,
        );
    }
}

/// A pointer event as the CDP mouse event it amounts to, for `input.jsonl`.
fn mouse_params(params: &MouseEventParams) -> Value {
    let kind = match params.kind {
        MouseEventType::MousePressed => "mousePressed",
        MouseEventType::MouseReleased => "mouseReleased",
        MouseEventType::MouseMoved | MouseEventType::MouseWheel => "mouseMoved",
    };
    let button = match params.button {
        MouseButton::None => "none",
        MouseButton::Left => "left",
        MouseButton::Middle => "middle",
        MouseButton::Right => "right",
        MouseButton::Back => "back",
        MouseButton::Forward => "forward",
    };
    let mut value = json!({ "type": kind, "x": params.x, "y": params.y, "button": button });
    if let Some(count) = params.click_count {
        value["clickCount"] = json!(count);
    }
    value
}

/// The probe in one browsing context.
struct BidiProbe<'a> {
    link: &'a Link,
    context: &'a str,
}

impl Probe for BidiProbe<'_> {
    async fn seen(&self) -> Result<Option<Seen>> {
        let mut text = self.link.evaluate(self.context, SEEN_EXPRESSION).await?;
        if text.as_deref() == Some("null") {
            // A document that loaded before the preload script was added has no probe yet.
            self.link.evaluate(self.context, PROBE_SOURCE).await?;
            text = self.link.evaluate(self.context, SEEN_EXPRESSION).await?;
        }
        Ok(text
            .filter(|t| t != "null")
            .map(|t| serde_json::from_str(&t))
            .transpose()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use MouseEventType::{MouseMoved, MousePressed, MouseReleased};

    fn perform(actions: &Value) -> Value {
        json!({ "context": "c", "actions": actions })
    }

    #[test]
    fn reads_response_ids_cheaply() {
        assert_eq!(
            response_id(r#"{"type":"success","id":12,"result":{}}"#),
            Some(12)
        );
        assert_eq!(
            response_id(r#"{"type":"error","id":3,"error":"x"}"#),
            Some(3)
        );
        assert_eq!(
            response_id(r#"{"type":"event","method":"log.entryAdded"}"#),
            None
        );
    }

    #[test]
    fn a_double_click_is_a_move_and_two_presses_with_a_count_of_one() {
        let params = perform(&json!([{ "type": "pointer", "id": "mouse", "actions": [
            { "type": "pointerMove", "x": 10.0, "y": 20.0 },
            { "type": "pointerDown", "button": 0 }, { "type": "pointerUp", "button": 0 },
            { "type": "pointerDown", "button": 0 }, { "type": "pointerUp", "button": 0 },
        ]}]));
        let items = plan(&params, (0.0, 0.0)).unwrap();
        let kinds: Vec<_> = items
            .iter()
            .map(|item| match item {
                Item::Mouse(p, _) => (p.kind, p.x, p.y, p.click_count),
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(
            kinds,
            [
                (MouseMoved, 10.0, 20.0, None),
                (MousePressed, 10.0, 20.0, Some(1)),
                (MouseReleased, 10.0, 20.0, Some(1)),
                (MousePressed, 10.0, 20.0, Some(1)),
                (MouseReleased, 10.0, 20.0, Some(1)),
            ]
        );
    }

    #[test]
    fn a_press_with_no_move_happens_where_the_pointer_was() {
        let params = perform(&json!([{ "type": "pointer", "id": "mouse", "actions": [
            { "type": "pointerDown", "button": 2 }, { "type": "pause", "duration": 5 },
        ]}]));
        let items = plan(&params, (3.0, 4.0)).unwrap();
        assert!(matches!(
            &items[0],
            Item::Mouse(MouseEventParams { kind: MouseEventType::MousePressed, x, y, button: MouseButton::Right, .. }, _)
                if (*x, *y) == (3.0, 4.0)
        ));
        assert_eq!(items[1], Item::Pause(Duration::from_millis(5)));
    }

    #[test]
    fn what_the_window_system_cannot_do_goes_on_as_it_came() {
        let wheel = perform(&json!([{ "type": "wheel", "id": "wheel", "actions": [] }]));
        assert_eq!(
            plan(&wheel, (0.0, 0.0)),
            Err(Unsupported::Source("wheel".into()))
        );
        let two = perform(&json!([
            { "type": "key", "id": "k", "actions": [] },
            { "type": "pointer", "id": "m", "actions": [] },
        ]));
        assert_eq!(plan(&two, (0.0, 0.0)), Err(Unsupported::Sources(2)));
        let element = perform(&json!([{ "type": "pointer", "id": "m", "actions": [
            { "type": "pointerMove", "x": 0, "y": 0, "origin": { "type": "element" } },
        ]}]));
        assert_eq!(
            plan(&element, (0.0, 0.0)),
            Err(Unsupported::Origin("element".into()))
        );
        let pen = perform(&json!([{ "type": "pointer", "id": "p",
            "parameters": { "pointerType": "pen" }, "actions": [] }]));
        assert_eq!(
            plan(&pen, (0.0, 0.0)),
            Err(Unsupported::PointerType("pen".into()))
        );
        let button = perform(&json!([{ "type": "pointer", "id": "m", "actions": [
            { "type": "pointerDown", "button": 7 },
        ]}]));
        assert_eq!(plan(&button, (0.0, 0.0)), Err(Unsupported::Button(7)));
    }

    /// The start of Bombadil's `INSERT_TEXT_FUNCTION` (`lib/bombadil-bidi/src/actions.rs` at
    /// cfb7a60), which goes on to scroll the field.
    const BOMBADIL_INSERT: &str = "(text) => {\n    document.execCommand(\"insertText\", false, text);\n    const field = document.activeElement;\n}";

    #[test]
    fn only_bombadils_text_insertion_is_typed() {
        let call = |declaration: &str, arguments: Value| {
            json!({ "functionDeclaration": declaration, "arguments": arguments,
                    "target": { "context": "c" }, "awaitPromise": false })
        };
        let text = json!([{ "type": "string", "value": "hé!" }]);
        assert_eq!(
            inserted_text(&call(BOMBADIL_INSERT, text.clone())),
            Some("hé!")
        );
        assert_eq!(
            inserted_text(&call("() => document.title", json!([]))),
            None
        );
        let other = "(text) => { document.execCommand(\"bold\"); }";
        assert_eq!(inserted_text(&call(other, text.clone())), None);
        let two = json!([{ "type": "string", "value": "a" }, { "type": "string", "value": "b" }]);
        assert_eq!(inserted_text(&call(BOMBADIL_INSERT, two)), None);
        let number = json!([{ "type": "number", "value": 3 }]);
        assert_eq!(inserted_text(&call(BOMBADIL_INSERT, number)), None);
    }

    #[test]
    fn keys_go_down_and_up_in_order() {
        let params = perform(&json!([{ "type": "key", "id": "keyboard", "actions": [
            { "type": "keyDown", "value": "\u{E003}" }, { "type": "keyUp", "value": "\u{E003}" },
        ]}]));
        assert_eq!(
            plan(&params, (0.0, 0.0)).unwrap(),
            [
                Item::Key("\u{E003}".into(), true),
                Item::Key("\u{E003}".into(), false)
            ]
        );
    }
}
