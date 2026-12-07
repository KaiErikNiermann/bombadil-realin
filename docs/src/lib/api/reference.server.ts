/**
 * The API reference, generated from the library itself: TypeDoc's JSON
 * (`pnpm run api`, over the entry points in `config.json`) for functions,
 * interfaces, constants and type aliases.
 *
 * It is read at build time; pages get plain data with HTML already
 * rendered.
 */

import {marked, type Tokens} from 'marked';
import type {JSONOutput} from 'typedoc';

import {highlight} from '../../../highlight.ts';
import {anchorFor} from './anchors.ts';
import config from './config.json';
import type {ApiEntry, ApiMember, ApiModule, ApiReference} from './model.ts';
import typedocJson from './typedoc.json';
import {signatureText, typeText} from './types.ts';

const project = typedocJson as unknown as JSONOutput.ProjectReflection;

if (!project.schemaVersion) {
  throw new Error('typedoc.json is not what it seems');
}

/** TypeDoc reflection kinds this page reads (typedoc's ReflectionKind). */
const Kind = {
  Module: 2,
  Variable: 32,
  Function: 64,
  Interface: 256,
  TypeAlias: 2_097_152,
} as const;

/**
 * Markdown as HTML. Fenced code is highlighted like the pages' blocks, in a
 * box that scrolls sideways, but not type-checked: examples in doc
 * comments are often sketches (`command({ ... })`).
 */
async function markdown(text: string): Promise<string> {
  if (!text) return '';
  const tokens = marked.lexer(text, {gfm: true});
  const blocks: Tokens.Code[] = [];
  marked.walkTokens(tokens, (token) => {
    if (token.type === 'code') blocks.push(token as Tokens.Code);
  });
  const html = await Promise.all(
    blocks.map((block) =>
      highlight(block.text, block.lang, {meta: 'notwoslash'})
    )
  );
  for (const [index, block] of blocks.entries()) {
    // Rendered as it is: the highlighted block replaces the fence.
    Object.assign(block, {
      type: 'html',
      block: true,
      pre: false,
      text: html[index],
    });
  }
  return marked.parser(tokens, {async: false, gfm: true});
}

const commentText = (comment: JSONOutput.Comment | undefined): string =>
  (comment?.summary ?? []).map((part) => part.text).join('');

/** Markdown as both fields an entry carries: rendered and as written. */
const prose = async (source: string) => ({
  description: await markdown(source),
  descriptionSource: source,
});

/** A TypeDoc comment's summary, then any `@example` blocks, as prose. */
async function commentProse(comment: JSONOutput.Comment | undefined) {
  const examples = (comment?.blockTags ?? [])
    .filter((tag) => tag.tag === '@example')
    .map((tag) => tag.content.map((part) => part.text).join(''));
  return prose([commentText(comment), ...examples].join('\n\n'));
}

/** A signature as both fields an entry carries: highlighted and plain. */
const code = async (source: string) => ({
  signature: await highlight(source, 'ts', {meta: 'notwoslash', copy: false}),
  signatureSource: source,
});

/**
 * The import specifier of each entry point, keyed by its file relative to
 * the library root, in the order the page lists them.
 */
const SPECIFIERS: Readonly<Record<string, string>> = config.entries;

/** The specifier a TypeDoc module is published under, from its file. */
function specifierOf(module: JSONOutput.DeclarationReflection): string {
  const file = module.sources?.[0]?.fileName ?? '';
  const specifier = SPECIFIERS[file];
  if (!specifier) {
    throw new Error(
      `no import specifier for ${file || module.name}: add it to src/lib/api/config.json`
    );
  }
  return specifier;
}

async function interfaceMembers(
  declaration: JSONOutput.DeclarationReflection
): Promise<ApiMember[]> {
  return Promise.all(
    (declaration.children ?? []).map(async (child) => {
      const optional = child.flags.isOptional ? '?' : '';
      const readonly = child.flags.isReadonly ? 'readonly ' : '';
      // A method has signatures instead of a type: `now(): number`.
      const [method] = child.signatures ?? [];
      const type = child.type ? typeText(child.type) : 'unknown';
      return {
        name: child.name,
        anchor: anchorFor(`${declaration.name}-`, child.name),
        ...(await code(
          method
            ? `${child.name}${optional}${signatureText(method, ': ')}`
            : `${readonly}${child.name}${optional}: ${type}`
        )),
        ...(await commentProse(method?.comment ?? child.comment)),
      };
    })
  );
}

async function entry(
  declaration: JSONOutput.DeclarationReflection
): Promise<ApiEntry | undefined> {
  const {name} = declaration;
  const source = declaration.sources?.[0]?.url;
  // The symbol's own name, case and all: `/api#parseConfig`.
  const base = {name, anchor: name, source: source ?? ''};

  switch (declaration.kind) {
    case Kind.Function: {
      const [signature] = declaration.signatures ?? [];
      if (!signature) return undefined;
      return {
        ...base,
        kind: 'function',
        ...(await code(`function ${name}${signatureText(signature, ': ')}`)),
        ...(await commentProse(signature.comment)),
        members: [],
      };
    }
    case Kind.Variable: {
      const type = declaration.type ? typeText(declaration.type) : 'unknown';
      return {
        ...base,
        kind: 'const',
        ...(await code(`const ${name}: ${type}`)),
        ...(await commentProse(declaration.comment)),
        members: [],
      };
    }
    case Kind.Interface: {
      const generics = declaration.typeParameters?.length
        ? `<${declaration.typeParameters
            .map((p) => p.name + (p.type ? ` extends ${typeText(p.type)}` : ''))
            .join(', ')}>`
        : '';
      return {
        ...base,
        kind: 'interface',
        ...(await code(`interface ${name}${generics}`)),
        ...(await commentProse(declaration.comment)),
        members: await interfaceMembers(declaration),
      };
    }
    case Kind.TypeAlias: {
      const type = declaration.type ? typeText(declaration.type) : 'unknown';
      return {
        ...base,
        kind: 'type',
        ...(await code(`type ${name} = ${type}`)),
        ...(await commentProse(declaration.comment)),
        members: [],
      };
    }
    default: {
      return undefined;
    }
  }
}

async function moduleOf(
  specifier: string,
  declarations: readonly JSONOutput.DeclarationReflection[]
): Promise<ApiModule> {
  const entries = await Promise.all(declarations.map((child) => entry(child)));
  return {
    specifier,
    entries: entries.filter((e): e is ApiEntry => e !== undefined),
  };
}

/**
 * One module per entry point. With a single entry point TypeDoc puts the
 * exports on the project itself rather than in a module.
 */
async function modules(): Promise<ApiModule[]> {
  const children = project.children ?? [];
  const [only, ...others] = Object.values(SPECIFIERS);
  return only !== undefined && others.length === 0
    ? [await moduleOf(only, children)]
    : Promise.all(
        children
          .filter((child) => child.kind === Kind.Module)
          .map((module) => moduleOf(specifierOf(module), module.children ?? []))
      );
}

async function build(): Promise<ApiReference> {
  const order = Object.values(SPECIFIERS);
  const all = await modules();
  all.sort((a, b) => order.indexOf(a.specifier) - order.indexOf(b.specifier));
  return {modules: all};
}

/** The whole reference, built once per build. */
export const apiReference = (() => {
  let built: Promise<ApiReference> | undefined;
  return () => (built ??= build());
})();
