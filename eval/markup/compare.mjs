import { mkdirSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import { dirname, extname, join } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import {
  Worker,
  isMainThread,
  parentPort,
  workerData,
} from "node:worker_threads";

const WORKERS = 4;
const LIMIT = 60_000;
const [step, before, after, report] = isMainThread
  ? process.argv.slice(2)
  : workerData;

async function inWorkers(names) {
  const results = [];
  const waiting = [...names];
  await Promise.all(
    Array.from(
      { length: WORKERS },
      () =>
        new Promise((finished) => {
          let worker;
          let timer;
          let name;
          const next = () => {
            clearTimeout(timer);
            name = waiting.pop();
            if (name === undefined) return worker.terminate().then(finished);
            timer = setTimeout(() => fail("no result within a minute"), LIMIT);
            worker.postMessage(name);
          };
          const fail = (reason) => {
            clearTimeout(timer);
            results.push({ name, status: "not judged", reason });
            worker.removeAllListeners();
            worker.terminate();
            start();
          };
          const start = () => {
            worker = new Worker(fileURLToPath(import.meta.url), {
              workerData: [step, before, after],
            });
            worker.on("message", (result) => {
              if (result !== "ready") results.push(result);
              next();
            });
            worker.on("error", (error) => fail(error.message));
          };
          start();
        }),
    ),
  );
  return results;
}

async function prettierStep() {
  const prettier = await import("prettier");
  const plugins = ["prettier-plugin-svelte", "prettier-plugin-astro"].map(
    (name) => fileURLToPath(import.meta.resolve(name)),
  );
  return async (name) => {
    const filepath = join(before, name);
    try {
      const text = await prettier.format(readFileSync(filepath, "utf8"), {
        filepath,
        plugins,
      });
      mkdirSync(dirname(join(after, name)), { recursive: true });
      writeFileSync(join(after, name), text);
      return { status: "formatted" };
    } catch (error) {
      return {
        status: "refused",
        reason: String(error.message).split("\n")[0],
      };
    }
  };
}

function firstDifference(left, right) {
  let at = 0;
  while (left[at] === right[at]) at += 1;
  const near = (text) => text.slice(Math.max(0, at - 60), at + 80);
  return `${near(left)}  =>  ${near(right)}`;
}

const oneSpace = (text) => text.replace(/(?:\\[ntr]|\s)+/g, " ");
const noSpace = (text) => text.replace(/\\[ntr]|\s/g, "");
const spelling = (text) =>
  noSpace(text)
    .replace(/#[\da-f]{3,8}\b/gi, (color) => color.toLowerCase())
    .replace(/(^|[^\d.])0+(?=\.\d)/g, "$1")
    .replace(/(\.\d*?)0+(?!\d)/g, "$1")
    .replace(/[\\"'`();,]/g, "");

function judge(left, right) {
  if (left === right) return { status: "same" };
  const reason = firstDifference(left, right);
  const steps = {
    "other line breaks": oneSpace,
    "other white space": noSpace,
    "other quotes, parentheses, semicolons or spelling of numbers": spelling,
  };
  for (const [status, simplified] of Object.entries(steps)) {
    if (simplified(left) === simplified(right)) return { status, reason };
  }
  const [simpleLeft, simpleRight] = [spelling(left), spelling(right)];
  return {
    status: "differs",
    reason: firstDifference(simpleLeft, simpleRight),
  };
}

async function compileStep() {
  const [sass, less, vue, ts, svelte5, svelte4, astro, { minify }, { parse }] =
    await Promise.all([
      import("sass"),
      import("less").then((module) => module.default),
      import("@vue/compiler-sfc"),
      import("typescript").then((module) => module.default),
      import("svelte/compiler"),
      import("svelte4/compiler"),
      import("@astrojs/compiler"),
      import("terser"),
      import("parse5"),
    ]);

  const script = async (code) => {
    const { outputText } = ts.transpileModule(code, {
      fileName: "a.ts",
      compilerOptions: { target: 99, module: 99, verbatimModuleSyntax: true },
    });
    const options = {
      compress: false,
      mangle: false,
      module: true,
      format: { comments: false },
    };
    try {
      return (await minify(outputText, options)).code;
    } catch {
      return outputText;
    }
  };
  const minifiedCss = (css) => {
    const { css: result } = sass.compileString(css, {
      syntax: "css",
      style: "compressed",
    });
    return result.replace(/#[\da-f]{3,8}\b/gi, (color) => color.toLowerCase());
  };

  const packageFolders = readdirSync(join(before, "styles"));
  const inPackage = (root, address) => {
    const parts = address.replace(/^~/, "").split("/");
    const name = parts
      .splice(0, address.replace(/^~/, "").startsWith("@") ? 2 : 1)
      .join("+");
    const folder = packageFolders.find((entry) => entry.startsWith(`${name}@`));
    return (
      folder &&
      pathToFileURL(
        join(root, "styles", folder, parts.join("/") || "index.scss"),
      )
    );
  };
  const searched = (root, name) => {
    const folder = join(root, ...name.split("/").slice(0, 2));
    return [
      dirname(join(root, name)),
      folder,
      join(folder, "scss"),
      join(folder, "src"),
    ];
  };
  const scss = (root, name) => {
    const { css } = sass.compile(join(root, name), {
      style: "compressed",
      loadPaths: searched(root, name),
      importers: [
        { findFileUrl: (address) => inPackage(root, address) ?? null },
      ],
      logger: sass.Logger.silent,
    });
    return [css];
  };
  const lessFile = async (root, name) => {
    const filename = join(root, name);
    const options = {
      filename,
      paths: searched(root, name),
      javascriptEnabled: true,
      math: 0,
    };
    return [
      minifiedCss(
        (await less.render(readFileSync(filename, "utf8"), options)).css,
      ),
    ];
  };

  const svelte = async (text) => {
    const shared = { filename: "Page.svelte", cssHash: () => "hash" };
    const plain = text.replace(/<style[^>]*\blang=[\s\S]*?<\/style\s*>/g, "");
    const compiled = async (compile, targets, more) => {
      const results = targets.map((generate) =>
        compile(plain, { ...shared, ...more, generate }),
      );
      const scripts = await Promise.all(
        results.map((result) => script(result.js.code)),
      );
      const css = results[0].css?.code;
      return [...scripts, css ? minifiedCss(css) : ""];
    };
    try {
      return await compiled(svelte5.compile, ["client", "server"], {
        warningFilter: () => false,
      });
    } catch (error) {
      try {
        return await compiled(svelte4.compile, ["dom", "ssr"], { onwarn() {} });
      } catch {
        throw error;
      }
    }
  };
  const vuePage = async (text) => {
    const { descriptor, errors } = vue.parse(text, {
      filename: "Page.vue",
      sourceMap: false,
    });
    if (errors.length) throw errors[0];
    const { template, script: main, scriptSetup } = descriptor;
    const isTyped = /ts/.test(main?.lang ?? scriptSetup?.lang ?? "");
    const compilerOptions = {
      expressionPlugins: isTyped ? ["typescript"] : [],
    };
    const templates = [false, true].map((ssr) => {
      if (!template || (template.lang ?? "html") !== "html")
        return template?.content.trim() ?? "";
      const options = {
        source: template.content,
        filename: "Page.vue",
        id: "page",
        ssr,
      };
      const result = vue.compileTemplate({
        ...options,
        ssrCssVars: [],
        compilerOptions,
      });
      if (result.errors.length) throw result.errors[0];
      return result.code;
    });
    const parts = [
      ...templates,
      main?.content ?? "",
      scriptSetup?.content ?? "",
    ];
    return Promise.all(parts.map(script));
  };
  const astroPage = async (text) => {
    const { code, diagnostics } = await astro.transform(
      text.replace(/<style[\s\S]*?<\/style\s*>/g, ""),
      {
        filename: "/Page.astro",
        internalURL: "astro",
      },
    );
    const wrong = diagnostics.find((entry) => entry.severity === 1);
    if (wrong) throw new Error(wrong.text);
    return [await script(code)];
  };
  const inline = new Set(
    (
      "a abbr b bdi bdo big button cite code data del dfn em font i img input ins kbd label mark " +
      "meter nobr object output picture progress q s samp select small span strong sub sup " +
      "svg text textarea time tspan tt u var"
    ).split(" "),
  );
  const besideBlocks = /\s*(\0<[^\0]*>\0)\s*/g;
  const htmlPage = (text) => {
    const words = [];
    const tag = (name, written) =>
      inline.has(name) ? written : `\0${written}\0`;
    const walk = (node, isKept) => {
      const name = node.tagName;
      if (node.nodeName === "#text") {
        words.push(isKept ? node.value : node.value.replace(/\s+/g, " "));
      } else if (node.nodeName === "#comment") {
        words.push(`<!--${node.data.trim().replace(/\s+/g, " ")}-->`);
      } else if (name) {
        const attributes = node.attrs.map(
          ({ name, value }) => `${name}=${value.trim()}`,
        );
        words.push(tag(name, `<${name} ${attributes.join(" ")}>`));
      }
      if (name === "script" || name === "style") {
        words.push(...node.childNodes.map((child) => child.value));
        return;
      }
      const isPre = isKept || name === "pre" || name === "textarea";
      for (const child of (node.content ?? node).childNodes ?? [])
        walk(child, isPre);
      if (name) words.push(tag(name, `</${name}>`));
    };
    walk(parse(text), false);
    return [words.join("").replace(besideBlocks, "$1").replaceAll("\0", "")];
  };

  const read = (compile) => (root, name) =>
    compile(readFileSync(join(root, name), "utf8"));
  const compilers = {
    ".svelte": read(svelte),
    ".vue": read(vuePage),
    ".astro": read(astroPage),
    ".html": read(htmlPage),
    ".htm": read(htmlPage),
    ".css": read((text) => [minifiedCss(text)]),
    ".scss": scss,
    ".less": lessFile,
  };
  return async (name) => {
    const compile = compilers[extname(name).toLowerCase()];
    let left;
    try {
      left = await compile(before, name);
    } catch (error) {
      const reason = String(error.message).split("\n")[0];
      return { status: "does not compile before formatting", reason };
    }
    try {
      return judge(left.join("\n"), (await compile(after, name)).join("\n"));
    } catch (error) {
      return {
        status: "NO LONGER COMPILES",
        reason: String(error.message).split("\n")[0],
      };
    }
  };
}

if (isMainThread) {
  const names = readdirSync(before, { recursive: true, withFileTypes: true })
    .filter((entry) => entry.isFile())
    .map((entry) =>
      join(entry.parentPath, entry.name).slice(before.length + 1),
    );
  const results = await inWorkers(names.sort());
  const count = {};
  for (const { name, status } of results) {
    const row = (count[extname(name).toLowerCase()] ??= {});
    row[status] = (row[status] ?? 0) + 1;
  }
  process.stdout.write(`${step} ${JSON.stringify(count, null, 1)}\n`);
  const rest = results.filter(
    ({ status }) => status !== "same" && status !== "formatted",
  );
  if (report) writeFileSync(report, JSON.stringify(rest, null, 1));
} else {
  const handle = await (step === "prettier" ? prettierStep() : compileStep());
  parentPort.on("message", async (name) =>
    parentPort.postMessage({ name, ...(await handle(name)) }),
  );
  parentPort.postMessage("ready");
}
