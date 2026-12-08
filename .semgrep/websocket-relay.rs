async fn own_bridge(url: &str, listener: tokio::net::TcpListener, app: axum::Router) {
    // ruleid: realin-websocket-relay-outside-relay
    let _up = tokio_tungstenite::connect_async_with_config(url, None, true).await;
    // ruleid: realin-websocket-relay-outside-relay
    let _up = tokio_tungstenite::connect_async(url).await;
    // A plain HTTP server, such as the harness's page server, is not a bridge.
    // ok: realin-websocket-relay-outside-relay
    let _served = axum::serve(listener, app).await;
}

fn own_upgrade(ws: axum::extract::WebSocketUpgrade) -> axum::response::Response {
    // ruleid: realin-websocket-relay-outside-relay
    ws.on_upgrade(|socket| async move { drop(socket) })
}

fn through_the_relay(listener: tokio::net::TcpListener, app: axum::Router) {
    // ok: realin-websocket-relay-outside-relay
    let _handle = relay::serve(listener, app, log, |addr| format!("ws://{addr}/session"));
    // ok: realin-websocket-relay-outside-relay
    let _route = axum::routing::any(relay::route::<Shared>);
}
