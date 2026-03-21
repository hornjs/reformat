import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import {
  cpSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const scriptDir = dirname(fileURLToPath(import.meta.url));
const packageDir = resolve(scriptDir, "..");
const repoRoot = resolve(packageDir, "..", "..");
const pluginTargetDir = join(
  repoRoot,
  "target",
  "wasm32-wasip1",
  "release",
);
const jsonPluginPath = join(pluginTargetDir, "reformat_plugin_json.wasm");
const cliPath = join(packageDir, "cli.mjs");
const stageNativePath = join(packageDir, "scripts", "stage-native.mjs");
const buildScriptPath = join(repoRoot, "bin", "build");
const expectedPath = join(repoRoot, "testdata", "test.json");

function run(command, args, options = {}) {
  execFileSync(command, args, {
    cwd: repoRoot,
    stdio: "inherit",
    ...options,
  });
}

function runNode(args, options = {}) {
  return execFileSync(process.execPath, args, {
    cwd: packageDir,
    encoding: "utf8",
    ...options,
  });
}

function buildArtifacts() {
  run(buildScriptPath, ["--native-only"]);
  if (!existsSync(jsonPluginPath)) {
    run(buildScriptPath, ["--wasm-only"]);
  }
  run(process.execPath, [stageNativePath], { cwd: packageDir });
}

function preparePluginDir(tempRoot) {
  const pluginDir = join(tempRoot, "plugins");
  mkdirSync(pluginDir, { recursive: true });

  if (!existsSync(jsonPluginPath)) {
    throw new Error(`Missing JSON wasm plugin at ${jsonPluginPath}`);
  }

  cpSync(jsonPluginPath, join(pluginDir, "reformat_plugin_json.wasm"));
  return pluginDir;
}

function testStdout(pluginDir, tempRoot, expected) {
  const inputPath = join(tempRoot, "stdout.json");
  const minified = JSON.stringify(JSON.parse(expected));
  writeFileSync(inputPath, minified);

  const output = runNode(
    [cliPath, inputPath, "--plugin-dir", pluginDir],
    { encoding: "utf8" },
  );

  assert.equal(
    output,
    expected,
    "CLI stdout should match formatted testdata exactly",
  );
}

function testWrite(pluginDir, tempRoot, expected) {
  const inputPath = join(tempRoot, "write.json");
  const minified = JSON.stringify(JSON.parse(expected));
  writeFileSync(inputPath, minified);

  runNode([cliPath, "--write", inputPath, "--plugin-dir", pluginDir], {
    stdio: "inherit",
  });

  const written = readFileSync(inputPath, "utf8");
  assert.equal(written, expected, "--write should rewrite file to expected format");
}

function main() {
  buildArtifacts();

  const expected = readFileSync(expectedPath, "utf8");
  const tempRoot = mkdtempSync(join(tmpdir(), "reformat-npm-test-"));

  try {
    const pluginDir = preparePluginDir(tempRoot);
    testStdout(pluginDir, tempRoot, expected);
    testWrite(pluginDir, tempRoot, expected);
    console.log("packages/reformat tests passed");
  } finally {
    rmSync(tempRoot, { recursive: true, force: true });
  }
}

main();
