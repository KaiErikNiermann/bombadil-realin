---
title: Quickstart
description: A first working example, from import to result.
---

# Quickstart

This page walks through one complete use of bombadil-realin: import it, call it, and look at what comes back. Replace the example below with the shortest program that does something useful with the library.

## 1. Import the package

```ts
import * as lib from 'bombadil-realin';

const exported: readonly string[] = Object.keys(lib);
console.log(exported);
```

This block is type-checked against the library when the site is built, so a renamed export or a changed signature fails the build instead of shipping a broken example. Hover a name in it to see its type.

## 2. Run it

```bash
node example.ts
```

Node 22.18 and later run a TypeScript file directly when it uses only erasable syntax; otherwise compile it first or use a bundler.

## 3. Next steps

- [Installation](/docs/installation) covers the supported runtimes and the entry points.
- [Writing pages](/docs/guide/writing-pages) explains how to add a page like this one.
- The [API reference](/api) lists every export with its signature and doc comment.
