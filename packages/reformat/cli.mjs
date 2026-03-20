#!/usr/bin/env node

import { spawn } from "node:child_process";
import { chmodSync, existsSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

function isNode() {
  return typeof process !== "undefined" && !!process.versions?.node && !isBun();
}

function isBun() {
  return typeof Bun !== "undefined";
}

function isDeno() {
  return typeof Deno !== "undefined";
}

function runtimeArgs() {
  if (isDeno()) {
    return Deno.args;
  }
  return process.argv.slice(2);
}

function runtimePlatform() {
  if (isDeno()) {
    return Deno.build.os;
  }
  return process.platform;
}

function runtimeArch() {
  if (isDeno()) {
    return Deno.build.arch;
  }
  return process.arch;
}

function normalizePlatform(value) {
  switch (value) {
    case "darwin":
      return "darwin";
    case "linux":
      return "linux";
    case "windows":
    case "win32":
      return "windows";
    default:
      throw new Error(`Unsupported platform: ${value}`);
  }
}

function normalizeArch(value) {
  switch (value) {
    case "x64":
    case "x86_64":
      return "x64";
    case "arm64":
    case "aarch64":
      return "arm64";
    default:
      throw new Error(`Unsupported architecture: ${value}`);
  }
}

function resolveBinaryPath() {
  const platform = normalizePlatform(runtimePlatform());
  const arch = normalizeArch(runtimeArch());
  const suffix = platform === "windows" ? ".exe" : "";
  const root = dirname(fileURLToPath(import.meta.url));
  const packagedPath = join(root, "bin", `reformat-${platform}-${arch}${suffix}`);

  const path =
    resolvePackagedBinary(packagedPath) ??
    resolveLocalDevBinary(root, suffix);

  if (platform !== "windows") {
    chmodSync(path, 0o755);
  }

  return path;
}

function resolvePackagedBinary(path) {
  if (existsSync(path)) {
    return path;
  }
  return null;
}

function resolveLocalDevBinary(root, suffix) {
  const repoRoot = join(root, "..", "..");
  const releasePath = join(repoRoot, "target", "release", `reformat${suffix}`);
  const debugPath = join(repoRoot, "target", "debug", `reformat${suffix}`);

  if (existsSync(releasePath)) {
    return releasePath;
  }

  if (existsSync(debugPath)) {
    return debugPath;
  }

  throw new Error(
    [
      "Missing native Reformat binary.",
      "This package ships prebuilt binaries when published.",
      "In local development, run `cargo build -p reformat` or `cargo build -p reformat --release`.",
      "If you want to stage the packaged binary, run `npm run stage:native` inside packages/reformat`.",
    ].join(" "),
  );
}

async function runInDeno(binPath, args) {
  const command = new Deno.Command(binPath, {
    args,
    stdin: "inherit",
    stdout: "inherit",
    stderr: "inherit",
  });
  const { code } = await command.spawn().status;
  Deno.exit(code);
}

function runInNodeLike(binPath, args) {
  const child = spawn(binPath, args, {
    stdio: "inherit",
  });

  child.on("exit", (code, signal) => {
    if (signal) {
      process.kill(process.pid, signal);
      return;
    }
    process.exit(code ?? 1);
  });

  child.on("error", (error) => {
    console.error(error.message);
    process.exit(1);
  });
}

async function main() {
  const binPath = resolveBinaryPath();
  const args = runtimeArgs();

  if (isDeno()) {
    await runInDeno(binPath, args);
    return;
  }

  if (isNode() || isBun()) {
    runInNodeLike(binPath, args);
    return;
  }

  throw new Error("Unsupported JavaScript runtime");
}

main().catch((error) => {
  console.error(error.message);
  if (isDeno()) {
    Deno.exit(1);
    return;
  }
  process.exit(1);
});
