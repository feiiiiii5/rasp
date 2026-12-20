import { afterEach, describe, expect, test } from "bun:test";
import { createHash, generateKeyPairSync } from "node:crypto";
import {
  mkdirSync,
  mkdtempSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import {
  buildIndex,
  changedReleases,
  compareVersions,
  openEnvelope,
  readPacks,
  signEnvelope,
  trustedKeys,
  unsignedEnvelope,
  verifyEnvelope,
} from "../scripts/doctor-packs.mjs";

const scratch = [];

function folder() {
  const path = mkdtempSync(join(tmpdir(), "doctor-test-"));
  scratch.push(path);
  return path;
}

function packsDir(packs) {
  const root = folder();
  for (const [path, pack] of Object.entries(packs)) {
    const file = join(root, path);
    mkdirSync(dirname(file), { recursive: true });
    writeFileSync(
      file,
      typeof pack === "string" ? pack : JSON.stringify(pack, null, 2),
    );
  }
  return root;
}

function pack(name, version, extra = {}) {
  return { schemaVersion: 1, name, version, minRasp: "0.2.0", ...extra };
}

function keyPair() {
  const { privateKey, publicKey } = generateKeyPairSync("ed25519");
  return {
    privatePem: privateKey.export({ type: "pkcs8", format: "pem" }),
    publicPem: publicKey.export({ type: "spki", format: "pem" }),
  };
}

afterEach(() => {
  for (const path of scratch.splice(0))
    rmSync(path, { recursive: true, force: true });
});

const now = Date.UTC(2026, 11, 20, 8, 0, 0);

describe("publishing packs", () => {
  test("indexes every version, newest first, with the hash and size of the published bytes", () => {
    const root = packsDir({
      "example/strict/1.10.0.json": pack("example/strict", "1.10.0"),
      "example/strict/1.9.2.json": pack("example/strict", "1.9.2"),
      "example/next/1.0.0.json": pack("example/next", "1.0.0", {
        minRasp: "0.3.0",
      }),
    });
    const packs = readPacks(root);
    const index = buildIndex(packs, now);
    expect(index).toMatchObject({
      schemaVersion: 1,
      serial: now / 1000,
      issued: "2026-12-20T08:00:00Z",
      expires: "2027-01-19T08:00:00Z",
    });
    expect(Object.keys(index.packs)).toEqual([
      "example/next",
      "example/strict",
    ]);
    expect(index.packs["example/strict"].map((entry) => entry.version)).toEqual(
      ["1.10.0", "1.9.2"],
    );
    const next = index.packs["example/next"][0];
    const body = packs.find((entry) => entry.name === "example/next").body;
    expect(next).toEqual({
      version: "1.0.0",
      minRasp: "0.3.0",
      sha256: createHash("sha256").update(body).digest("hex"),
      size: Buffer.byteLength(body),
      path: "packs/example/next/1.0.0.json",
    });
  });

  test("publishes compact JSON, so reformatting a source never changes a hash", () => {
    const spaced = packsDir({
      "example/a/1.0.0.json": JSON.stringify(
        pack("example/a", "1.0.0"),
        null,
        4,
      ),
    });
    const tight = packsDir({
      "example/a/1.0.0.json": JSON.stringify(pack("example/a", "1.0.0")),
    });
    expect(readPacks(spaced)[0].body).toBe(readPacks(tight)[0].body);
    expect(readPacks(tight)[0].body).not.toContain("\n  ");
  });

  test("publishes the bytes rasp hashes, pinned in a fixture both sides check", () => {
    const pinned = JSON.parse(
      readFileSync(
        new URL("../../tests/fixtures/doctor/published.json", import.meta.url),
        "utf8",
      ),
    );
    const built = Object.fromEntries(
      readPacks(
        new URL("../../data/doctor/packs", import.meta.url).pathname,
      ).map((pack) => [
        `${pack.name}@${pack.version}`,
        {
          sha256: createHash("sha256").update(pack.body).digest("hex"),
          size: Buffer.byteLength(pack.body),
        },
      ]),
    );
    expect(built).toEqual(pinned);
  });

  test("rejects a pack whose name or version does not match its path", () => {
    expect(() =>
      readPacks(
        packsDir({ "example/a/1.0.0.json": pack("example/a", "1.0.1") }),
      ),
    ).toThrow("belongs at example/a/1.0.1.json");
    expect(() =>
      readPacks(packsDir({ "a/1.0.0.json": pack("a", "1.0.0") })),
    ).toThrow("scope/name");
    expect(() =>
      readPacks(packsDir({ "example/a/1.0.json": pack("example/a", "1.0") })),
    ).toThrow("major.minor.patch");
    expect(() => readPacks(packsDir({ "example/a/1.0.0.json": "{" }))).toThrow(
      "not valid JSON",
    );
  });

  test("publishes an empty index when there are no packs", () => {
    expect(buildIndex(readPacks(join(folder(), "missing")), now).packs).toEqual(
      {},
    );
  });

  test("orders versions numerically", () => {
    expect(["1.2.0", "1.10.0", "0.9.9"].sort(compareVersions)).toEqual([
      "0.9.9",
      "1.2.0",
      "1.10.0",
    ]);
  });
});

describe("published versions never change", () => {
  const packs = () =>
    readPacks(
      packsDir({
        "example/a/1.0.0.json": pack("example/a", "1.0.0"),
        "example/a/1.1.0.json": pack("example/a", "1.1.0"),
      }),
    );

  test("accepts a build that keeps every published version and adds one", () => {
    const published = buildIndex(packs().slice(0, 1), now);
    expect(changedReleases(published, buildIndex(packs(), now + 1000))).toEqual(
      [],
    );
  });

  test("refuses a build that edits or drops a published version", () => {
    const published = buildIndex(packs(), now);
    const edited = readPacks(
      packsDir({
        "example/a/1.0.0.json": pack("example/a", "1.0.0", {
          description: "changed",
        }),
      }),
    );
    const problems = changedReleases(published, buildIndex(edited, now + 1000));
    expect(problems).toHaveLength(2);
    expect(problems.join("\n")).toContain(
      "example/a 1.0.0 changed after it was published",
    );
    expect(problems.join("\n")).toContain(
      "example/a 1.1.0 is published but missing",
    );
  });

  test("refuses an index whose serial does not go up", () => {
    const published = buildIndex(packs(), now);
    expect(changedReleases(published, buildIndex(packs(), now))).toEqual([
      `serial ${now / 1000} is not above the published serial ${now / 1000}`,
    ]);
  });
});

describe("signing the index", () => {
  const index = buildIndex([], now);
  const unsigned = unsignedEnvelope(index);
  const main = { ref: "refs/heads/main" };

  function keys(...pems) {
    const dir = folder();
    pems.forEach((pem, i) => writeFileSync(join(dir, `key-${i}.pem`), pem));
    return trustedKeys(dir);
  }

  test("publishes one file: the index as a string inside an envelope", () => {
    expect(Object.keys(JSON.parse(unsigned))).toEqual(["index"]);
    expect(JSON.parse(JSON.parse(unsigned).index)).toEqual(index);
  });

  test("signs the exact index string on main with a committed key and names it", () => {
    const current = keyPair();
    const trusted = keys(keyPair().publicPem, current.publicPem);
    const envelope = JSON.parse(
      signEnvelope(unsigned, current.privatePem, trusted, main),
    );
    expect(Object.keys(envelope)).toEqual([
      "keyId",
      "algorithm",
      "signature",
      "index",
    ]);
    expect(envelope).toMatchObject({ keyId: "key-1", algorithm: "ed25519" });
    expect(verifyEnvelope(envelope, trusted)).toBe(true);
    expect(openEnvelope(envelope, trusted)).toEqual(index);
    const tampered = { ...envelope, index: envelope.index.replace("1", "2") };
    expect(verifyEnvelope(tampered, trusted)).toBe(false);
    expect(() => openEnvelope(tampered, trusted)).toThrow("does not verify");
  });

  test("uses the real key only on main", () => {
    const current = keyPair();
    const trusted = keys(current.publicPem);
    for (const ref of ["refs/heads/feature", "refs/pull/7/merge", undefined]) {
      expect(() =>
        signEnvelope(unsigned, current.privatePem, trusted, {
          ref,
          allowTestKey: true,
        }),
      ).toThrow("signs only on refs/heads/main");
    }
  });

  test("refuses a key that is not committed unless it is a test key", () => {
    const stranger = keyPair();
    const trusted = keys(keyPair().publicPem);
    expect(() =>
      signEnvelope(unsigned, stranger.privatePem, trusted, main),
    ).toThrow("matches none");
    const envelope = JSON.parse(
      signEnvelope(unsigned, stranger.privatePem, trusted, {
        allowTestKey: true,
        ref: "refs/pull/7/merge",
      }),
    );
    expect(envelope.keyId).toBe("test");
    expect(verifyEnvelope(envelope, trusted)).toBe(false);
  });

  test("refuses a key that is not ed25519", () => {
    const { privateKey } = generateKeyPairSync("ec", { namedCurve: "P-256" });
    expect(() =>
      signEnvelope(
        unsigned,
        privateKey.export({ type: "pkcs8", format: "pem" }),
        [],
        main,
      ),
    ).toThrow("not ed25519");
  });

  test("the committed public key is an ed25519 key", () => {
    const committed = trustedKeys(
      new URL("../../data/doctor/keys", import.meta.url).pathname,
    );
    expect(committed.map((entry) => entry.id)).toContain("rasp-2026");
    for (const entry of committed)
      expect(entry.key.asymmetricKeyType).toBe("ed25519");
  });

  test("the cache headers keep pack bodies forever and the index briefly", () => {
    const headers = readFileSync(
      new URL("../public/_headers", import.meta.url),
      "utf8",
    );
    expect(headers).toContain(
      "/doctor/v1/packs/*\n  Cache-Control: public, max-age=31536000, immutable",
    );
    expect(headers).toContain(
      "/doctor/v1/index.json\n  Cache-Control: public, max-age=300",
    );
    expect(headers).not.toContain(".sig");
  });
});
