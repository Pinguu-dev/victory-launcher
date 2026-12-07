# Pinguu Launcher

A desktop launcher for one build only: **Pinguu Rookery** (`pinguu.exe`). It installs and updates the build,
starts the game exactly like the package's `launch.ps1`, precompiles shaders with a progress bar and an ETA, and
edits the game's own `settings.ini` with a page generated from that file. The UI is English.

Rust, [tao](https://github.com/tauri-apps/tao) + [wry](https://github.com/tauri-apps/wry) (WebView2). The page
(`ui/`) is embedded, so `cargo build --release` produces a single `pinguu-launcher.exe`.

## Install layout

The install root is `%LOCALAPPDATA%\Pinguu`; `pinguu-launcher.exe` can sit anywhere. Two exceptions: a folder that
holds `publisher.json` (the publisher's own folder) is its own root, and `--root <dir>` overrides both, for tests.

An install from before this (an `installed.json` next to the launcher) is moved to `%LOCALAPPDATA%\Pinguu` at the
next start: `bin\`, `cache\`, `data\`, `logs\`, `options.ini`, `game-dir.txt`, `launcher.json`, `installed.json`, in
that order, by renaming or, across drives, by copying and then deleting. It is skipped while that install's
`pinguu.exe` runs; if it fails, the launcher uses the old folder for that start and writes why to
`logs\launcher.log`.

The launcher replaces itself on an update unless it is a cargo build (`target\release`, `target\debug`) or sits in
the publisher's folder, whose launcher is the one being published.

| Path | Owner | What |
|---|---|---|
| `bin\` | updater | `pinguu.exe`, `D3D12\`, `dlss\`, `fsr\`, `streamline\`, `shader-replace\`, `SDL3.dll`, runtime DLLs |
| `cache\`, `data\`, `logs\` | user | shader cache, saves and `data\7952987A\settings.ini`, logs. Never deleted or overwritten by the updater |
| `options.ini` | user | launch options (`game_dir`, `owned`, `stream_budget`), same format as the package; the old `.cmd` scripts keep working. Resolution and frame-rate cap live only in `settings.ini`: an old `resolution`/`frame_rate` line moves there at the next start where that setting is still `default`, else it is dropped |
| `game-dir.txt` | user | old fallback for `game_dir`, read like `launch.ps1` does |
| `launcher.json` | launcher | update source, auto-update, Series S, intro, preload before play, fingerprint of the last completed preload |
| `installed.json` | launcher | the manifest last installed, plus a size/mtime/sha256 cache so files are not rehashed at every start |
| `update-tmp\` | launcher | downloads in progress (resumable, removed after a successful install) |
| `publisher.json`, `publish-tmp\` | publisher | publisher state and staging |

Writing `options.ini` or `settings.ini` replaces only the value on the key line; every comment and every other byte
stays as it was (a missing `options.ini` is created from the package template in `assets/options.ini`).

## Starting the game

Like `package\bin\launch.ps1`: every inherited `PINGUU_*`/`LARP_*` variable is removed; `PINGUU_CACHE_DIR`,
`PINGUU_DATA_DIR`, `PINGUU_DLSS_PATH`, `PINGUU_FSR_PATH` and `PINGUU_OWNED` (store ids; `ultimate` = `9PN4LLBR8RCH`, `vicecity` = `9PLVSSH8849X`) are set; the
working directory is the root; the arguments are
`run "<game_dir>\game_scarlett_master.exe" --execute [--console series-s] [--stream-budget N] -- [-skipToIIS]`.
stdout goes to `logs\play.log`, stderr to `logs\play.log.err`, which is appended to `play.log` after the exit. No
console window. Only one instance: the launcher refuses while a `pinguu.exe` from this `bin\` runs, and **QUIT**
kills it (also one started by the `.cmd` scripts).

## Shader preload

`pinguu.exe` with `PINGUU_PRELOAD=1` makes every listed pipeline without a window and logs
`splash: preload progress made=<n> of=<m> listed=<bool>` once a second, then `splash: preload done` and exits 0.
The launcher shows made/of, the rate, the time left and the log (`logs\preload.log`). **PLAY** runs it first
whenever the sha256 of `bin\pinguu.exe` differs from the fingerprint of the last completed preload; the fingerprint
is recorded only after `preload done` and exit code 0. **Preload shaders** runs it on demand; cancelling kills the
process and keeps what it translated. A preload after a translator change can take 15 minutes or more: that is not
treated as a hang, and no cache is ever deleted.

## Game settings

The page **Game settings** is built from `data\7952987A\settings.ini` alone: one dropdown per key with the
values from its `Values:` line (ranges like `0 to 30` are expanded), the title and description from the comment
line above, grouped by section. Nothing about the settings is hard-coded. Until the game has written the file,
the page says so.

## Updates

### Manifest (schema 1)

```json
{
  "schema": 1,
  "build": 12,
  "commit": "10fd97c",
  "published": "2026-12-07T04:00:52Z",
  "notes": "What changed",
  "files": [
    { "path": "bin/pinguu.exe", "size": 14132224, "sha256": "…", "url": "https://…/build-12/<sha256>" },
    { "path": "cache/pipelines/created-shaders.bin", "size": 123, "sha256": "…", "url": "<sha256>", "mode": "seed" }
  ],
  "launcher": { "version": "1.0.0", "size": 4823040, "sha256": "…", "url": "…" }
}
```

`url` is absolute or relative to the manifest's URL. `mode` is `replace` (default, only under `bin/`) or `seed`
(only under `cache/`): a seed file is installed only if the local file is missing or smaller, so a bigger local
shader list is never replaced. Paths with `..`, backslashes or drive letters are refused. The format lives in
`src/manifest.rs`.

### Client

- Update source in `launcher.json`, default
  `https://github.com/Pinguu-dev/pinguu-updates/releases/latest/download/manifest.json`. A local path or folder
  works too. An unreachable source (also a 404 while nothing is published) is shown calmly as
  "No update server reachable".
- Private source: `Pinguu-dev/pinguu-updates` is a private repo. Players never sign in: a read-only fine-grained
  token (repository `pinguu-updates` only, permission Contents: read) is built into the exe. Put it into
  `update-token.txt` next to `Cargo.toml` (git-ignored) and build; `build.rs` stores it masked. With a token, every
  `https://github.com/<repo>/releases/(latest/download|download/<tag>)/<name>` URL is fetched through the GitHub
  API (release lookup, then the asset with `Accept: application/octet-stream`; the redirect to the storage host
  goes without the token). Without a token those URLs are fetched as before, so a public repo works too.
  `PINGUU_UPDATE_TOKEN` in the environment overrides the built-in token (for tests). `--cli update` prints whether
  a token is built in. A repo needs one commit before a release can be published.
- Checked at start and on **Check again**. Only files whose sha256 differs are downloaded into `update-tmp\`,
  checked for size and sha256, and then (only while the game is not running) swapped in: old file to `.old`, new
  file in, `.old` deleted. Files that were in the previously installed manifest but not in the new one are removed;
  nothing else in `bin\` (for example a `dxgi.dll` mod) and nothing in `cache\`, `data\`, `logs\` is touched. An
  aborted update leaves the old install working and continues next time.
- If `manifest.launcher.sha256` differs from the running exe (and the exe lives in the root), the launcher
  downloads itself, renames the running exe to `pinguu-launcher.exe.old`, moves the new one in, restarts and exits;
  a leftover `.old` is deleted at the next start.
- **Update automatically** (default on) installs at start before anything else; otherwise a banner shows the
  notes and an **Update** button.
- A root holding only `pinguu-launcher.exe` works: the first start downloads everything into `bin\`, asks for the
  game folder (checked for `game_scarlett_master.exe`), then **PLAY**.

### Publisher (owner only)

`pinguu-launcher.exe --publisher` opens **Publish update** (state in `publisher.json`):

1. Source `bin` folder (default `E:\PinguuPort\Launch\bin`) with an editable exclude list (`bench-*.exe`,
   `dxgi.dll`, `menyooStuff/**`, `mfg-unlocker/**`, `RTX*MFG*`, `*.log`, `*.status.json`, `*.ini`, `launch.ps1`,
   `configure.ps1`, `*.off`, `*.pdb`; a pattern without `/` matches the file name), the resulting file list with
   sizes, the launcher exe to ship (default: the running one) and its version.
2. Optional **Ship the shader list** (off by default): ships `created-pipelines.bin`, `created-shaders.bin`,
   `drawn-pipelines.txt`, `quad-pipelines.txt` from `<source>\..\cache\pipelines\` as `seed` files.
   `created-shaders.bin` contains data taken from the game's own shaders.
3. Build number (empty = previous + 1), commit (`git -C E:\PinguuPort\Source rev-parse --short HEAD`, editable),
   notes.
4. Target: **GitHub release** (repo, default `Pinguu-dev/pinguu-updates`, through the authenticated `gh` CLI) or
   **Folder** (for an own web server and for tests).
5. **Create preview** hashes everything, reads the previous manifest and lists new/changed/removed files and the
   upload size. Nothing is published before **Publish** is clicked and confirmed.

GitHub: the previous manifest comes from the latest release; only files whose sha256 is not already in it are
uploaded, as assets named by their sha256 (unchanged files keep their previous absolute URLs). The release
`build-<n>` is created as a draft with the notes, assets are uploaded, `manifest.json` last, then it is published
and marked latest. Folder: `<sha256>` files and `manifest.json` (written last) go into the folder.

### Trying it against a local folder

```
pinguu-launcher.exe --publisher --root D:\pub-test        (target "Folder" = D:\site, then Create preview, Publish)
python -m http.server 8000 --bind 127.0.0.1 --directory D:\site
pinguu-launcher.exe --root D:\client-test                 (Options → Update source: http://127.0.0.1:8000/manifest.json)
```

Or write `{"update_url": "http://127.0.0.1:8000/manifest.json"}` into `D:\client-test\launcher.json` before the
first start.

## Command line

Everything the window does is also there without a window, for scripts and shortcuts. The output goes to stdout,
the exit code is 0 on success.

```text
pinguu-launcher.exe --cli update                 check the update source and install what changed (and the launcher)
pinguu-launcher.exe --cli preload                make every listed pipeline, then record this build as preloaded
pinguu-launcher.exe --cli play                   preload first if this build was not preloaded, then play
pinguu-launcher.exe --cli publish [--yes]        preview a publish with publisher.json; --yes publishes it
    [--folder <dir> | --repo <owner/name>] [--source <bin dir>] [--launcher <exe>] [--notes <text>]
```

`--root <dir>` works with every command. Without `--yes`, `publish` only hashes and prints the preview.

## Tests

`cargo test` covers the `options.ini`/`settings.ini` round trips (comments kept byte for byte), manifest planning,
the seed rule, URL resolving, preload line parsing, launch arguments and environment, glob excludes, the GitHub
publish plan, and an end-to-end run: publish to a folder, serve it from a small `std::net` HTTP server, install into
an empty root, change one file, publish again, and check that only that file is downloaded while unknown files and
`cache\`/`data\`/`logs\` stay untouched.
