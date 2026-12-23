import { spawn, spawnSync } from "node:child_process";
import {
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  rmSync,
} from "node:fs";
import { createRequire } from "node:module";
import { dirname, join } from "node:path";
import { createInterface } from "node:readline";
import { pathToFileURL } from "node:url";

const [home, chromePath, scratch] = process.argv.slice(1);
let chrome;
let stopping = false;
const CLEANUP_MS = 10000;

const endChrome = () => {
  if (chrome?.exitCode !== null || chrome.signalCode !== null) return;
  if (process.platform === "win32") {
    const system = join(process.env.SystemRoot ?? "C:\\Windows", "System32");
    spawnSync(
      join(system, "taskkill.exe"),
      ["/PID", String(chrome.pid), "/T", "/F"],
      { stdio: "ignore" },
    );
  }
  chrome.kill("SIGKILL");
};
const clear = () => {
  try {
    rmSync(scratch, { recursive: true, force: true });
  } catch {}
};
const pause = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

const endGroup = () => {
  try {
    process.kill(-process.pid, "SIGKILL");
  } catch {}
};

const stop = async () => {
  if (stopping) return;
  stopping = true;
  endChrome();
  const end = Date.now() + CLEANUP_MS;
  for (let gone = 0; gone < 5 && Date.now() < end; gone++) {
    if (existsSync(scratch)) gone = 0;
    clear();
    await pause(50);
  }
  if (process.platform !== "win32") endGroup();
  process.exit(0);
};

for (const signal of ["SIGINT", "SIGBREAK"]) process.on(signal, () => {});
process.on("SIGTERM", stop);
process.on("exit", () => {
  endChrome();
  clear();
});
mkdirSync(scratch, { mode: 0o700 });

const load = async (from, name) => {
  const require = createRequire(from);
  return [
    await import(pathToFileURL(require.resolve(name))),
    require.resolve(name),
  ];
};
const [lighthouse, entry] = await load(
  join(home, "package.json"),
  "lighthouse",
);
const [puppeteer] = await load(entry, "puppeteer-core");
const [{ Launcher }] = await load(entry, "chrome-launcher");

const PICTURES = [
  "full-page-screenshot",
  "final-screenshot",
  "screenshot-thumbnails",
];
const UNUSED = [
  "i18n",
  "timing",
  "configSettings",
  "stackPacks",
  "categoryGroups",
  "entities",
];
const STARTUP_MS = 30000;

process.stdout.on("error", () => {});
const say = (message) =>
  new Promise((resolve) =>
    process.stdout.write(`${JSON.stringify(message)}\n`, resolve),
  );

const startChrome = async () => {
  if (stopping) throw new Error("the audit was stopped");
  const profile = mkdtempSync(join(scratch, "chrome-"));
  chrome = spawn(
    chromePath,
    [
      ...Launcher.defaultFlags(),
      "--headless=new",
      "--no-sandbox",
      "--disable-dev-shm-usage",
      "--disable-gpu",
      "--remote-debugging-port=0",
      `--user-data-dir=${profile}`,
      "about:blank",
    ],
    {
      env: { ...process.env, BREAKPAD_DUMP_LOCATION: scratch },
      stdio: ["ignore", "ignore", "pipe"],
    },
  );
  let said = "";
  chrome.stderr.on("data", (part) => {
    said = (said + part).slice(-4000);
  });
  const gone = new Promise((_, reject) => {
    chrome.once("error", (error) =>
      reject(new Error(`cannot start Chrome: ${error.message}`)),
    );
    chrome.once("exit", (code) =>
      reject(new Error(`Chrome ended with ${code}: ${said.trim()}`)),
    );
  });
  gone.catch(() => {});
  const address = async () => {
    for (const end = Date.now() + STARTUP_MS; Date.now() < end;) {
      try {
        const [port, path] = readFileSync(
          join(profile, "DevToolsActivePort"),
          "utf8",
        ).split("\n");
        if (path) return `ws://127.0.0.1:${port}${path.trim()}`;
      } catch {}
      await pause(20);
    }
    throw new Error(`Chrome did not start: ${said.trim()}`);
  };
  const browserWSEndpoint = await Promise.race([address(), gone]);
  return puppeteer.default.connect({
    browserWSEndpoint,
    defaultViewport: null,
  });
};

