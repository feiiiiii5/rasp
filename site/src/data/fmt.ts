import parity from "./fmt-parity.json";

export { parity };

export const engines = [
  { files: "JavaScript, TypeScript, JSX, TSX", engine: "oxc_formatter" },
  { files: "CSS, SCSS, Less", engine: "oxc_formatter_css" },
  { files: "JSON, JSONC, JSON5", engine: "oxc_formatter_json" },
  { files: "Markdown", engine: "oxc_formatter_markdown" },
  { files: "YAML", engine: "oxc_formatter_yaml" },
  { files: "HTML, Vue, Astro", engine: "oxc_formatter_htmlish" },
  { files: "TOML", engine: "oxc_formatter_toml" },
  { files: "GraphQL", engine: "oxc_formatter_graphql" },
  { files: "Svelte", engine: "port of prettier-plugin-svelte" },
  {
    files:
      "JS, TS, JSON, CSS and GraphQL in a project configured by biome.json",
    engine:
      "Biome's own formatter crates (biome_js_formatter and friends), so output matches the Biome CLI",
  },
  {
    files: "Python",
    engine: "ruff format, with ruff.toml and pyproject.toml discovery",
  },
];

export const sources = [
  "rasp.toml [fmt], with [fmt.javascript], [fmt.json], [fmt.css], [fmt.markdown], [fmt.html], [fmt.yaml], [fmt.toml], [fmt.graphql], [fmt.python] and [[fmt.overrides]] tables. These win over everything else.",
  'Prettier config: package.json "prettier", package.yaml, .prettierrc (JSON or YAML), .prettierrc.json, .json5, .yaml, .yml, .toml, and .prettierrc / prettier.config in js, cjs, mjs, ts, cts and mts. JavaScript configs are read without running them, following require() and import into other config files and shared config packages; a config that computes its options is evaluated with node. A string value loads a shared config from node_modules. overrides with files and excludeFiles apply per glob.',
  "Oxfmt config: .oxfmtrc.json, .oxfmtrc.jsonc, and oxfmt.config in ts and mts, including overrides and ignorePatterns. Next to a Prettier config in the same folder, the oxfmt config applies. The width is 100 unless the config or the nearest .editorconfig at or above it sets one, as in oxfmt. package.json keys keep their order, although oxfmt sorts them. .svelte files are left alone unless the config has the svelte option. sortImports, sortTailwindcss and jsdoc are reported as not supported.",
  "Biome config: biome.json or biome.jsonc, including extends, formatter, javascript.formatter, json.formatter, css.formatter, html.formatter, overrides and files.includes (or the older include and ignore). Under a Biome config, the languages Biome formats follow Biome; SCSS and Less use the nearest Prettier config or Biome's settings, and Markdown, YAML and TOML are left alone unless a Prettier config exists.",
  ".editorconfig: indent_style, indent_size, tab_width, max_line_length, end_of_line and quote_type, below the formatter config like Prettier does.",
  ".prettierignore in the project root, or the files given with --ignore-path, on top of .gitignore and .raspignore.",
];

