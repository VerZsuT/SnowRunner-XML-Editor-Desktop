<p align="center">
  <img src="docs/images/logo.png" width="112" height="112" alt="SnowRunner XML Editor">
</p>

<h1 align="center">SnowRunner XML Editor</h1>

<p align="center">
  A visual editor for SnowRunner XML files: truck, trailer and addon parameters as a table,<br>
  no hand-editing XML. Reset to game values, import and export, mods and MCP for AI agents.
</p>

<p align="center">
  <a href="https://github.com/VerZsuT/SnowRunner-XML-Editor-Desktop/releases/latest">
    <img src="https://img.shields.io/github/v/release/VerZsuT/SnowRunner-XML-Editor-Desktop?style=flat-square&label=release" alt="Latest release">
  </a>
  <img src="https://img.shields.io/badge/Windows-10%20%7C%2011%20x64-0078d4?style=flat-square&logo=windows&logoColor=white" alt="Windows 10 and 11 x64">
  <img src="https://img.shields.io/badge/license-MIT-2ea44f?style=flat-square" alt="MIT license">
  <a href="https://tauri.app"><img src="https://img.shields.io/badge/Tauri-v2-24c8db?style=flat-square&logo=tauri&logoColor=white" alt="Tauri v2"></a>
</p>

![Truck list](docs/images/list.jpg)

## What it is

The editor unpacks the needed files from `initial.pak` into a temporary folder, shows their
parameters as a table and rebuilds the archive on save. Since 2.0.0 it runs on Tauri (Rust) and
React: the installer is about 7.5 MB and WinRAR is no longer needed.

- **Parameters as a table.** Engines, gearboxes, suspensions, wheels, winches, fuel, unlock,
  addon contents and actions (cranes, trailers), with labels and values in Russian, English,
  German and Chinese.
- **Import, export and reset.** One truck or all of them into `.epf`; reset a field, a group or
  a whole file to game values.
- **Game updates.** After `initial.pak` is replaced the editor finds its edits and restores the
  parameters: keep “mine” or the game's values, with a preview and cancellation.
- **Mods.** Custom `.pak` files, images and translations; sync, favourites and an edited marker.
  The list shows names from `modio.json` alongside “Select all”, and `Type` accepts a reference to
  another mod's file: `<file>/<id>`.
- **Data safety.** Backups, archive integrity checks and atomic writes; the game must be closed,
  otherwise saving refuses instead of corrupting the archive.
- **MCP for AI agents.** An agent finds a file by human words, reads and edits parameters through
  the core, and saving rebuilds the archive the usual way.

![Parameter table](docs/images/editor.jpg)

## Installation

| Build | File | Data |
|---|---|---|
| Installer (recommended) | `SnowRunnerXMLEditor.exe` | `%APPDATA%\SnowRunner XML Editor` |
| Portable | `SnowRunnerXMLEditor.zip` | the `data` folder next to the `.exe` when `portable.txt` is present |

Download from the [latest release](https://github.com/VerZsuT/SnowRunner-XML-Editor-Desktop/releases/latest)
or the [download page](https://verzsut.github.io/SnowRunner-XML-Editor-Desktop/). Windows 10 or 11
(x64) and WebView2 are required: it ships with Windows 11, while the Windows 10 installer fetches
it when there is internet access. The program asks the system for administrator rights (UAC) on
start: without them writing `initial.pak` of a game installed in `Program Files` may be denied.
Declining the prompt does not close the editor — it simply runs without rights. The elevation can
be turned off in the settings.

### Upgrading from 1.4.0

- On first launch 2.0.0 finds an installed or portable 1.4.0 and offers to transfer the data with
  a preview: the game path, favourites, edited files, mods and backups.
- The installer does not transfer 1.4.0 data. For portable 1.4.0 the release includes a
  transitional `SnowRunnerXMLEditor.rar`, which the old updater downloads by itself.
- Do not run the 1.4.0 uninstaller before the transfer: it removes `resources` together with the
  data. Transfer first, uninstall later.

## AI agents (MCP)

The editor can act as an MCP server: Claude Desktop, Cursor, VS Code, Codex and other clients find
a file by human words (“ank”, “fuel tank”, “torque”) and read or edit parameters through the editor
core. A single match is used; several matches give `ambiguous` and the agent must ask the user.
Writing with an approximate name is never allowed.

Enable it in **Settings → “MCP server for AI agents”**, restart, then open **AI → AI mode**: it
shows the status, the exe path and a ready client configuration — use the path from that screen.

```json
{
  "mcpServers": {
    "sxmle": {
      "command": "C:\\Program Files\\SnowRunner XML Editor\\SnowRunnerXMLEditor.exe",
      "args": ["--mcp"]
    }
  }
}
```

Writing is enabled by a human: “Enter AI mode” creates an archive backup and blocks the UI while
the agent edits files. Every edit returns `docId`, `revision`, `changed`, `hash`, `before`/`after`
and the next-step hint instead of an empty `{ok: true}`.

Details — the [“AI agents” page](https://verzsut.github.io/SnowRunner-XML-Editor-Desktop/ai-agents.html);
security and residual risks — [docs/security.md](docs/security.md).

## Development

Node.js 24+ and Rust (stable) are required.

```powershell
npm i                 # dependencies
npm run tauri:dev     # development build
npm run tauri:build   # NSIS installer
```

Checks: `npm run check`, `npm run lint`, `npm test`, then `cargo test`, `cargo clippy` and
`cargo fmt` with `--manifest-path src-tauri/Cargo.toml`. zustand keeps only interface state; game
data, documents and configuration live in the Rust core.

<details>
<summary>Project structure</summary>

```text
/src                     interface (React + antd)
   /api                   core commands and generated types
   /components            shared components
   /images                game images and icons
   /pages                 screens: lists, editor, setup, AI
   /styles                global styles
   /tests                 tests (Vitest + Testing Library)
   /utilities             localization and string formatting
/src-tauri               core (Rust + Tauri)
   /crates/domain         XML and game models
   /crates/storage        files, ZIP, atomic writes
   /crates/app            documents, archive, mods, configuration, updates
   /src                   Tauri commands
   tauri.conf.json        window, build, installer
```

</details>

## Documentation

- [docs/README.md](docs/README.md) — developer documentation map.
- [docs/changelog.md](docs/changelog.md) — changes by version.
- [docs/limits.md](docs/limits.md) — known limitations.
- [site/](site/) — download page and the AI agents page.

## License

[MIT](LICENSE).
