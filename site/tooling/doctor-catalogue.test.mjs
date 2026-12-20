import { describe, expect, test } from "bun:test";
import { fileURLToPath } from "node:url";
import {
  byCategory,
  catalogue,
  latest,
  oxlintDocs,
  ruleSlug,
} from "../scripts/doctor-catalogue.mjs";
import { readPacks } from "../scripts/doctor-packs.mjs";

const fixture = fileURLToPath(
  new URL("./fixtures/doctor/packs", import.meta.url),
);
const packs = latest(readPacks(fixture));
const { packs: listed, rules } = catalogue(packs);
const rule = (id) => rules.find((entry) => entry.id === id);

describe("the doctor rules catalogue", () => {
  test("uses only the newest version of each pack", () => {
    expect(listed.map((pack) => `${pack.name} ${pack.version}`)).toEqual([
      "example/next 1.0.0",
      "example/strict 1.1.0",
    ]);
  });

  test("lists every rule from every engine once, in id order", () => {
    expect(rules.map((entry) => `${entry.engine} ${entry.id}`)).toEqual([
      "deadcode deadcode/exports",
      "rasp debug-leftovers",
      "oxlint eslint/max-depth",
      "oxlint eslint/no-debugger",
      "regex example/public-secret",
      "pattern example/server-action-guard",
      "rasp max-lines",
      "oxlint nextjs/no-img-element",
      "oxlint react/no-danger",
      "ruff ruff/B",
      "ruff ruff/B006",
      "rasp secrets",
      "swiftlint swiftlint/force_unwrapping",
      "swiftlint swiftlint/function_body_length",
      "swiftlint swiftlint/no_print",
    ]);
  });

  test("names each pack that sets a rule, with its level and options", () => {
    expect(rule("eslint/no-debugger").settings).toEqual([
      {
        pack: "example/next",
        version: "1.0.0",
        level: "warn",
        options: undefined,
      },
      {
        pack: "example/strict",
        version: "1.1.0",
        level: "error",
        options: undefined,
      },
    ]);
    expect(rule("react/no-danger").settings[0]).toMatchObject({
      level: "error",
      options: { customComponentNames: ["Html"] },
    });
    expect(rule("eslint/max-depth").settings[0]).toMatchObject({
      level: "warn",
      options: { max: 4 },
    });
    expect(rule("ruff/B").settings[0].level).toBe("on");
    expect(rule("ruff/B006").settings[0].level).toBe("error");
    expect(rule("swiftlint/no_print").settings[0].level).toBe("warn");
    expect(rule("swiftlint/function_body_length").settings[0].options).toEqual({
      warning: 40,
      error: 80,
    });
  });

  test("lists the levels a pack sets for some files after its own", () => {
    expect(rule("max-lines").settings).toEqual([
      {
        pack: "example/strict",
        version: "1.1.0",
        level: "warn",
        options: { max: 800 },
        files: undefined,
      },
      {
        pack: "example/strict",
        version: "1.1.0",
        level: "error",
        options: { max: 500 },
        files: ["**/*.rs"],
      },
    ]);
    expect(rule("debug-leftovers").settings).toEqual([
      {
        pack: "example/strict",
        version: "1.1.0",
        level: "off",
        options: undefined,
        files: ["scripts/**", "tests/**"],
      },
    ]);
    const scoped = catalogue([
      {
        name: "example/a",
        version: "1.0.0",
        oxlint: {
          overrides: [
            { files: ["**/*.test.ts"], rules: { "eslint/no-console": "off" } },
          ],
        },
      },
    ]).rules;
    expect(scoped).toMatchObject([
      {
        id: "eslint/no-console",
        engine: "oxlint",
        settings: [{ level: "off", files: ["**/*.test.ts"] }],
      },
    ]);
  });

  test("takes category, hint and message from the pack", () => {
    expect(rule("eslint/no-debugger")).toMatchObject({
      category: "correctness",
      hint: "Remove debugger statements before you commit.",
      docs: "https://oxc.rs/docs/guide/usage/linter/rules/eslint/no-debugger.html",
    });
    expect(rule("example/server-action-guard")).toMatchObject({
      category: "security",
      message: "Server Action does not call an auth guard.",
      files: ["app/**/*.tsx"],
    });
    expect(rule("example/public-secret").message).toBe(
      "NEXT_PUBLIC_ variables are sent to the browser.",
    );
  });

  test("links oxlint rules to oxlint's docs when the pack gives no link", () => {
    expect(rule("react/no-danger").docs).toBe(
      "https://oxc.rs/docs/guide/usage/linter/rules/react/no-danger.html",
    );
    expect(oxlintDocs("jsx-a11y/alt-text")).toBe(
      "https://oxc.rs/docs/guide/usage/linter/rules/jsx_a11y/alt-text.html",
    );
    expect(oxlintDocs("react-hooks/exhaustive-deps")).toBe(
      "https://oxc.rs/docs/guide/usage/linter/rules/react/exhaustive-deps.html",
    );
    expect(rule("secrets").docs).toBeUndefined();
  });

  test("does not link a rule's page to itself", () => {
    expect(rule("example/public-secret").docs).toBeUndefined();
  });

  test("gives every rule its own page", () => {
    expect(ruleSlug("nextjs/no-img-element")).toBe("nextjs-no-img-element");
    expect(ruleSlug("swiftlint/function_body_length")).toBe(
      "swiftlint-function-body-length",
    );
    expect(new Set(rules.map((entry) => entry.slug)).size).toBe(rules.length);
    expect(() =>
      catalogue([
        {
          name: "example/a",
          version: "1.0.0",
          oxlint: { rules: { "a/b-c": "error", "a/b_c": "error" } },
        },
      ]),
    ).toThrow("would share the page a-b-c");
  });

  test("groups rules by category, uncategorized last", () => {
    expect(byCategory(rules).map((group) => group.category)).toEqual([
      "correctness",
      "performance",
      "security",
      "uncategorized",
    ]);
  });

  test("is empty when there are no packs, so no pages are built", () => {
    expect(catalogue(latest(readPacks(`${fixture}/missing`))).rules).toEqual(
      [],
    );
  });
});
