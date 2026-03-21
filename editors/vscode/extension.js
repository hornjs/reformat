"use strict";

const cp = require("node:child_process");
const path = require("node:path");
const vscode = require("vscode");

const SUPPORTED_LANGUAGES = [
  "javascript",
  "typescript",
  "json",
  "html",
  "css",
  "scss",
  "less",
  "vue",
  "python",
  "toml",
  "yaml",
  "ini",
];

function activate(context) {
  for (const language of SUPPORTED_LANGUAGES) {
    context.subscriptions.push(
      vscode.languages.registerDocumentFormattingEditProvider(language, {
        provideDocumentFormattingEdits(document) {
          return formatDocument(document);
        },
      }),
    );
  }
}

async function formatDocument(document) {
  const workspaceFolder = vscode.workspace.getWorkspaceFolder(document.uri);
  const config = vscode.workspace.getConfiguration("reformat", document.uri);
  const executable = config.get("path", "reformat");
  const pluginDirs = config.get("pluginDirs", []);
  const pluginManifest = config.get("pluginManifest", "");
  const editorMode = config.get("editorMode", true);
  const extraArgs = config.get("extraArgs", []);

  const args = ["--stdin", "--stdin-filepath", document.fileName];
  if (editorMode) {
    args.push("--editor");
  }
  for (const pluginDir of pluginDirs) {
    args.push("--plugin-dir", resolveAgainstWorkspace(pluginDir, workspaceFolder));
  }
  if (pluginManifest) {
    args.push("--plugin-manifest", resolveAgainstWorkspace(pluginManifest, workspaceFolder));
  }
  args.push(...extraArgs);

  const cwd = workspaceFolder ? workspaceFolder.uri.fsPath : path.dirname(document.fileName);
  const formatted = await runReformat(executable, args, document.getText(), cwd);
  const fullRange = new vscode.Range(
    document.positionAt(0),
    document.positionAt(document.getText().length),
  );

  return [vscode.TextEdit.replace(fullRange, formatted)];
}

function resolveAgainstWorkspace(value, workspaceFolder) {
  if (!value || path.isAbsolute(value) || !workspaceFolder) {
    return value;
  }
  return path.join(workspaceFolder.uri.fsPath, value);
}

function runReformat(executable, args, source, cwd) {
  return new Promise((resolve, reject) => {
    const child = cp.spawn(executable, args, {
      cwd,
      stdio: ["pipe", "pipe", "pipe"],
    });

    let stdout = "";
    let stderr = "";

    child.stdout.setEncoding("utf8");
    child.stderr.setEncoding("utf8");

    child.stdout.on("data", (chunk) => {
      stdout += chunk;
    });
    child.stderr.on("data", (chunk) => {
      stderr += chunk;
    });

    child.on("error", (error) => {
      reject(new Error(`failed to start reformat: ${error.message}`));
    });

    child.on("close", (code) => {
      if (code === 0) {
        resolve(stdout);
        return;
      }
      reject(new Error(stderr.trim() || `reformat exited with code ${code}`));
    });

    child.stdin.end(source);
  }).catch((error) => {
    const message = error instanceof Error ? error.message : String(error);
    throw new Error(`reformat formatting failed: ${message}`);
  });
}

function deactivate() {}

module.exports = {
  activate,
  deactivate,
};
