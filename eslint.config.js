// @ts-check
import js from "@eslint/js";
import security from "eslint-plugin-security";
import sonarjs from "eslint-plugin-sonarjs";
import unicorn from "eslint-plugin-unicorn";
import globals from "globals";
import tseslint from "typescript-eslint";

export default tseslint.config(
  { ignores: ["**/dist/**", "**/binaries/**", "node_modules/**", ".artifacts/**", ".remember/**", ".scratch/**", "docs/**", "crates/realin/src/view/vendor/**"] },
  js.configs.recommended,
  ...tseslint.configs.strictTypeChecked,
  ...tseslint.configs.stylisticTypeChecked,
  sonarjs.configs.recommended,
  unicorn.configs.recommended,
  security.configs.recommended,
  {
    languageOptions: {
      globals: { ...globals.node },
      parserOptions: { projectService: true, tsconfigRootDir: import.meta.dirname },
    },
    rules: {
      // `null` is part of the JSON shapes realin prints and of Node's own APIs.
      "unicorn/no-null": "off",
      // Both reject standard TSDoc: one-line `/** ... */` comments and `*`-prefixed blocks.
      "unicorn/single-line-block-comment-style": "off",
      "unicorn/no-asterisk-prefix-in-documentation-comments": "off",
      // Keep the rule, but allow the names Node's own APIs use.
      "unicorn/name-replacements": [
        "error",
        { allowList: { args: true, env: true, dir: true, runDir: true, runDirs: true, runsDir: true, fromDir: true } },
      ],
      // Paths and arguments are built from the caller's own options, not from untrusted input.
      "security/detect-non-literal-fs-filename": "off",
    },
  },
  {
    // Bombadil specs run inside Bombadil, against a page's DOM.
    files: ["examples/specs/**/*.ts"],
    languageOptions: { globals: { ...globals.browser } },
  },
  {
    files: ["eslint.config.js"],
    ...tseslint.configs.disableTypeChecked,
  },
  {
    // The page probe realin installs in every page (crates/realin/src/proxy.rs): a plain script.
    files: ["crates/**/*.js"],
    ...tseslint.configs.disableTypeChecked,
    languageOptions: {
      sourceType: "script",
      globals: { ...globals.browser },
      parserOptions: { projectService: false, project: false, program: null },
    },
    // Setting page globals and wrapping fetch is what the probe is for.
    rules: {
      ...tseslint.configs.disableTypeChecked.rules,
      "unicorn/no-global-object-property-assignment": "off",
    },
  },
);
