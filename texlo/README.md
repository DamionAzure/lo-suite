# texlo

A terminal shell that hosts plugins and shares live state between every terminal you open it in.
Texlo is its own small program; plugins are separate programs that *use* it.

```
 terminal A: `texlo`            terminal B: `texlo instance`
   hub + launcher + shell          shell (joins A's hub)
        └──────────── one hub ──────────┘
               │                │
      networkspace (service)   your own plugin (service or screen)
```

## Architecture

### texlo: crates

![texlo: crates](docs/diagrams/crates.svg)

### texlo: one hub, many programs

![texlo: one hub, many programs](docs/diagrams/hub.svg)

### texlo: where a key is kept

![texlo: where a key is kept](docs/diagrams/storage.svg)

### texlo: a service plugin’s life

![texlo: a service plugin’s life](docs/diagrams/plugin-life.svg)

## Try it
    cargo xtask install-plugins         # build every plugin into ./plugins.d
    cargo run --bin texlo               # start Texlo (this terminal hosts the hub)
    cargo run --bin texlo -- instance   # optional: a second terminal, linked to the first

    texlo> plugins
    texlo> networkspace --use           # a text plugin: its prompt opens inside Texlo
    networkspace< alias web set youtube, google, mysite --infer .com
    networkspace< ping web
    networkspace< exit                  # (or Esc)
    texlo> exit

## Two kinds of plugin (`kind` in `plugin.toml`)
| kind | how it runs | example |
|---|---|---|
| `service` (default) | a background process the launcher keeps alive; `<name> --use` opens its prompt inside Texlo, `<name> <command>` runs one command | `networkspace` |
| `screen` | a full-screen program started on demand in the foreground; Texlo steps aside until you quit it | `cargo xtask new-plugin snake --kind screen` |

Both are ordinary executables that connect to Texlo's hub (`TEXLO_HUB`), so they share state with every
Texlo terminal.

## Where things are saved: plain files, one folder per plugin
Texlo keeps no database. What a plugin saves is a plain file under `./texlo-data` (or `$TEXLO_DATA`), and the
**key hierarchy is the folder tree**:

    key  x/networkspace/alias/web        ->  texlo-data/networkspace/alias/web.txv
    key  x/myplugin/sessions/7/state     ->  texlo-data/myplugin/sessions/7/state.txv     one file per session

* Everything under `x/<plugin>/` is saved, in that plugin's own folder. A plugin that wants per-session
  files simply puts its session id in the key; dropping a session is deleting a folder.
* Everything under **`x/<plugin>/live/`**, and anything outside `x/`, stays in memory and is never written:
  live clocks, command traffic, who is running. (That is why a restarted Texlo never replays a stale session.)
* A `.txv` file is a 13-byte header (magic, codec, revision) followed by the raw value bytes. Writes are
  atomic (temp file + rename), file names are an escaped form of the key (so a key can never point outside the
  data folder and `Web` / `web` cannot collide on case-insensitive disks), and a damaged file reads as missing.

### Seeing and clearing what is saved: `data`
    texlo> data                                # how much room each plugin's saved data uses, biggest first
    texlo> data networkspace                   # that plugin's keys: codec, revision, size
    texlo> data networkspace --by-size         # the same, biggest keys first
    texlo> data networkspace show alias/web    # print one value (JSON is pretty-printed)
    texlo> data networkspace rm alias/web      # delete one key
    texlo> data networkspace clear --yes       # delete everything it saved (without --yes: a preview only)

`data` is a table (keys, size of the data, size on disk, share of the total) with the data folder's path and a
total. "On disk" differs from "data" because every saved key is a file with a 13-byte header and every file takes at
least one disk block: a plugin that keeps a small file per session can use hundreds of times more disk than its
content, and `data` flags that (`! chatty keeps 61 small files: 786 B of data uses 244 KB on disk`). Files in the
folder that are not saved keys (stray, damaged, or added by hand) are counted separately, never hidden. On Unix the
size on disk is the real allocated size; elsewhere it is estimated in 4 KB blocks and says so.

It goes through the hub, so any Texlo terminal manages the same data wherever it was started from. Memory-only
`live/` keys are listed as "memory-only" but never deleted, so clearing a running plugin's data cannot break its
registration or live sessions; the plugin keeps running and simply finds its state empty. Plugins can do the same
with `ClientHandle::list`, `delete` and `delete_prefix`. (Deletions are not pushed to subscribers.)

### Backing up and moving data: `export` / `import`
    texlo> export networkspace backup.json       # one readable JSON file (default name: <plugin>-data.json)
    texlo> import backup.json                    # a preview: what it would add and replace. Changes nothing
    texlo> import backup.json --yes              # do it
    texlo> import backup.json --replace --yes    # also delete saved keys that are not in the file
    texlo> import backup.json --as other --yes   # load it under another plugin name