const originOf = (url) => {
  try {
    return new URL(url).origin;
  } catch {
    return "";
  }
};

const { Fetcher } = await import(
  pathToFileURL(join(dirname(entry), "gather/fetcher.js"))
);
const fetchInChrome = Fetcher.prototype.fetchResource;

const fetchWithHeaders = (origins, headers) => {
  Fetcher.prototype.fetchResource = async function (url, options) {
    if (headers && origins.includes(originOf(url))) {
      try {
        const signal = AbortSignal.timeout(options?.timeout ?? 2000);
        const response = await fetch(url, {
          headers,
          redirect: "manual",
          signal,
        });
        if (response.status < 300 || response.status >= 400) {
          return {
            content: await response.text(),
            status: response.status,
            headers: Object.fromEntries(response.headers),
          };
        }
      } catch {}
    }
    return fetchInChrome.call(this, url, options);
  };
};

const sendHeadersOnlyTo = async (browser, origins, headers) => {
  const session = await browser.target().createCDPSession();
  const own = new Set(Object.keys(headers).map((name) => name.toLowerCase()));
  session.on("Fetch.requestPaused", ({ requestId, request }) => {
    const answer = { requestId };
    if (origins.includes(originOf(request.url))) {
      answer.headers = [
        ...Object.entries(request.headers).filter(
          ([name]) => !own.has(name.toLowerCase()),
        ),
        ...Object.entries(headers),
      ].map(([name, value]) => ({ name, value }));
    }
    session.send("Fetch.continueRequest", answer).catch(() => {});
  });
  await session.send("Fetch.enable", {
    patterns: origins.map((origin) => ({ urlPattern: `${origin}/*` })),
  });
  return session;
};

const audit = async (browser, { url, desktop, headers, origins }) => {
  const context = await browser.createBrowserContext();
  fetchWithHeaders(origins, headers);
  const guard = headers && (await sendHeadersOnlyTo(browser, origins, headers));
  try {
    const page = await context.newPage();
    let last = "";
    page.on("framenavigated", (frame) => {
      const shown = frame.url();
      if (frame !== page.mainFrame() || shown.startsWith("chrome://")) return;
      if (last || /^https?:/.test(shown)) last = shown;
    });
    let loaded;
    let measured = false;
    const documents = await page.createCDPSession();
    documents.on("Page.frameNavigated", ({ frame }) => {
      if (frame.parentId) return;
      measured ||= loaded !== undefined && frame.url.startsWith("chrome://");
      if (!measured && /^https?:/.test(frame.url)) loaded = frame.url;
    });
    await documents.send("Page.enable");
    const { lhr } = await lighthouse.default(
      url,
      {
        logLevel: "silent",
        onlyCategories: [
          "performance",
          "accessibility",
          "best-practices",
          "seo",
        ],
        skipAudits: PICTURES,
        disableFullPageScreenshot: true,
      },
      desktop ? lighthouse.desktopConfig : undefined,
      page,
    );
    if (last) lhr.finalDisplayedUrl = last;
    if (loaded) lhr.loadedUrl = loaded;
    for (const name of UNUSED) delete lhr[name];
    return { report: lhr };
  } finally {
    await context.close().catch(() => {});
    await guard?.detach().catch(() => {});
  }
};

let browser;
const lines = createInterface({ input: process.stdin });
let last = Promise.resolve();
lines.on("line", (line) => {
  last = last.then(async () => {
    try {
      browser ??= await startChrome();
      await say(await audit(browser, JSON.parse(line)));
    } catch (error) {
      await say({
        error: String(error?.friendlyMessage ?? error?.message ?? error),
      });
    }
  });
});
lines.on("close", stop);
