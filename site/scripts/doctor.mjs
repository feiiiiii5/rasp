import { execFileSync } from "node:child_process";
import {
  copyFileSync,
  mkdirSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { parseArgs } from "node:util";
import { findBinary } from "./binary.mjs";
import {
  buildIndex,
  changedReleases,
  openEnvelope,
  readPacks,
  signEnvelope,
  trustedKeys,
  unsignedEnvelope,
} from "./doctor-packs.mjs";

const say = (line) => process.stdout.write(`doctor: ${line}\n`);

const repo = fileURLToPath(new URL("../..", import.meta.url));
const packsDir = resolve(repo, "data/doctor/packs");
const keysDir = resolve(repo, "data/doctor/keys");
const schema = resolve(repo, "schema/doctor-pack-v1.json");
const auditUrls = resolve(repo, "schema/audit-urls-v1.json");
const publicDir = fileURLToPath(new URL("../public", import.meta.url));

function publish() {
  const packs = readPacks(packsDir);
  if (packs.length) {
    execFileSync(
      findBinary(),
      [
        "schema",
        "validate",
        "--schema",
        schema,
        "--offline",
        "--quiet",
        ...packs.map((pack) => pack.source),
      ],
      { stdio: ["ignore", "inherit", "inherit"] },
    );
  }
  const out = join(publicDir, "doctor/v1");
  rmSync(out, { recursive: true, force: true });
  for (const pack of packs) {
    const file = join(out, pack.path);
    mkdirSync(dirname(file), { recursive: true });
    writeFileSync(file, pack.body);
  }
  mkdirSync(out, { recursive: true });
  writeFileSync(join(out, "index.json"), unsignedEnvelope(buildIndex(packs)));
  mkdirSync(join(publicDir, "schemas"), { recursive: true });
  copyFileSync(schema, join(publicDir, "schemas/doctor-pack-v1.json"));
  copyFileSync(auditUrls, join(publicDir, "schemas/audit-urls-v1.json"));
  say(`published ${packs.length} pack versions`);
}

async function fetchPublished(url) {
  for (let attempt = 1; ; attempt++) {
    try {
      const response = await fetch(url, { signal: AbortSignal.timeout(20000) });
      if (response.status === 404) return undefined;
      if (!response.ok) throw new Error(`${url} answered ${response.status}`);
      return await response.json();
    } catch (error) {
      if (attempt === 4) throw error;
      await new Promise((done) => setTimeout(done, attempt * 5000));
    }
  }
}

async function checkPublished(directory, url) {
  const built = JSON.parse(
    JSON.parse(readFileSync(join(directory, "index.json"), "utf8")).index,
  );
  const envelope = await fetchPublished(url);
  if (!envelope) {
    say(`nothing published at ${url} yet`);
    return;
  }
  const problems = changedReleases(
    openEnvelope(envelope, trustedKeys(keysDir)),
    built,
  );
  if (problems.length) {
    for (const problem of problems) console.error(`doctor: ${problem}`);
    process.exit(1);
  }
  say(`every version published at ${url} is unchanged in this build`);
}

function signDirectory(directory, keyFile, allowTestKey) {
  const index = join(directory, "index.json");
  const envelope = signEnvelope(
    readFileSync(index, "utf8"),
    readFileSync(keyFile),
    trustedKeys(keysDir),
    { allowTestKey, ref: process.env.GITHUB_REF },
  );
  writeFileSync(index, envelope);
  say(`signed ${index} with key ${JSON.parse(envelope).keyId}`);
}

const { positionals, values } = parseArgs({
  allowPositionals: true,
  options: {
    "key-file": { type: "string" },
    "allow-test-key": { type: "boolean", default: false },
  },
});
const [command, ...rest] = positionals;

if (command === "publish") {
  publish();
} else if (command === "check-published" && rest.length === 2) {
  await checkPublished(resolve(rest[0]), rest[1]);
} else if (command === "sign" && rest.length === 1 && values["key-file"]) {
  signDirectory(resolve(rest[0]), values["key-file"], values["allow-test-key"]);
} else {
  console.error(
    "usage: doctor.mjs publish | check-published <dir> <url> | sign <dir> --key-file <pem> [--allow-test-key]",
  );
  process.exit(2);
}
