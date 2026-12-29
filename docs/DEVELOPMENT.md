# Development

Rust 2024, Windows only. The technology study, the measurements and the roadmap are in [PLAN.md](../PLAN.md).

## Build and check

```sh
cargo build --release                                 # executables in target/release/
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo deny check                                      # optional here, the CI runs it (cargo-deny, rules in deny.toml)
```

If `rublens.exe` is running, Windows refuses to overwrite it ("Access denied"). Rename it before rebuilding: it keeps running under its new name.

## Layout

| Crate | Role |
|---|---|
| `ts-core` | pure logic: fuzzy search, prices, flea fee, selling advice |
| `ts-data` | download and cache of the tarkov.dev data, embedded snapshot, progress from TarkovTracker |
| `ts-config` | settings: default values, validation, `config.toml` file |
| `ts-platform` | game window, language, resolution, processes, game logs, screenshot names |
| `ts-capture` | capture of the game window |
| `ts-vision` | detection of the tooltip, the inspection window and the short name |
| `ts-ocr` | Windows OCR (Windows.Media.Ocr) |
| `ts-input` | hotkeys and mouse reading, without hooks |
| `ts-overlay` | card and panel (Win32, Direct2D, DirectWrite) |
| `ts-scan` | scan pipeline and automatic scan timer |
| `ts-map` | map images as triangles, projection, floors, markers read from the tarkov.dev data |
| `ts-group` | squad: invite code, encrypted messages, relay (ntfy) |
| `ts-update` | manifest, verified download, start of the installer |
| `apps/rublens` | the application; settings window (egui) with `--settings`, ammo chart with `--ammo`, raid map with `--map` |
| `apps/ts-bench` | measurements, diagnostics, icon files |
| `apps/ts-collector` | collection of reference captures |
| `installer` | Inno Setup script and its test |

The dependencies between crates are fixed by `crates/ts-core/tests/architecture.rs`: the test fails when a crate uses a layer it should not, or when a new crate has no layer. `ts-core` and `ts-config` stay free of system, network and window code.

The list of the maps (`crates/ts-map/data/maps.json`: bounds, floors, place names) comes from the tarkov-dev repository. When a map is added or moved, download its `src/data/maps.json`, then run `cargo run -p ts-bench -- maps <file>`. The conditions of the extracts are in `crates/ts-map/data/extracts.json`. The applications already installed download this file from the main branch. The `Extracts` workflow opens an issue when tarkov.dev or the wiki changed. To answer it, correct the file and its `updated` date, set `season_complete` to `true` once the exits of the season are all described, run `python tools/check_extracts.py --reviewed`, then commit both files. A new type of condition needs a new version: the older ones say they cannot read it.

The map images are not in this repository: see [PLAN.md](../PLAN.md), "Raid map and squad".

With `TS_PORTABLE=1`, the programs keep their files in a `data` folder next to the executable, and Rublens uses its own single-instance lock: a development copy runs next to the installed one, without touching its settings.

## Installer

```sh
cargo build --release -p rublens
ISCC.exe /DAppVersion=0.15.0 installer\rublens.iss    # dist\Rublens-Setup.exe
```

