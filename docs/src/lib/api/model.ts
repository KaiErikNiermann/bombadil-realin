/**
 * The API reference as pages receive it (built by `reference.server.ts`).
 * HTML fields are rendered at build time from the library's own comments.
 */

export interface ApiMember {
  readonly name: string;
  /** Fragment id on the API page. */
  readonly anchor: string;
  /** Highlighted TypeScript, empty when the member has no type of its own. */
  readonly signature: string;
  /** The same signature as plain text, for the llms.txt files. */
  readonly signatureSource: string;
  readonly description: string;
  /** The description's Markdown, before it was rendered. */
  readonly descriptionSource: string;
  readonly default?: string;
}

type ApiEntryKind = 'function' | 'const' | 'interface' | 'type';

export interface ApiEntry {
  readonly kind: ApiEntryKind;
  readonly name: string;
  readonly anchor: string;
  readonly signature: string;
  /** The same signature as plain text, for the llms.txt files. */
  readonly signatureSource: string;
  readonly description: string;
  /** The description's Markdown, before it was rendered. */
  readonly descriptionSource: string;
  /** Link to the declaration on GitHub. */
  readonly source: string;
  /** An interface's properties; empty otherwise. */
  readonly members: readonly ApiMember[];
}

export interface ApiModule {
  /** What to import it from: the package's name or a subpath of it. */
  readonly specifier: string;
  readonly entries: readonly ApiEntry[];
}

export interface ApiReference {
  readonly modules: readonly ApiModule[];
}
