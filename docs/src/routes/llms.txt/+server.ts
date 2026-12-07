import {llmsIndex} from '#lib/server/llms.ts';

export const prerender = true;

/** The llms.txt index (https://llmstxt.org): every page, one line each. */
export function GET() {
  return new Response(llmsIndex(), {
    headers: {'content-type': 'text/plain; charset=utf-8'},
  });
}