`ISCC.exe` is the [Inno Setup](https://jrsoftware.org/isinfo.php) compiler, 6.6 or later. The GitHub Windows images include it.

`installer/test.ps1` installs, updates a running copy, then uninstalls, all silently, and checks each step. The CI runs it. On your machine, test a separate copy, with Rublens closed (`--quit` would close it):

```powershell
ISCC.exe /DAppVersion=0.15.0 "/DAppName=Rublens Test" "/DLock=Local\Rublens-dev" installer\rublens.iss
$env:TS_PORTABLE = 1; installer\test.ps1 -Name "Rublens Test"
```

## Check a rendering without a window

```sh
rublens --preview "Graphics card" card.png     # card of an item with the real prices
rublens --readme-images docs/img               # README images
```

`--readme-images` renders the settings window and the ammo chart off-screen (software rasterization of the egui triangles), and the cards of two items. Nothing is shown on screen: the command can run during a game.

Hidden commands take a full-screen capture of the game, with the application's own reading and placement:

```sh
rublens --scene-preview IN.png X Y OUT.png   # what shows for a cursor at X Y: card of the item, of the inspect window, or price copy
rublens --stash-preview IN.png OUT.png       # prices on the items, with the time of each read
rublens --traders-preview fr IN.png          # levels of the traders, from their list or the page of one of them (fr: language of the game)
```

With `--drawn-at 2560x1440`, the capture is that of a game drawn at this size and stretched to the screen.

`crates/ts-scan/tests/resolutions.rs` reads the same scenes for 12 sizes of game, as is and stretched to 7 sizes of screen, from 720p to 4K and from 4:3 to 21:9.

The images `hover.jpg`, `inspect.jpg`, `offer.jpg` and `stash.jpg` of `docs/img` are crops of their output. Crop out player names and balances before publishing one.

## `ts-bench`

```sh
ts-bench env                          # what is detected: game language, display mode, monitors, HDR, UI scale
ts-bench data                         # downloads or revalidates the prices and prints the timings
ts-bench price "Graphics card"        # flea price, 24 h average, fee, best trader, selling advice
ts-bench search "Salewa flrst ald"    # fuzzy search (simulates an imperfect OCR read)
ts-bench match-bench --noise 0.08     # search robustness against OCR noise
ts-bench snapshot                     # regenerates the embedded data (crates/ts-data/snapshot)
ts-bench log rublens.log              # lists the automatic reads of a log that showed no card
ts-bench icon                         # redraws the application icon and the installer pictures (apps/rublens/assets)
ts-bench detect captures/session_…    # replays the detectors on a capture folder
ts-bench ocr captures/session_…       # compares OCR settings on the detected tooltips and titles
ts-bench scan captures/session_…      # replays the application pipeline with the real cursor position
ts-bench hover shot.png               # random cursor positions in every item: the same item must come out
ts-bench size shot.png                # size the game seems to draw at, on each part of a capture
ts-bench quest shot.png 1000,390      # quest at a point of a full-screen capture, like F7
ts-bench probe                        # what the automatic collection sees (read-only)
```

Common options: `--mode regular|pve|season` and `--lang fr`. By default, the language is the game language, read from `Game.ini`.

## `ts-collector`

```sh
ts-collector --auto    # automatic collection while you play
```

In automatic mode, the tool saves each new tooltip or inspection window as soon as the cursor stops in a game menu. It also saves the full screen from time to time. No key is simulated. Nothing is captured in raid, or when the game is not in the foreground. Settings: section `[collector.auto]` of `config.toml`.

| Key | Capture |
|---|---|
| F7 | tooltip: hover an item, wait for the tooltip, press |
| F8 | inspection window, cursor on it |
| F9 | icon, cursor on the item in the inventory |
| F10 | full screen |

Captures are limited to the game window. Each one produces:
- a PNG;
- a metadata JSON: UI scale, DPI, HDR, language, cursor position, detected elements.

They are stored in `captures/session_<timestamp>/`, with a `manifest.jsonl`. This folder is excluded from the repository: captures can show the player name or the balance.

## Releases and CI

- `.github/workflows/ci.yml`: on each push to `main` and on each pull request, checks the formatting, runs clippy (`-D warnings`), the tests and the installer test, on Windows. A second job checks the dependencies with cargo-deny: known flaws, licenses, sources. It can fail without any change here, when a flaw is published.
- `.github/workflows/release.yml`: on a `vX.Y.Z` tag equal to the version in `Cargo.toml`, it refreshes the price snapshot, tests, builds and tests the installer, then publishes `Rublens-Setup.exe` and `latest.json` in the repository releases.

```sh
# Version in Cargo.toml ([workspace.package]), then:
git tag v0.15.0 && git push origin v0.15.0
```

The application reads `latest.json` from the latest release of the repository to offer updates. The jobs run on the GitHub Windows runners, free for a public repository. No self-hosted runner: a pull request from a fork would run its code on the runner machine.
