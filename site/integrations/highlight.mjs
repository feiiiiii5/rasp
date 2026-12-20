import { readFileSync } from "node:fs";
import { createHighlighter } from "shiki";

const reference = JSON.parse(
  readFileSync(
    new URL("../src/generated/reference.json", import.meta.url),
    "utf8",
  ),
).commands;

const subcommands = new Set(reference.map((command) => command.name));

const nested = new Map(
  reference.map((command) => [
    command.name,
    new Set(
      (command.subcommands ?? []).map((sub) =>
        (typeof sub === "string" ? sub : sub.name).split(" ").at(-1),
      ),
    ),
  ]),
);

function raspCommand(words) {
  const [, command, next] = words;
  if (command === undefined || command.startsWith("-")) return true;
  if (subcommands.has(command)) {
    const children = nested.get(command);
    return (
      !children?.size ||
      next === undefined ||
      next.startsWith("-") ||
      /^(?:\d?>>?|\||&&|;)/.test(next) ||
      children.has(next)
    );
  }
  return words.slice(1).every((word) => /^[\w./*@~-]+$/.test(word));
}

const themes = { light: "github-light-default", dark: "github-dark-default" };
const colorReplacements = { "github-light-default": { "#6e7781": "#57606a" } };

const grammars = [
  "bash",
  "toml",
  "json",
  "jsonc",
  "yaml",
  "typescript",
  "tsx",
  "javascript",
  "python",
  "rust",
  "go",
  "diff",
  "dotenv",
  "html",
  "css",
  "markdown",
  "ini",
  "xml",
  "ruby",
  "sql",
  "dockerfile",
  "make",
];

const labels = {
  bash: "Shell",
  console: "Terminal",
  output: "Output",
  toml: "TOML",
  json: "JSON",
  jsonc: "JSON",
  yaml: "YAML",
  typescript: "TypeScript",
  tsx: "TSX",
  javascript: "JavaScript",
  python: "Python",
  rust: "Rust",
  go: "Go",
  diff: "Diff",
  dotenv: ".env",
  html: "HTML",
  css: "CSS",
  markdown: "Markdown",
  ini: "INI",
  xml: "XML",
  ruby: "Ruby",
  sql: "SQL",
  dockerfile: "Dockerfile",
  make: "Makefile",
  ignore: "Ignore file",
  script: "Shell script",
  text: "Text",
};

const byName = {
  Dockerfile: "dockerfile",
  Makefile: "make",
  ".raspignore": "ignore",
  ".gitignore": "ignore",
  ".ignore": "ignore",
  ".npmrc": "ini",
  ".editorconfig": "ini",
};

function fromTitle(title) {
  if (!title) return undefined;
  const base = title.split("/").at(-1);
  if (byName[base]) return byName[base];
  if (/^\.env(\.|$)/.test(base)) return "dotenv";
  const extension = base.includes(".")
    ? base.split(".").at(-1).toLowerCase()
    : "";
  return (
    aliases[extension] ?? (grammars.includes(extension) ? extension : "text")
  );
}

const aliases = {
  ts: "typescript",
  mts: "typescript",
  cts: "typescript",
  js: "javascript",
  mjs: "javascript",
  cjs: "javascript",
  jsx: "tsx",
  py: "python",
  rs: "rust",
  yml: "yaml",
  sh: "script",
  shell: "bash",
  env: "dotenv",
  md: "markdown",
  rb: "ruby",
  htm: "html",
  svelte: "html",
  vue: "html",
};

const environment = /^(?:[A-Z_][A-Z0-9_]*=\S*\s+)+/;

const commandWords =
  /^(?:[A-Z_][A-Z0-9_]*=\S*\s+)*(?:rasp|git|npm|npx|pnpm|yarn|bun|cargo|curl|brew|cd|echo|printf|export|cat|mkdir|cp|mv|rm|ls|touch|jq|node|python3?|pip|uv|go|docker|gh|irm|iex|sh|bash|time|hyperfine|env|for|while|if|test|set|source|claude|codex|wc|sort|xargs|find|grep|chmod)(?= \S|$)/;

let highlighter;

export async function loadHighlighter() {
  highlighter ??= await createHighlighter({
    themes: Object.values(themes),
    langs: grammars,
  });
  return highlighter;
}

function escape(text) {
  return text
    .replaceAll("&", "&amp;")
    .replaceAll("<", "&lt;")
    .replaceAll(">", "&gt;")
    .replaceAll('"', "&quot;");
}

function looksLikeJson(text) {
  const trimmed = text.trim();
  if (!/^[[{]/.test(trimmed)) return false;
  try {
    JSON.parse(trimmed);
    return true;
  } catch {
    return /^\{\s*\n\s*"/.test(trimmed);
  }
}

function looksLikeToml(lines) {
  const meaningful = lines.filter(
    (line) => line.trim() && !line.trim().startsWith("#"),
  );
  if (meaningful.length === 0) return false;
  const tomlish = meaningful.filter(
    (line) =>
      /^\s*\[\[?[\w.\-" *]+\]\]?\s*$/.test(line) ||
      /^\s*[\w.\-"]+\s*=\s*\S/.test(line) ||
      /^\s*["\]\}]/.test(line) ||
      /^\s+\S/.test(line),
  );
  return (
    meaningful.some((line) => /^\s*[\w.\-"]+\s*=\s*\S/.test(line)) &&
    tomlish.length === meaningful.length
  );
}

function looksLikeYaml(lines) {
  const meaningful = lines.filter(
    (line) => line.trim() && !line.trim().startsWith("#"),
  );
  if (meaningful.length < 2) return false;
  const pairs = meaningful.filter((line) =>
    /^\s*(- )?[\w.\-"/${}]+:(\s|$)/.test(line),
  );
  return (
    /^\s*(- )?[\w-]+:(\s|$)/.test(meaningful[0]) &&
    pairs.length >= 2 &&
    meaningful.every((line) =>
      /^\s*(- )?[\w.\-"/${}]+:(\s|$)|^\s*- |^\s+\S/.test(line),
    )
  );
}

export function isCommandLine(line) {
  const trimmed = line.trim();
  if (
    !commandWords.test(trimmed) ||
    /^\S+\.(ts|js|py|rs|go|md|json|toml|yaml|yml):?$/.test(trimmed)
  )
    return false;
  const words = trimmed.replace(environment, "").split(" ");
  return words[0] !== "rasp" || raspCommand(words);
}

export function detect(text) {
  const lines = text.split("\n");
  if (lines.some((line) => /^\$ /.test(line))) return "console";
  if (/^#!/.test(text)) return "script";
  if (/^<\?xml/.test(text)) return "xml";
  if (/^<(!doctype|html)/i.test(text)) return "html";
  if (/^(import|export) /m.test(text) && /[;{}]\s*$/m.test(text)) return "tsx";
  if (looksLikeJson(text)) return "json";
  if (looksLikeToml(lines)) return "toml";
  if (looksLikeYaml(lines)) return "yaml";
  const meaningful = lines.filter((line) => line.trim());
  if (
    meaningful.length > 0 &&
    meaningful.every(
      (line, index) =>
        isCommandLine(line) ||
        /\\$/.test(meaningful[index - 1] ?? "") ||
        /^\s*#/.test(line),
    )
  ) {
    return "bash";
  }
  return "output";
}

function span(content, style) {
  if (!content) return "";
  const vars = Object.entries(style ?? {})
    .map(([key, value]) => `${key}:${value}`)
    .join(";");
  return vars
    ? `<span style="${vars}">${escape(content)}</span>`
    : escape(content);
}

function tokenLines(code, lang) {
  const { tokens } = highlighter.codeToTokens(code, {
    lang,
    themes,
    defaultColor: false,
    colorReplacements,
  });
  return tokens.map((line) =>
    line.map((token) => span(token.content, token.htmlStyle)).join(""),
  );
}

function wrapLine(html, kind) {
  return `<span class="line${kind ? ` ${kind}` : ""}">${html}</span>`;
}

const levelClass = {
  error: "o-err",
  warn: "o-warn",
  warning: "o-warn",
  info: "o-info",
  note: "o-info",
  hint: "o-info",
};

function outputLine(raw, state) {
  const text = escape(raw);
  if (state.diff) {
    if (/^@@/.test(raw)) return `<span class="o-info">${text}</span>`;
    if (/^\+(?!\+\+)/.test(raw)) return `<span class="o-add">${text}</span>`;
    if (/^-(?!--)/.test(raw)) return `<span class="o-del">${text}</span>`;
    if (/^(\+\+\+|---) /.test(raw))
      return `<span class="o-strong">${text}</span>`;
  }
  const diagnostic = raw.match(
    /^(\s*)(\d+:\d+)(\s+)(error|warn|warning|info|note|hint)(\s+)(.*?)(\s{2,})([a-z][\w./-]*)$/,
  );
  if (diagnostic) {
    const [, lead, position, gap1, level, gap2, message, gap3, rule] =
      diagnostic;
    state.level = levelClass[level];
    return `${lead}<span class="o-dim">${position}</span>${gap1}<span class="${levelClass[level]}">${level}</span>${gap2}${escape(message)}${gap3}<span class="o-dim">${escape(rule)}</span>`;
  }
  const loose = raw.match(
    /^(\s*)(\d+:\d+)(\s+)(error|warn|warning|info|note|hint)\b(.*)$/,
  );
  if (loose) {
    const [, lead, position, gap, level, rest] = loose;
    state.level = levelClass[level];
    return `${lead}<span class="o-dim">${position}</span>${gap}<span class="${levelClass[level]}">${level}</span>${escape(rest)}`;
  }
  const compact = raw.match(
    /^(\S+?:\d+(?::\d+)?:?)(\s+)(error|warning|warn|info|note|hint)(\s*)(\[[^\]]+\])?(.*)$/,
  );
  if (compact) {
    const [, location, gap, level, gap2, rule = "", rest] = compact;
    return `<span class="o-strong">${escape(location)}</span>${gap}<span class="${levelClass[level]}">${level}</span>${gap2}<span class="o-dim">${escape(rule)}</span>${escape(rest)}`;
  }
  const labelled = raw.match(
    /^(\s*)(error|warning|warn|note|hint)(\[[^\]]+\])?(:)(.*)$/,
  );
  if (labelled) {
    const [, lead, level, code = "", colon, rest] = labelled;
    return `${lead}<span class="${levelClass[level]}">${level}${escape(code)}</span>${colon}${escape(rest)}`;
  }
  const gutter = raw.match(/^(\s*)(│|\|)(.*)$/);
  if (gutter) {
    const [, lead, bar, rest] = gutter;
    const caret = rest.match(/^(\s*)(\^+)(.*)$/);
    if (caret)
      return `${lead}<span class="o-dim">${bar}</span>${caret[1]}<span class="${state.level ?? "o-warn"}">${caret[2]}</span>${escape(caret[3])}`;
    return `${lead}<span class="o-dim">${bar}</span>${escape(rest)}`;
  }
  if (/^\s*(✓|ok\b|PASS\b|passed\b)/.test(raw))
    return `<span class="o-ok">${text}</span>`;
  if (/^\s*(✗|×|FAIL\b|failed\b)/.test(raw))
    return `<span class="o-err">${text}</span>`;
  if (/^\s*! /.test(raw)) return `<span class="o-warn">${text}</span>`;
  if (
    /^(Checked|Formatted|Linted|Ran|Scanned|Found|Done|Finished) .* in [\d.]+\s?(ms|µs|s)\b/.test(
      raw,
    )
  )
    return `<span class="o-dim">${text}</span>`;
  if (/^[A-Z][\w ]*:$/.test(raw))
    return `<span class="o-strong">${text}</span>`;
  const flag = raw.match(
    /^(\s+)((?:-\w, )?--?[\w-]+(?:[ =]<[^>]+>|\s\[[^\]]+\])*)(.*)$/,
  );
  if (flag)
    return `${flag[1]}<span class="o-flag">${escape(flag[2])}</span>${escape(flag[3])}`;
  if (/^[\w@.\-/]+\.\w+$/.test(raw) || /^[\w@.\-]+\/[\w@.\-/]+$/.test(raw))
    return `<span class="o-strong">${text}</span>`;
  return text;
}

function outputLines(code) {
  const lines = code.split("\n");
  const state = { diff: lines.some((line) => /^@@ /.test(line)) };
  return lines.map((line) => outputLine(line, state));
}

function sessionLines(code) {
  const lines = code.split("\n");
  const rendered = [];
  const state = { diff: lines.some((line) => /^@@ /.test(line)) };
  for (let index = 0; index < lines.length; index += 1) {
    const line = lines[index];
    if (!line.startsWith("$ ")) {
      rendered.push(wrapLine(outputLine(line, state), "out"));
      continue;
    }
    const command = [line.slice(2)];
    while (/\\$/.test(command.at(-1)) && index + 1 < lines.length) {
      index += 1;
      command.push(lines[index]);
    }
    tokenLines(command.join("\n"), "bash").forEach((html, position) => {
      rendered.push(
        wrapLine(
          `${position === 0 ? '<span class="prompt" aria-hidden="true">$ </span>' : ""}${html}`,
          "cmd",
        ),
      );
    });
  }
  return rendered;
}

function commandsOf(code) {
  const lines = code.split("\n");
  const commands = [];
  for (let index = 0; index < lines.length; index += 1) {
    if (!lines[index].startsWith("$ ")) continue;
    const command = [lines[index].slice(2)];
    while (/\\$/.test(command.at(-1)) && index + 1 < lines.length) {
      index += 1;
      command.push(lines[index]);
    }
    commands.push(command.join("\n"));
  }
  return commands.join("\n");
}

function strictCommand(line) {
  const words = line.trim().split(/\s+/);
  if (/:\s/.test(line) || /:$/.test(line)) return false;
  if (words[0] === "rasp")
    return subcommands.has(words[1] ?? "")
      ? raspCommand(words)
      : words.length === 1 || words[1].startsWith("-");
  return /^(ls|cat|git|npm|npx|cargo|jq|echo) \S/.test(line.trim());
}

function promptify(text) {
  const lines = text.split("\n");
  let count = 0;
  while (count < lines.length && strictCommand(lines[count])) count += 1;
  if (
    count === 0 ||
    count === lines.length ||
    lines.slice(count).every((line) => !line.trim())
  )
    return undefined;
  return [
    ...lines.slice(0, count).map((line) => `$ ${line}`),
    ...lines.slice(count),
  ].join("\n");
}

export function render(code, requested, title) {
  let text = code.replace(/\n+$/, "");
  if (!requested && !title) {
    const prompted = detect(text) === "output" ? promptify(text) : undefined;
    if (prompted) {
      text = prompted;
      requested = "console";
    }
  }
  const lang =
    aliases[requested] ?? requested ?? fromTitle(title) ?? detect(text);
  if (
    !title &&
    lang === "toml" &&
    !/^\s*\[(mcp_servers|package|tool|sqruff|dependencies|workspace|project)\b/m.test(
      text,
    )
  ) {
    title = "rasp.toml";
  }
  let lines;
  let copy = text;
  if (lang === "console") {
    lines = sessionLines(text);
    copy = commandsOf(text);
  } else if (lang === "bash") {
    const source = text.split("\n");
    lines = tokenLines(text, "bash").map((html, index) => {
      const starts =
        source[index].trim() &&
        !/^\s*#/.test(source[index]) &&
        !/\\$/.test(source[index - 1] ?? "") &&
        !/^\s/.test(source[index]);
      return wrapLine(
        `${starts ? '<span class="prompt" aria-hidden="true">$ </span>' : ""}${html}`,
        "cmd",
      );
    });
  } else if (lang === "script") {
    lines = tokenLines(text, "bash").map((html) => wrapLine(html));
  } else if (grammars.includes(lang)) {
    lines = tokenLines(text, lang).map((html) => wrapLine(html));
  } else if (lang === "ignore") {
    lines = text
      .split("\n")
      .map((line) =>
        wrapLine(
          /^\s*#/.test(line)
            ? `<span class="o-dim">${escape(line)}</span>`
            : /^!/.test(line)
              ? `<span class="o-ok">${escape(line)}</span>`
              : escape(line),
        ),
      );
  } else if (lang === "text") {
    lines = text.split("\n").map((line) => wrapLine(escape(line)));
  } else {
    lines = outputLines(text).map((html) => wrapLine(html));
  }
  const label = labels[lang] ?? lang;
  const kind =
    lang === "console" || lang === "bash"
      ? "term"
      : lang === "output"
        ? "plain"
        : "source";
  const head = title
    ? `<div class="code-head"><span class="code-title">${escape(title)}</span><span class="code-lang" data-pagefind-ignore>${escape(label)}</span></div>`
    : "";
  const source =
    kind === "term" ? `data-copy="${escape(copy)}"` : "data-copy-pre";
  const button = `<button type="button" class="copy" data-pagefind-ignore ${source} aria-label="Copy ${title ? escape(title) : "code"} to clipboard">Copy</button>`;
  const pre = `<pre tabindex="0" class="${kind}"><code>${lines.join("")}</code></pre>`;
  const corner = title
    ? ""
    : `<span class="code-label" aria-hidden="true" data-pagefind-ignore>${escape(label)}</span>`;
  const firstLine = text.split("\n")[0].length + (lang === "bash" ? 2 : 0);
  const classes = ["code-block"];
  if (title) classes.push("titled");
  else if (reachesCorner(firstLine)) classes.push("reach");
  return `<figure class="${classes.join(" ")}" data-kind="${kind}">${head}${pre}${corner}${button}</figure>`;
}

const narrowestDesktopBlock = 608;
const blockPadding = 18;
const monoAdvance = 7.85;
const cornerWidth = 64;

function reachesCorner(characters) {
  return (
    blockPadding + characters * monoAdvance >
    narrowestDesktopBlock - cornerWidth
  );
}