export const prettierOptions: { option: string; support: string }[] = [
  { option: "printWidth", support: "all engines" },
  { option: "tabWidth", support: "all engines" },
  { option: "useTabs", support: "all engines" },
  {
    option: "endOfLine",
    support: "all engines, auto keeps the first line ending found in the file",
  },
  { option: "semi", support: "JS, TS and embedded scripts" },
  {
    option: "singleQuote",
    support: "JS, TS, CSS, JSON5, YAML, Markdown, Python",
  },
  { option: "jsxSingleQuote", support: "JSX, TSX" },
  { option: "quoteProps", support: "JS, TS, JSON5" },
  {
    option: "trailingComma",
    support:
      "JS, TS, SCSS maps, JSONC, JSON5, YAML flow collections, TOML arrays",
  },
  { option: "bracketSpacing", support: "JS, TS, JSON, YAML" },
  { option: "objectWrap", support: "JS, TS, JSON" },
  { option: "bracketSameLine", support: "JSX, HTML, Vue, Astro, Svelte" },
  { option: "arrowParens", support: "JS, TS" },
  { option: "proseWrap", support: "Markdown, YAML" },
  { option: "htmlWhitespaceSensitivity", support: "HTML, Vue, Astro, Svelte" },
  {
    option: "astroCompressHTML",
    support:
      "Astro, as prettier-plugin-astro: jsx, html (or true) or none (or false). The default follows the project: compressHTML of astro.config, else the astro version in package.json (jsx from 7, html from 3, none before)",
  },
  {
    option: "astroAllowShorthand",
    support:
      "Astro: true writes a={a} as {a}, false writes {a} as a={a}, unset keeps what is written",
  },
  {
    option: "astroSkipFrontmatter",
    support: "Astro, leaves the frontmatter as written",
  },
  { option: "vueIndentScriptAndStyle", support: "Vue script and style blocks" },
  {
    option: "svelteIndentScriptAndStyle",
    support:
      "Svelte script and style blocks, on by default as in prettier-plugin-svelte",
  },
  {
    option: "svelteSortOrder",
    support:
      "Svelte, any order of options, scripts, markup and styles, or none to keep the order of the file",
  },
  {
    option: "svelteAllowShorthand",
    support:
      "Svelte: {src} for src={src}, on by default as in prettier-plugin-svelte; false writes {src} as src={src}",
  },
  {
    option: "embeddedLanguageFormatting",
    support:
      "code in Markdown fences, HTML and Vue blocks, CSS in JS; TOML in Markdown and Vue is left as written, as Prettier does",
  },
  {
    option: "singleAttributePerLine",
    support: "JSX, HTML, Vue, Astro, Svelte",
  },
  { option: "experimentalOperatorPosition", support: "JS, TS" },
  {
    option: "requirePragma",
    support:
      "all engines except plain JSON, which Prettier formats regardless (JSONC, JSON5 and package.json still need the pragma)",
  },
  {
    option: "experimentalTernaries",
    support: "not supported, reported and ignored",
  },
  { option: "insertPragma", support: "not supported, reported and ignored" },
  {
    option: "parser",
    support:
      "picks the formatter for files of its own language, and in overrides for any file (json-stringify for lerna.json, scss for a .css file); mdx is formatted as Markdown; a file set to lwc or glimmer, or to svelte when it is not a .svelte file, is left as written with a warning",
  },
  { option: "plugins", support: "not supported, reported and ignored" },
];

export const biomeOptions: { option: string; support: string }[] = [
  {
    option: "indentStyle, indentWidth, lineWidth, lineEnding",
    support: "all languages, Biome's tab default included",
  },
  {
    option: "bracketSpacing, bracketSameLine",
    support: "mapped to the Prettier options",
  },
  {
    option: "attributePosition",
    support: "multiline maps to singleAttributePerLine",
  },
  {
    option: "expand",
    support:
      "auto, always and never, as in Biome; package.json expands by default",
  },
  {
    option: "quoteStyle, jsxQuoteStyle, quoteProperties",
    support: "mapped to singleQuote, jsxSingleQuote and quoteProps",
  },
  {
    option: "trailingCommas, semicolons, arrowParentheses",
    support: "mapped to trailingComma, semi and arrowParens",
  },
  {
    option: "operatorLinebreak",
    support: "mapped to experimentalOperatorPosition",
  },
  {
    option: "whitespaceSensitivity, indentScriptAndStyle",
    support: "mapped to the HTML options",
  },
  {
    option: "enabled per language, includes",
    support: "decide which files are formatted",
  },
  {
    option: "css.parser.cssModules, css.parser.tailwindDirectives",
    support: "passed to the Biome CSS parser",
  },
  { option: "useEditorconfig", support: "turns .editorconfig on or off" },
  {
    option: "selfCloseVoidElements and anything else",
    support: "reported and ignored",
  },
];
