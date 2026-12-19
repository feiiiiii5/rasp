"use strict";

const packages = {
  "darwin arm64": "@pulkitxm/rasp-darwin-arm64",
  "darwin x64": "@pulkitxm/rasp-darwin-x64",
  "linux arm64": "@pulkitxm/rasp-linux-arm64",
  "linux x64": "@pulkitxm/rasp-linux-x64",
  "win32 x64": "@pulkitxm/rasp-win32-x64",
};

function binaryPath() {
  const key = `${process.platform} ${process.arch}`;
  const name = packages[key];
  if (!name) {
    throw new Error(
      `no prebuilt binary for ${key}. Build from source: cargo install rasp-cli`,
    );
  }
  try {
    return require.resolve(
      `${name}/bin/rasp${process.platform === "win32" ? ".exe" : ""}`,
    );
  } catch {
    throw new Error(
      `the ${name} package is missing. Reinstall without --no-optional, for example: npm i -g @pulkitxm/rasp`,
    );
  }
}

module.exports = { binaryPath };
