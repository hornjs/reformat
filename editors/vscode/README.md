# Reformat VS Code Extension

This extension shells out to the `reformat` CLI and formats documents through stdin.

## Local development

Build the native CLI:

```bash
./bin/build --native-only
```

Build the wasm plugins:

```bash
./bin/build --wasm-only
```

Then open this repository in VS Code and launch the extension host from the `editors/vscode` directory.

## Recommended workspace settings

```json
{
  "[javascript]": {
    "editor.defaultFormatter": "hornjs.reformat",
    "editor.formatOnSave": true
  },
  "[typescript]": {
    "editor.defaultFormatter": "hornjs.reformat",
    "editor.formatOnSave": true
  },
  "[vue]": {
    "editor.defaultFormatter": "hornjs.reformat",
    "editor.formatOnSave": true
  },
  "reformat.path": "${workspaceFolder}/target/release/reformat",
  "reformat.pluginDirs": ["${workspaceFolder}/plugins"],
  "reformat.editorMode": true
}
```

The extension always formats through:

```bash
reformat --stdin --stdin-filepath <document-path> --editor --plugin-dir <dir>
```
