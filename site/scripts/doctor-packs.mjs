import {
  createHash,
  createPrivateKey,
  createPublicKey,
  sign,
  verify,
} from "node:crypto";
import { existsSync, readdirSync, readFileSync } from "node:fs";
import { basename, join, relative, sep } from "node:path";

const semver = /^(\d+)\.(\d+)\.(\d+)$/;
const packName = /^[a-z0-9-]+\/[a-z0-9-]+$/;
const day = 24 * 60 * 60 * 1000;

export const lifetimeDays = 30;

function packFiles(directory) {
  if (!existsSync(directory)) return [];
  return readdirSync(directory, { withFileTypes: true }).flatMap((entry) => {
    const path = join(directory, entry.name);
    if (entry.isDirectory()) return packFiles(path);
    return entry.name.endsWith(".json") ? [path] : [];
  });
}

export function compareVersions(left, right) {
  const a = left.match(semver).slice(1).map(Number);
  const b = right.match(semver).slice(1).map(Number);
  return a[0] - b[0] || a[1] - b[1] || a[2] - b[2];
}

function stamp(time) {
  return new Date(time).toISOString().replace(/\.\d{3}Z$/, "Z");
}

export function readPacks(directory) {
  const problems = [];
  const packs = packFiles(directory).map((file) => {
    const where = relative(directory, file).split(sep).join("/");
    const parts = where.split("/");
    let pack;
    try {
      pack = JSON.parse(readFileSync(file, "utf8"));
    } catch (error) {
      problems.push(`${where}: not valid JSON: ${error.message}`);
      return undefined;
    }
    const expected = `${pack.name}/${pack.version}.json`;
    if (parts.length !== 3 || where !== expected) {
      problems.push(
        `${where}: a pack named ${pack.name} at version ${pack.version} belongs at ${expected}`,
      );
    }
    if (!packName.test(String(pack.name)))
      problems.push(`${where}: name must look like scope/name`);
    if (!semver.test(String(pack.version)))
      problems.push(`${where}: version must be major.minor.patch`);
    if (!semver.test(String(pack.minRasp)))
      problems.push(`${where}: minRasp must be major.minor.patch`);
    const body = `${JSON.stringify(pack)}\n`;
    return {
      name: pack.name,
      version: pack.version,
      minRasp: pack.minRasp,
      path: `packs/${pack.name}/${pack.version}.json`,
      source: file,
      body,
    };
  });
  if (problems.length) throw new Error(problems.join("\n"));
  return packs.filter(Boolean);
}

export function buildIndex(packs, now = Date.now()) {
  const grouped = {};
  for (const pack of [...packs].sort(
    (a, b) =>
      a.name.localeCompare(b.name) || compareVersions(b.version, a.version),
  )) {
    grouped[pack.name] ??= [];
    grouped[pack.name].push({
      version: pack.version,
      minRasp: pack.minRasp,
      sha256: createHash("sha256").update(pack.body).digest("hex"),
      size: Buffer.byteLength(pack.body),
      path: pack.path,
    });
  }
  return {
    schemaVersion: 1,
    serial: Math.floor(now / 1000),
    issued: stamp(now),
    expires: stamp(now + lifetimeDays * day),
    packs: grouped,
  };
}

export function changedReleases(published, built) {
  const problems = [];
  for (const [name, releases] of Object.entries(published.packs ?? {})) {
    for (const release of releases) {
      const match = (built.packs[name] ?? []).find(
        (entry) => entry.version === release.version,
      );
      if (!match) {
        problems.push(
          `${name} ${release.version} is published but missing from this build; published versions can never be removed`,
        );
      } else if (
        match.sha256 !== release.sha256 ||
        match.size !== release.size
      ) {
        problems.push(
          `${name} ${release.version} changed after it was published (sha256 ${release.sha256} became ${match.sha256}); publish a new version instead`,
        );
      }
    }
  }
  if (built.serial <= (published.serial ?? 0)) {
    problems.push(
      `serial ${built.serial} is not above the published serial ${published.serial}`,
    );
  }
  return problems;
}

function spki(key) {
  const publicKey = key.type === "public" ? key : createPublicKey(key);
  return publicKey.export({ type: "spki", format: "der" });
}

export function trustedKeys(directory) {
  if (!existsSync(directory)) return [];
  return readdirSync(directory)
    .filter((name) => name.endsWith(".pem"))
    .sort()
    .map((name) => ({
      id: basename(name, ".pem"),
      key: createPublicKey(readFileSync(join(directory, name))),
    }));
}

export function unsignedEnvelope(index) {
  return `${JSON.stringify({ index: JSON.stringify(index) }, null, 2)}\n`;
}

export function signEnvelope(
  text,
  privatePem,
  keys,
  { allowTestKey = false, ref } = {},
) {
  const { index } = JSON.parse(text);
  if (typeof index !== "string") {
    throw new Error("the envelope has no index string to sign");
  }
  const privateKey = createPrivateKey(privatePem);
  if (privateKey.asymmetricKeyType !== "ed25519") {
    throw new Error(
      `the signing key is ${privateKey.asymmetricKeyType}, not ed25519`,
    );
  }
  const derived = spki(privateKey);
  const trusted = keys.find((entry) => spki(entry.key).equals(derived));
  if (!trusted && !allowTestKey) {
    throw new Error(
      "the signing key matches none of the public keys in data/doctor/keys",
    );
  }
  if (trusted && ref !== "refs/heads/main") {
    throw new Error(
      `the real signing key ${trusted.id} signs only on refs/heads/main, not ${ref ?? "an unknown ref"}`,
    );
  }
  const envelope = {
    keyId: trusted ? trusted.id : "test",
    algorithm: "ed25519",
    signature: sign(null, Buffer.from(index, "utf8"), privateKey).toString(
      "base64",
    ),
    index,
  };
  const check = trusted ? trusted.key : createPublicKey(privateKey);
  if (!verifyEnvelope(envelope, [{ id: envelope.keyId, key: check }])) {
    throw new Error("the signature does not verify");
  }
  return `${JSON.stringify(envelope, null, 2)}\n`;
}

export function verifyEnvelope(envelope, keys) {
  const entry = keys.find((candidate) => candidate.id === envelope.keyId);
  if (
    !entry ||
    envelope.algorithm !== "ed25519" ||
    typeof envelope.index !== "string" ||
    typeof envelope.signature !== "string"
  ) {
    return false;
  }
  return verify(
    null,
    Buffer.from(envelope.index, "utf8"),
    entry.key,
    Buffer.from(envelope.signature, "base64"),
  );
}

export function openEnvelope(envelope, keys) {
  if (!verifyEnvelope(envelope, keys)) {
    throw new Error(
      `the index signature does not verify against data/doctor/keys (key ${envelope.keyId ?? "missing"})`,
    );
  }
  return JSON.parse(envelope.index);
}
