# Reformat Zed Integration

Zed can invoke `reformat` directly as an external formatter. No custom Zed extension is required for this repository.

## Recommended settings

Put this in your project `.zed/settings.json` or in your global Zed settings:

```json
{
  "languages": {
    "JavaScript": {
      "format_on_save": "on",
      "formatter": {
        "external": {
          "command": "reformat",
          "arguments": [
            "--stdin",
            "--stdin-filepath",
            "{buffer_path}",
            "--editor",
            "--plugin-dir",
            "./plugins"
          ]
        }
      }
    },
    "TypeScript": {
      "format_on_save": "on",
      "formatter": {
        "external": {
          "command": "reformat",
          "arguments": [
            "--stdin",
            "--stdin-filepath",
            "{buffer_path}",
            "--editor",
            "--plugin-dir",
            "./plugins"
          ]
        }
      }
    },
    "Vue.js": {
      "format_on_save": "on",
      "formatter": {
        "external": {
          "command": "reformat",
          "arguments": [
            "--stdin",
            "--stdin-filepath",
            "{buffer_path}",
            "--editor",
            "--plugin-dir",
            "./plugins"
          ]
        }
      }
    }
  }
}
```

If `reformat` is not on your `PATH`, point `command` to the built binary directly, for example:

```json
{
  "command": "/absolute/path/to/target/release/reformat"
}
```

## Build steps

```bash
./bin/build --native-only
./bin/build --wasm-only
```

This setup relies on:

- the native `reformat` CLI
- a local `plugins/` directory
- `--stdin-filepath {buffer_path}` so `reformat` can resolve language and `.reformat`
