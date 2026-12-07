// See https://svelte.dev/docs/kit/types#app.d.ts
declare global {
  namespace App {}
}

declare module '*.md' {
  import type {Component} from 'svelte';
  const content: Component;
  export default content;
  export const metadata: Readonly<Record<string, unknown>>;
}

// Makes this file a module, which `declare global` above requires.
// oxlint-disable-next-line unicorn/require-module-specifiers
export {};
