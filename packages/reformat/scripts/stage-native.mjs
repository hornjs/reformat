import { chmodSync, copyFileSync, existsSync, mkdirSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

function normalizePlatform(value) {
  switch (value) {
    case "darwin":
      return "darwin";
    case "linux":
      return "linux";
    case "win32":
      return "windows";
    default:
      throw new Error(`Unsupported platform: ${value}`);
  }
}

function normalizeArch(value) {
  switch (value) {
    case "x64":
      return "x64";
    case "arm64":
      return "arm64";
    default:
      throw new Error(`Unsupported architecture: ${value}`);
  }
}

const scriptDir = dirname(fileURLToPath(import.meta.url));
const packageDir = resolve(scriptDir, "..");
const repoRoot = resolve(packageDir, "..", "..");
const platform = normalizePlatform(process.platform);
const arch = normalizeArch(process.arch);
const sourceName = process.platform === "win32" ? "reformat.exe" : "reformat";
const destName = platform === "windows" ? `reformat-${platform}-${arch}.exe` : `reformat-${platform}-${arch}`;
const sourcePath = join(repoRoot, "target", "release", sourceName);
const binDir = join(packageDir, "bin");
const destPath = join(binDir, destName);

if (!existsSync(sourcePath)) {
  throw new Error(
    `Missing ${sourcePath}. Run \`cargo build -p reformat --release\` before staging the npm binary.`,
  );
}

mkdirSync(binDir, { recursive: true });
copyFileSync(sourcePath, destPath);

if (platform !== "windows") {
  chmodSync(destPath, 0o755);
}

console.log(`Staged ${destName}`);
