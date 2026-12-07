---
title: The proxy alone
description: Put realin's input proxy in front of a Chrome you started yourself.
---

# The proxy alone

`realin run` starts the display, Chrome and Bombadil for you. To use an existing setup instead, start only the proxy in front of a Chrome that has its debugging port open and runs on a display the proxy can reach.

## From TypeScript

```ts
import { startProxy } from 'bombadil-realin';

const proxy = await startProxy({
  upstream: '127.0.0.1:9222', // Chrome's --remote-debugging-port
  input: 'x11',
  display: ':3', // the X display Chrome runs on
  eventLog: 'input.jsonl',
});
console.log(proxy.url); // give this to bombadil browser test-external --remote-debugger
await proxy.close();
```

For the `wayland` route, give `eisBus`, the D-Bus address of the session bus a KWin 6.1 or later runs on, instead of `display`. The proxy refuses a route without the value it needs, and warns about a value the route ignores.

## From the command line

```bash
realin proxy --upstream 127.0.0.1:9222 --display :3 --event-log input.jsonl
realin proxy --upstream 127.0.0.1:9222 --input wayland --eis-bus "$DBUS_SESSION_BUS_ADDRESS"
```

Once it listens, the proxy prints one JSON line with the address to give Bombadil, and runs until interrupted:

```json
{"event": "listening", "url": "http://127.0.0.1:41237", "input": "x11"}
```

## What it needs from the setup

- The proxy connects to the X display with the usual `XAUTHORITY` lookup. `realin run` instead gives each run's display a random cookie, so other local users cannot connect to it; do the same for a display you start.
- Over EIS, KWin routes the events as it would a physical device's, to whichever of its windows gets them, so Chrome should be the only window on that compositor, as it is in `realin run`.
- The proxy listens only on loopback (`--listen` refuses other addresses) and refuses requests with a non-local `Host` or any `Origin` header, as Chrome's own debugging port does.