The file is plain JSON you can open and edit: JSON values stay JSON, text stays text, and binary values are
base64. `export` never overwrites a file unless you add `--force`. `import` checks the whole file before it
writes anything, previews unless you say `--yes`, and only ever writes *saved* data: a file cannot set a plugin's
memory-only `live/` keys (so it cannot change a plugin's prompt or registration), use `..` paths, or exceed the
size limits. `--replace` deletes the extra keys only after everything else was written, so a failure cannot lose
data. Revisions are not exported (an import writes new values). Put paths with spaces in double quotes; the file
is read and written by the terminal you typed the command in, wherever it was started from.

## Crates
| crate | role |
|---|---|
| `texlo-reg` | the plain-file store described above; values are opaque bytes + a codec |
| `texlo-core` | binary wire protocol (64-byte header), the hub, the client, the plugin convention, data export/import. Plain threads, no async runtime |
| `texlo-ui` | ratatui layer: `Panel`, the run loop (repaints only on change; hands the terminal to screen plugins), `ShellPanel` |
| `texlo-x` | the plugin launcher (find, start, supervise, stop) and the `plugin.toml` reader |
| `crates/texlo` | the `texlo` program |
| `xtask` | `install-plugins`, `new-plugin`, `check-templates` |
| `plugins/networkspace` | reference *service* plugin: alias groups of hosts, ping them all at once |

## Writing a plugin: start from a template
    cargo xtask new-plugin weather                    # a text plugin (kind = service)
    cargo xtask new-plugin snake --kind screen        # a full-screen plugin
    cargo xtask install-plugins && cargo run --bin texlo
    texlo> weather --use

The generated plugin builds, has passing tests, installs, and works in Texlo as it is. Edit
`plugins/<name>/src/lib.rs` (`handle` for a service, `App` for a screen). Every folder under `plugins/` is a
workspace member automatically. After changing a template run `cargo xtask check-templates`.

## The plugin folder
One folder per plugin under `plugins.d/` (or `$TEXLO_PLUGINS`): `plugin.toml` plus the executable.

    name        = "networkspace"
    version     = "0.1.0"
    protocol    = 1                  # texlo wire protocol it was built for
    kind        = "service"          # or "screen"
    exec        = "networkspace"     # relative to this folder (".exe" auto-added on Windows)
    package     = "texlo-networkspace"   # only for `cargo xtask`: which crate to build
    description = "one line for the `plugins` command"    # optional
    args        = []                 # optional extra arguments
    restart     = "on-failure"       # service only: never | on-failure | always
    autostart   = true               # service only

`plugin.toml` is read by a small built-in parser, not a TOML library. It accepts the part of TOML a manifest
uses: comments, `key = value`, `"..."` and `'...'` strings, whole numbers, `true`/`false`, lists of those
(they may span lines), and the `[env]` table; Windows line endings and a leading byte-order mark are fine.
Anything else, and any misspelled key, is refused with a line number and a message
(`line 4: unknown key "autostrat"`). Its tests compare it with the real `toml` crate on tens of thousands of
generated and randomly damaged manifests.

The launcher refuses a plugin built for another `protocol` with a clear message, keeps `exec` inside the plugin
folder, restarts crashed services with backoff (and gives up on crash loops), sends their output to
`plugins.d/.logs/<name>.log`, and stops them all when Texlo exits. Each plugin gets `TEXLO_HUB`,
`TEXLO_PLUGIN` and `TEXLO_PLUGIN_DIR`. Trust model: a plugin is a normal program; the OS does not sandbox it.

**Service plugins** announce themselves once (`texlo_core::plugin::announce`), subscribe to their command key,
and answer with `plugin::reply` (about 30 lines: `plugins/networkspace/src/bin/networkspace.rs`).
**Screen plugins** need nothing special: read `TEXLO_HUB`, join with `texlo_core::client::Client`, draw your own
TUI (start from `cargo xtask new-plugin <name> --kind screen`).

**Keep your shared state under `x/<your-plugin>/`**, and put anything that is only about "right now" under
`x/<your-plugin>/live/`. Two programs that shared one key prefix with different data layouts would feed each other garbage; separate
prefixes prevent that.

## Wire protocol
Binary: a fixed **64-byte header** (one cache line), then key and value bytes; layout in
`crates/texlo-core/src/wire.rs`. The messages are get, set, subscribe, list and delete (list and delete were added
without changing the frame version, so older clients keep working). JSON is the by-eye view of the same messages, not a second protocol:

    TEXLO_TRACE=1 cargo run --bin texlo
    [texlo hub→subscribers] {"t":"changed","key":"x/..","value":{"codec":"json","data":5},"rev":2,"by":1}

Benchmark: `cargo run --release -p texlo-core --example wire_bench`.

## How big is it?
Measured on a 1-core Linux sandbox (a normal machine builds faster; the ratios are what matter):

| | before the slimming | now |
|---|---|---|
| crates the `texlo` program pulls in | 103 | 82 (`ratatui` + `crossterm` are about 60 of them) |
| crates a plugin like `networkspace` pulls in | 37 | 18 |
| clean release build, `texlo` + `networkspace` | 226 s | 75 s |
| binaries | 4.8 MB + 1.5 MB | 1.8 MB + 1.0 MB |
| memory, host + 1 terminal + 1 plugin | 14.1 MB | 10.3 MB |
| idle terminal output / CPU | ~650 B/s / 0.5% | 0 B/s / 0.17% |

## Tests
    cargo test --workspace
    FUZZ_SEED=7 cargo test -p texlo-x --test manifest_vs_toml    # the manifest parser against the real toml crate, another seed
