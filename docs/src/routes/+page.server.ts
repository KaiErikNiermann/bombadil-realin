import site from '#lib/site.json';
import {highlight} from '../../highlight.ts';

/** The install command, highlighted at build time. */
export async function load() {
  return {install: await highlight(site.install, 'sh')};
}
