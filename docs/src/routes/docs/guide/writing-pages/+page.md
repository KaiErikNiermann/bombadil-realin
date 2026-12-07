---
title: Writing pages
description: How a page of this site is written, and what each piece of it renders as.
---

<script lang="ts">
  import Note from '#lib/components/Note.svelte';
</script>

# Writing pages

Every page under `/docs` is a Markdown file, `src/routes/docs/<path>/+page.md`, compiled by mdsvex. A page appears in the sidebar, the previous and next links and the search once it has an entry in `src/lib/nav.ts`; the order there is the reading order.

## Headings

The page title is the one `#` heading. Every `##` and `###` heading gets an id and appears in "On this page" beside the article, and every heading from `##` down is a search result of its own. Link to a heading with its id, as in [Code blocks](#code-blocks).

Links between pages are written from the site root, like `/docs/quickstart`. The build adds the base path the site is served under and fails on any link or fragment that leads nowhere.

## Notes

A note sets a paragraph apart from the text around it. Import the component in the page's `<script>` block, then wrap the paragraphs, with a blank line inside each tag:

```svelte
<Note tone="warn">

Text of the note, in Markdown.

</Note>
```

<Note tone="warn">

This is a note with `tone="warn"`. Without a tone it takes the accent tint. Use one for something a reader would regret missing, not for emphasis in general.

</Note>

## Code blocks

Fenced code is highlighted at build time in a light and a dark theme, and every block gets a copy button in its top corner.

```json
{
  "name": "example",
  "private": true
}
```

## Checked snippets

TypeScript and JavaScript blocks are compiled against the library's types with twoslash. A snippet that does not compile fails the build, and hovering a name shows its type. Setup the reader does not need goes above a line `// ---cut---`, which hides everything before it:

```ts
import * as lib from 'bombadil-realin';
// ---cut---
const names = Object.keys(lib);
```

A block that is a sketch rather than real code opts out with `notwoslash` after the language, as in `ts notwoslash`.

## Tables

A table wider than the page scrolls sideways inside its own box, so it never widens the page on a phone.

| Piece | Written as | Rendered as |
| --- | --- | --- |
| Note | `<Note>` around paragraphs | a tinted block |
| Code block | a fenced block with a language | highlighted code with a copy button |
| Heading | `##` or `###` | an entry in "On this page" and in search |

## Text for language models

The build also writes `/llms.txt`, an index of every page, and `/llms-full.txt`, every page's text in one Markdown file. Both are made from the Markdown sources, so a page needs no extra work to appear there. HTML other than the `<script>` block and `<Note>` has no plain-text form and fails the build; put it in a component instead.
