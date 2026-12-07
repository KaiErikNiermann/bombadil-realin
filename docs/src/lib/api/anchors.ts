import GithubSlugger from 'github-slugger';

const slugger = new GithubSlugger();

/** The fragment id of an interface member: `Options-timeout`. */
export function anchorFor(scope: string, name: string): string {
  slugger.reset();
  return `${scope}${slugger.slug(name)}`;
}

/** The heading of one module's exports. */
export const moduleAnchor = (specifier: string) =>
  `module-${specifier.replaceAll('/', '-')}`;
