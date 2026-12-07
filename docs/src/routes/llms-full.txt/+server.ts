import {llmsFull} from '#lib/server/llms.ts';

export const prerender = true;

/** Every page and the API reference as one Markdown file. */
export async function GET() {
  return new Response(await llmsFull(), {
    headers: {'content-type': 'text/plain; charset=utf-8'},
  });
}
