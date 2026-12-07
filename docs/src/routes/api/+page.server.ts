import {apiReference} from '#lib/api/reference.server.ts';

export async function load() {
  return {api: await apiReference()};
}
