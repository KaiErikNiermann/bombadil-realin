// TypeDoc reads the library's TypeScript API (functions, interfaces, types)
// into JSON for the API reference page: one module per entry point in
// src/lib/api/config.json, which also names each one's import specifier.
import api from './src/lib/api/config.json' with {type: 'json'};
import site from './src/lib/site.json' with {type: 'json'};

/** @type {Partial<import('typedoc').TypeDocOptions>} */
export default {
  entryPoints: Object.keys(api.entries).map((file) => `../${file}`),
  tsconfig: `../${api.tsconfig}`,
  outputs: [{name: 'json', path: 'src/lib/api/typedoc.json'}],
  readme: 'none',
  excludePrivate: true,
  excludeProtected: true,
  excludeInternal: true,
  excludeExternals: true,
  // Links to the source on GitHub, at the default branch: set explicitly so
  // the build does not depend on which remote the checkout has.
  disableGit: true,
  basePath: '..',
  // {path} in the link is relative to this, else to the entry points'
  // common directory, which drops a leading `src/`.
  displayBasePath: '..',
  gitRevision: site.branch,
  // TypeDoc's own placeholders, filled in per declaration.
  sourceLinkTemplate: site.repository + '/blob/{gitRevision}/{path}#L{line}',
  // A warning (a signature naming a type the package does not export, a
  // broken {@link}) is a defect in the reference: fail the build on it.
  treatWarningsAsErrors: true,
};
