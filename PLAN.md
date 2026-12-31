# Rublens: technical study and plan

> Target: Windows 10/11 x64, Escape from Tarkov **1.3.5.0** (Unity 6, DX12, RenderStack, released on 2026-11-24).
> Main feature: instantly know the price of an item (recent flea price, 24 h average, best trader) from its **icon**, its **hover tooltip** or its **inspection window**.

---

## 1. What we learn from RatScanner (v3.10.3 / v4.0.0-beta)

**Current stack:** C# .NET 11, WPF, **Blazor WebView (WebView2) + MudBlazor** for the UI, WinForms as well, the in-house library **RatEye** (OpenCvSharp4 for template matching + Tesseract for OCR) and RatStash (item database).

| Finding | Technical cause | What we do differently |
|---|---|---|
| Heavy (RAM, startup) | .NET runtime + WPF + WinForms + **a full Chromium (WebView2)** to show a few numbers | Native binary without a runtime, native UI |
| WebView2 crashes (#785, #699, #694, #677) | Depends on the WebView2 runtime installed on the machine | No WebView |
| Crash at first start without a cache (#722, #790, #819, #897) | Data fetched online at startup, no fallback | Data snapshot **embedded in the binary** plus a disk cache: the app always starts |
| Stutter and CPU load during auto-scan (#595) | **Synchronous** mouse hook that blocks input | `RegisterHotKey` + Raw Input, no blocking hook |
| Zero-width rectangles, "Parameter is not valid" (#896, #770, #727) | Fragile region computations with `System.Drawing` | Validated and bounded geometry, tests on real captures |
| Tooltip offset in 4K, broken DSR (#709, #642) | Poor handling of DPI and scale | Per-Monitor DPI v2, UI scale derived from the game resolution |
| Name scan fails on light backgrounds (#660) | Fixed threshold before Tesseract | Adaptive preprocessing and a more robust OCR |
| Keys and shared icons poorly recognized, wrong results at the top of the stash | Pixel-by-pixel template matching, sensitive to lighting | Recognition by **embedding** + reading of the short name shown on the icon |

**To keep:** the 100 % external approach (screen capture, no memory reading), the tarkov.dev data, the two modes (name and icon).

### What about Blitz?
From memory, Blitz.gg offered a **hover + key** price check in its app, without opening the inspection. I could not confirm through research when or why the Tarkov module disappeared. Their UX idea remains the smoothest: hover the item, the game's native tooltip shows its full name, and we read it. Tarkov Pilot and Tarkov Bazaar (Overwolf) do the same. **We make it our main mode** (see §3).

---

## 2. Performance targets (to validate in phase 0)

| Indicator | Target |
|---|---|
| Idle CPU | ≈ 0 % (no capture loop, everything is triggered on demand) |
| Idle RAM | < 50 MB (< 100 MB with the icon model loaded) |
| Key → overlay latency, text mode | < 100 ms |
| Key → overlay latency, icon mode | < 150 ms |
| Distribution | installer without administrator rights, one exe of ~10-20 MB, nothing else to install |
| Startup | < 1 s, works offline with the last known prices |

---

## 3. Detection modes

1. **Hover tooltip + key** (main mode, inspired by Blitz): the player hovers an item and presses a key. We capture a small region around the cursor, read the name by OCR and compare it with the dictionary of item names. No extra click, and it also works for weapons (base price).
2. **Inspection window**: key or click when the inspection is open. We locate the window header near the cursor (close button and title bar), then OCR the title.
3. **Icon**: modifier + click, or key, on an inventory item. We crop the cell, then combine:
   - the **size in cells** (filter: the API gives the `width`/`height` of each item);
   - the **OCR of the short name** printed at the top right of each icon (solves the case of keys);
   - a **visual similarity** by embedding, compared with the official icons (`gridImageLink`).

**Key point:** the vocabulary is closed (~4,000 items). We do not need a perfect OCR, only a "good enough" OCR followed by **fuzzy matching** (Jaro-Winkler / Levenshtein + trigram index) on the names and short names, in the game language. We show a confidence score, and when in doubt we offer the 2-3 best candidates.

---

## 4. Technology comparison

### 4.1 Language

| Option | + | − | Verdict |
|---|---|---|---|
| **Rust** | Native binary without a runtime, minimal RAM, no GC (stable latency), official Microsoft `windows` crate (Win32 + WinRT: OCR, capture, DPI), ML ecosystem (`ort`, `tract`) | Learning curve, slower compilation, UI less mature than in C# | ✅ **Recommended** |
| C# / .NET 9-11 | Very productive, trivial WinRT access, it is the RatScanner stack | Runtime ~60-80 MB of RAM, WPF incompatible with NativeAOT, reproduces the "heavy" profile | ❌ |
| C++ (Win32 + Dear ImGui / Direct2D) | The lightest possible, full control | Memory safety, painful tooling (deps, build), less productive | ⚠️ too costly to maintain |
| Python (OpenCV, PyQt) | Very fast prototyping | Heavy distribution (PyInstaller 100+ MB), slow, GIL | Only for the test bench and ML training |
| TS + Tauri / Electron / Overwolf | Modern and easy web UI | WebView2/Chromium (exactly what breaks RatScanner), 100-300 MB of RAM, click-through overlay is unreliable | ❌ |

### 4.2 Screen capture

| Option | + | − | Verdict |
|---|---|---|---|
| **DXGI Desktop Duplication** | GPU, fast, captures the whole composed desktop (game in borderless), no yellow border | One session to keep open per monitor, to recreate when the mode changes | ✅ main (crate `windows-capture`) |
| Windows.Graphics.Capture (WGC) | Modern API, can target a specific window | Designed for continuous streaming, yellow border on Win10 (can be disabled on Win11) | Alternative |
| GDI `BitBlt` | Trivial, no session | Slow on large regions, sometimes black or stale with DX12/HDR | Last-resort fallback |

In all cases we capture only **a small region** around the cursor, **once per scan**. **HDR** must be handled (FP16 frames, conversion to sRGB). In exclusive fullscreen the overlay cannot show on top: **Borderless/Windowed** is required (same constraint as RatScanner).

### 4.3 OCR (tooltip, inspection, short name)

| Option | Size | + | − | Verdict |
|---|---|---|---|---|
| **Windows.Media.Ocr** (built into Windows) | 0 MB | Free, fast, no dependency, multilingual (Windows language packs) | Weaker on small text and on the condensed Bender font | ✅ first choice, to measure |
| **PaddleOCR (PP-OCR mobile) via ONNX** | ~10-15 MB + ONNX runtime | Very accurate, robust to light backgrounds, fast on CPU | Adds ONNX Runtime, detection/recognition pipeline to integrate | ✅ plan B if WinOCR is not enough |
| Tesseract | ~30 MB + data | Bender model already trained by RatScanner | Slow, sensitive to preprocessing (see #660) | ❌ |
| Small in-house CRNN trained on Bender | ~1-3 MB | Ultra light and specialized | Needs a dataset and training | Option for later |

### 4.4 Icon recognition

| Option | + | − | Verdict |
|---|---|---|---|
| OpenCV template matching (RatScanner) | Simple, no training | Sensitive to scale and lighting, slow on thousands of templates, confuses shared icons | ❌ |
| Perceptual hash / color histogram | Very fast, tiny | Not discriminating enough on its own | ✅ to quickly re-rank the candidates |
| **CNN embedding (MobileNetV3 / EfficientNet-Lite) + nearest neighbor** | Robust to background, lighting and small rendering changes (Unity 6), ~5-15 ms CPU, ~4 MB index | Needs fine-tuning (metric learning) on icons **composited synthetically** on a stash background (grid, rarity, durability, quantity, FIR check mark) | ✅ **recommended** |
| **+ OCR of the short name** on the icon | Removes ambiguities (keys, variants) | Tiny text, needs a ×3 upscale before the OCR | ✅ as a complement |

ML runtime: **`ort` (ONNX Runtime)**, loaded dynamically, CPU by default and DirectML as an option. Lighter alternatives: `tract` (100 % Rust, no DLL), or Windows ML built into Windows. The model is loaded **only at the first icon scan**.

> ⚠️ 1.3.5 (Unity 6 + RenderStack) may have changed the rendering of icons and text: any model or template older than the patch is suspect. The tarkov.dev images are regenerated from the game. We build the index from them and rebuild it if their hash changes.

### 4.5 Interface (overlay + settings)

| Option | + | − | Verdict |
|---|---|---|---|
| **egui / eframe** (glow backend) | Transparent, click-through window, always on top and out of the taskbar (`with_transparent`, `with_mouse_passthrough`, `with_always_on_top`, `with_taskbar(false)`), multiple windows in one process, redraw on demand, very productive | "Tool" look by default (needs a real theme), text rendering slightly less sharp than DirectWrite | ✅ **recommended to start** |
| Slint | Modern and polished rendering out of the box, declarative, light | Click-through and overlay less direct (through winit), license terms to respect (royalty-free with attribution) | Serious alternative |
| Win32 layered + Direct2D/DirectWrite | The lightest and sharpest possible, full control | Much more code (layout, animations) | Plan B for the overlay card alone if egui disappoints |
| Tauri / WebView2 | Web UI | See §1 | ❌ |

Architecture: the overlay card sits behind an `OverlayRenderer` trait, so that we can switch from egui to Direct2D without touching the rest. Overlay window: `WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST`. It **never takes the focus** from the game.

### 4.6 Input

- Keyboard: `RegisterHotKey` (no hook).
- Mouse (click mode): **Raw Input** (`RIDEV_INPUTSINK`), passive reading. No synchronous `WH_MOUSE_LL`, which fixes #595.

### 4.7 Data: we reuse the RatScanner approach and fix its flaws

**What RatScanner does (`TarkovDevAPI.cs`), and what we keep:**
- It uses the **static JSON dumps** `https://json.tarkov.dev/{regular|pve|pvp-season}/{items|traders|tasks|hideout|maps}` rather than GraphQL queries. One request per dataset is enough, and the CDN caches it.
- Translations come from a separate file `…/{endpoint}_{lang}` (e.g. `items_fr`), applied on top of the base data. 16 languages: cs, de, en, es, fr, hu, it, ja, ko, pl, pt, ro, ru, sk, tr, zh.
- At startup, it loads the disk cache **marked as expired**, shows the data at once, then refreshes in the background (stale-while-revalidate).
- Two identical simultaneous requests become a single one (single-flight, `PendingRequests`).
- On a network failure, it keeps the old data and retries 30 s later, without hammering the server.
- Caches are separated by language and by game mode (`items_{lang}_{mode}`).

**What we fix** (measured on 2026-12-19: `items` weighs 17.3 MB raw, 1.8 MB gzipped, downloaded in 0.18 s):

| RatScanner flaw | Our version |
|---|---|
| Items TTL of **1 h**: the "recent flea price" can be 1 h late | Price refresh every ~5 min (configurable) through an **ETag conditional GET**: the server returns `ETag` and `Last-Modified`, and `If-None-Match` does return a **304**, so it costs almost nothing when nothing has changed |
| First launch without a cache: blocking `.Wait()`, then a crash without network (#722, #790, #897) | **Snapshot embedded in the exe**: we never start without data |
| 17 MB JSON parsed into a DOM (`JObject`) then converted again, huge memory peak (they even force a LOH compaction) | **Streaming** deserialization (serde) into typed structs that keep only the useful fields |
| Translations fetched synchronously (`.GetAwaiter().GetResult()`) in the middle of async code | Everything is async, base data and translations are fetched in parallel |
| `GetItems()` **copies the whole array** (~4,000 items) on each call, then searches linearly by id | **Immutable snapshot** shared (`Arc`), swapped in one go after each refresh (`ArcSwap`): reads never copy. `HashMap<id, Item>` index and fuzzy search index rebuilt off the main thread |
| Trader avatars loaded from a remote URL when the overlay is shown | All images (traders, icons) in the disk cache, **decoded in memory at startup** |

**Fields used** (present in the tarkov.dev schema): `id name shortName width height types lastLowPrice avg24hPrice low24hPrice changeLast48hPercent lastOfferCount updated sellFor{vendor price currency priceRUB} gridImageLink backgroundColor`.

- **Display:** recent flea price (`lastLowPrice`), 24 h average, 48 h trend, best trader (max of `sellFor` excluding the flea), ₽ per slot, flea fee (local formula), net flea profit vs trader, "cannot be sold on the flea" badge (`noFlea`).
- **History** (`historicalPrices`): through GraphQL, on demand only (v2).
- The data source is isolated behind a `PriceSource` trait: the provider can change without touching the rest.

### 4.8 Inspection scan latency: where RatScanner's latency comes from

**It is not an API cache problem.** Prices are already in memory at scan time, and no network request is made. The latency comes from the processing pipeline, fully synchronous, in this order (read in `RatScannerMain.NameScan`, then RatEye `Inspection.cs`):

| # | Step | Problem | Cost (estimate, not measured) |
|---|---|---|---|
| 1 | Triggered on the click **release** (KeyUp), through a low-level hook | Waits for the end of the click | ~0-100 ms depending on the click |
| 2 | Fixed **`Thread.Sleep(50)`** "to let the game UI update" | Blind wait, even when the UI is already ready | **50 ms guaranteed** |
| 3 | GDI capture `CopyFromScreen` | OK on a small region | ~2-10 ms |
| 4 | Search for the magnifier by template matching (2 orientations) | OK | ~2-10 ms |
| 5 | Title **upscaled to 4K scale** (×2 in 1080p), fixed threshold 120, then **Tesseract LSTM** | Tesseract is slow, and the cost grows with the width of the upscaled image | **~50-200 ms** |
| 5b | **1st scan of the session**: lazy initialization of Tesseract (loading the traineddata) | The first scan is much slower | +several hundred ms |
| 6 | Matching: `items.Aggregate(...)` computes **2 Levenshtein distances and 2 transliterations per item**, over ~4,000 items, with allocations each time | Brute force, ~8,000 distances per scan | ~10-40 ms |
| 7 | `GetItems()` copies the array, then searches linearly by id | Waste | <1 ms |
| 8 | Overlay: `Dispatcher.BeginInvoke`, `Show()` of the WPF window, Blazor re-render, IPC to WebView2, then Chromium layout, paint and composition | A whole browser stack for a few numbers | **~30-100 ms** |
| 8b | Trader avatar loaded from a remote URL | Visible "pop" after display, when the image is not in the HTTP cache | variable |

Cumulative order of magnitude: **~150-400 ms**, and much more at the first scan. This is the "mini latency" that players feel.

**What we do instead** (target budget: < 100 ms between the click and the overlay):
1. Trigger on the **press** (Raw Input), not on the release.
2. No fixed sleep: **repeated capture every ~8 ms** of the small region until the window is detected (timeout ~200 ms). Processing starts as soon as it is ready.
3. OCR on the title at **its native size** (upscale only if the bench shows that it helps), with **adaptive thresholding** (Otsu) rather than a fixed threshold.
4. **Warm-up at startup**: OCR engine initialized, one dry inference, icon model loaded in the background. The first scan is as fast as the next ones.
5. Matching: names are **normalized only once** at load time (lowercase, accents removed, transliteration), then indexed by trigrams. We get ~20 candidates and compute Levenshtein only on them, which takes a few microseconds instead of tens of ms.
6. Overlay **created at startup and never destroyed**: we move it and make it visible, with native rendering and no browser. All images are already decoded in memory.
7. **Instrumentation**: each step is timed (`tracing`) and visible in a debug overlay that can be turned on. We measure the latency instead of guessing it.

### 4.9 Distribution
Installer for the current user (see "Installed application"), update through GitHub releases, icon in the notification area. Code signing to plan (otherwise SmartScreen warns).

---

## 5. Chosen stack (proposal)

```
Rust (2024 edition), workspace:
├─ config/      typed settings (TOML), default values, validation, hot reload, autodetection
├─ core/        models, per-locale normalization, fuzzy matching, prices and fees (no Windows dependency → testable)
├─ data/        json.tarkov.dev client (ETag, single-flight, stale-while-revalidate), disk cache, embedded snapshot
├─ capture/     DXGI Duplication (windows-capture) + BitBlt fallback, HDR → sRGB
├─ vision/      OCR (Windows.Media.Ocr through the `windows` crate), grid/tooltip geometry, embeddings (ort)
├─ input/       RegisterHotKey + Raw Input
├─ ui/          egui: overlay card + settings window + notification icon
└─ bench/       CLI: replays a capture dataset, measures the accuracy and latency of each method
tools/ (Python) training and ONNX export of the embedding model, generation of synthetic data
```

---

## 6. Roadmap

### Phase 0: measure before coding (essential)
1. Build a **1.3.5 capture dataset** on your setup: tooltips, inspection windows, stash (lit top, containers, light backgrounds in raid), at your resolution and, if possible, in 1440p and 4K, and in **several game languages** (at least one Latin-script language, Russian and one CJK language) to validate multilingual OCR. Also measure RatScanner's latency on the same cases, as a baseline.
2. Write the `bench` CLI, compare **WinOCR vs PaddleOCR** on tooltips and titles, and measure the DXGI capture latency.
3. Icon prototype: pretrained embedding baseline without fine-tuning + OCR of the short name, to see the raw accuracy.
4. **Decision backed by numbers** on the OCR and the icon method.

### Phase 1: "price on hover" MVP
Data and cache, hotkey, tooltip and inspection modes, overlay card (name, recent flea price, average, best trader, ₽/slot), PvP/PvE switch, notification icon.

### Phase 2: icon scan
Grid detection, embedding fine-tuning on synthetic data, fusion with the OCR of the short name, display of the candidates when in doubt.

### Phase 3: polish
Settings window (keys, overlay position and opacity, displayed fields), polished theme and light animations, multilingual support, automatic update, price history.

### Later (optional)
Total value of a selection.

---

## 7. Risks

| Risk | Mitigation |
|---|---|
| **Ban** | 100 % external: screen capture only, no memory reading, no injection or DirectX hook. A simple topmost window, like RatScanner for 5 years |
| UI change after a patch | Everything goes through the dataset and the `bench`: we replay, measure and recalibrate |
| Dependency on tarkov.dev | Cache plus snapshot; the client is isolated behind a trait so that the source can change |
| HDR, multiple monitors, DSR, Windows scaling | Cases covered in the test dataset from phase 0 |

---

## 8. Configuration: everything that varies by player is a setting

Architecture rule: **no environment value is hard-coded**. Each setting has a sensible default value, is autodetected when possible, can be overridden in the settings, and takes effect **without a restart**.

| Setting | Values | Default / autodetection | Modules involved |
|---|---|---|---|
| **Game language** | The 16 tarkov.dev languages | Windows language, or read from the game config if it can be found reliably | `data` (`items_{lang}` file), `vision` (choice of OCR engine and model by script: Latin, Cyrillic, CJK), `core` (normalization: accents, transliteration) |
| Interface language | Independent of the game language | Windows language | `ui` (i18n through Fluent files) |
| Game mode | PvP (`regular`) / PvE (`pve`) / PvP Seasonal (`pvp-season`) | Manual switch by hotkey, autodetection through the game logs in v2 (RatScanner already does it) | `data` (separate cache per mode) |
| Resolution, DPI, game monitor | — | Autodetected from the game window, **recomputed when it changes** (RatScanner does not do it, see #890) | `capture`, `vision` (UI scale) |
| HDR | — | Autodetected on the game monitor | `capture` (FP16 → sRGB conversion) |
| Hotkeys and scan modes | Hover + key, inspection, icon; each can be turned on or off | All three modes on, with default keys | `input` |
| Overlay | Position, opacity, display duration, displayed fields | "Compact" preset | `ui` |
| Price refresh | Interval | 5 min | `data` |

Implementation: a `Settings` struct (serde + TOML) validated at load time. Each module receives **only the part that concerns it** (injection), and subscribes to its changes. Example: changing the language reloads the translation file, changes the OCR engine and rebuilds the search index, without a restart.

## 9. Product decisions
- **V1 = prices only** (decided on 2026-12-19). No quests, hideout, maps or TarkovTracker. We download only `items` and `traders`. Quests and hideout will come in v2. The `PriceSource` traits and the data stay generic enough to add them without a redesign.

## 10. Progress (2026-12-19)

Done: the foundation (steps 1 to 4), phase 0 (real captures, OCR) and the phase 1 MVP. 110 tests, clippy without warnings.

| Crate / tool | Content |
|---|---|
| `ts-core` | model, languages (16), normalization (accents, Cyrillic homoglyphs), trigram index + Levenshtein, flea fee (exact port of tarkov-api), price summary |
| `ts-config` | validated `config.toml`, quarantine of a corrupted file, hot reload, hotkeys, file locations |
| `ts-platform` | Per-Monitor V2 DPI, monitors + HDR, game window, **reading of `Game.ini` / `Graphics.ini`** (language, display mode and resolution detected without asking anything) |
| `ts-capture` | `ScreenCapturer` trait + GDI (DXGI will come later) |
| `ts-input` | `RegisterHotKey` on a dedicated thread, no hook |
| `ts-data` | disk cache + ETag, *single-flight*, offline fallback, embedded snapshot, refresh service with backoff |
| `ts-collector` | collection of the phase 0 dataset (PNG + JSON + `manifest.jsonl`) |
| `ts-bench` | `env`, `data`, `search`, `price`, `match-bench`, `snapshot` |

Real measurements (3440×1440, Release):
- Data, 1st launch: 1.5 s (items 1.05 s). Later launches: local catalog in **45 ms**, then ETag revalidation (4 × 304) in 156 ms. Cache: 730 KB.
- Offline, fresh install: 5,462 items available in 52 ms thanks to the snapshot (1.5 MB, English, PvP + PvE).
- Fuzzy search: 16 to 30 µs per query. With synthetic OCR noise of 8 % per character: **97 to 98.5 % correct results in top 1**, 99 to 99.7 % in top 3 (en, fr, ru, ja). p99 < 0.4 ms.
- GDI capture of a tooltip region (1467×533) in DX12 borderless: 30 to 40 ms. It works, but it justifies the move to DXGI.
- Executables: `ts-collector` 1.1 MB; `ts-bench` 3.6 MB with the snapshot. Native Windows TLS (SChannel), no embedded crypto.

Lessons:
- The remaining failures all come from items **whose names differ only by a variant** ("… Default", color in parentheses, presets). OCR alone cannot tell them apart when the name is truncated. The item size (cells) or the icon will have to break the tie.
- A partial query ("Аптечка Salewa") favors short names. To fix with a word overlap score if the real captures show the problem.
- Language fallback: the catalog reports the language **actually** loaded, which triggers the download of the right language.

### First real captures (2026-12-19, 3440×1440, English)

Observations on 32 captures made with `ts-collector`, which change the plan for the better:
- **1.3.5 tooltip**: pure black frame (0,0,0), exact gray border (82,89,90) one pixel wide, **full** name in white. It is anchored to the cursor: +13 px to the right, −65 px above, 53 px high in 1440p, i.e. ~+10 / −49 / 40 px in 1080p. The hover mode therefore only needs a strip of about 600×60 px above the cursor, on a plain black background: the ideal case for OCR.
- **Inspection window**: title bar of an exact color (25,27,27), ~20 px high in 1080p, with a magnifier, the full name and a dark red close button. Several windows can stack in a cascade. Below the title are the **category** ("Weapon parts & mods > Gear mods > Magazines") and the **weight**, two hints to tell namesakes apart.
- **Ultrawide**: the interface is centered in a 16:9 region (2560 px wide in 1440p). The scale = min(w/1920, h/1080) is confirmed.
- The system cursor does not appear in GDI captures, and the game hides it in raid. This tells whether a menu is open without any image analysis.

`ts-vision` (new) finds these elements from their exact colors, centralized in `UiTheme` to adapt to a future patch or to HDR:
- tooltip: 0.1 to 0.6 ms;
- inspection windows: 1 to 9 ms on a full screen, by finding the red button, or the magnifier when the button is out of frame;
- on the 32 captures: 9 tooltips and 25 windows found, no false detection. The regression tests use crops of these captures.

Fixed: when the cursor was near the top of the screen, a capture could spill onto the neighboring monitor. All captures are now limited to the game window.

Automatic collection (`ts-collector --auto`): as soon as the cursor stops in a menu, the region around it is analyzed. Each new tooltip or inspection window is saved, and the full screen at most every 90 s if it has changed. There is no key simulation and no hook. Nothing is captured in raid or outside the game.

### OCR: first results (Windows.Media.Ocr, 34 real regions)

`ts-bench ocr` crops each detected tooltip or title, prepares it (grayscale, inversion, margin, upscale), reads it, then looks up the name in the catalog:

| Region | Setting | OCR time (median) | Right item |
|---|---|---|---|
| Tooltips (9) | no upscale | ~1.5 ms | 9/9 |
| Inspection titles (25) | upscaled ×2 | ~4 ms | 24/25 |

Notes:
- The PC only has the **French** OCR module, which still reads English names correctly (Latin alphabet).
- The game font slashes the zero, which is read as "@". `ts_ocr::clean_text` fixes it.
- The only error comes from a title cut by the edge of the capture ("…und magazine"), with a low score (0.54) that will be flagged as uncertain. To do: flag cut titles and then search on the end of the name.
- Estimated full pipeline for the hover mode: capture of a small strip, detection (< 1 ms), OCR (1 to 3 ms) and search (< 0.1 ms), i.e. about **15 ms in total**, to confirm with DXGI. The estimate for RatScanner was 150 to 400 ms.

**Decision**: Windows.Media.Ocr for V1, with an `auto` module that takes the game language, otherwise the Windows languages. PaddleOCR (ONNX) remains plan B for languages without a Windows module (missing Cyrillic or CJK), but it is not needed for the Latin alphabet. Its comparison is postponed: nothing today justifies embedding ~25 MB of runtime and models.

### Phase 1: "price on hover" MVP (2026-12-19)

The `rublens` application works end to end: key → capture → locate → OCR → item → price card.

| Component | Content |
|---|---|
| `ts-scan` | pipeline independent of the interface: regions relative to the cursor (`ScanGeometry`), tooltip then inspection window (or the reverse) with a single key, reuse of the capture when it covers both regions, choice of the front window in a cascade, cut titles flagged. Confidence policy (`MatchPolicy`): score, gap with another name, partial read of a cut title; exact namesakes are not an ambiguity. OCR engine chosen by the game language, with a clear message if the Windows language module is missing |
| `ts-overlay` | card in a *layered* window (per-pixel alpha), drawn with Direct2D/DirectWrite **in software rendering**, transparent to clicks, never activated, out of the taskbar; automatic placement (above the tooltip, otherwise right, left, below); hidden after a delay or when the cursor moves away; notification icon drawn on the fly with its menu, recreated if Explorer restarts |
| `rublens` | single loop without locks; hotkeys registered **only when the game is in the foreground**; settings reloaded live (language, mode, hotkeys, opacity…); French/English texts; log file; single instance; `--check` (diagnostics) and `--preview` (off-screen rendering) |

**Revised choice: no egui for the card.** The card is too simple to justify a UI engine. Above all, egui/winit makes it hard to guarantee that showing the window never steals the focus from the game (`ShowWindow` activates the window by default). In direct Win32 this is guaranteed (`WS_EX_NOACTIVATE`, `SWP_NOACTIVATE`), with no dependency and in a few hundred lines. egui remains an option for the future settings window (phase 3), in a separate process if needed.

Measurements (release, 3440×1440):
- Replay of the application pipeline on the 32 real captures (`ts-bench scan`), with the real cursor position: 19 reads, all of them the right item, 18 of them certain. The only uncertain one is a title that is really cut ("-RIKE Ballistic helmet…"), still correctly identified. The 13 other captures contain neither a tooltip nor a window. Median: **4.5 ms** excluding screen capture (tooltip ~2 ms, inspection title 6 to 9 ms).
- Idle application: **34 MB** of private memory, 13 threads, 0.1 s of CPU at startup then 0. Software Direct2D rendering brought memory down from 80 to 34 MB, because no device is opened on the game's GPU.
- Executable: 4.0 MB, embedded data included.
- The card is visible only for a few seconds after a scan. The rest of the time, no window covers the game, which keeps its optimal presentation mode.

To validate in game: the GDI capture time in real conditions, which remains the slowest step (6 to 40 ms measured), and how the card placement feels.

Next steps: DXGI capture; cut titles (recapture the bar over its full width); telling namesakes apart by the category and weight shown in the inspection window; phase 2 (icons).

### Quick read, automatic scan, panel, settings (2026-12-19)

Feedback after the first in-game session: F4 is fine, but an automatic mode is needed, as well as a read that does not wait for the tooltip (like RatScanner's Shift+click), usable in fast play. A card attached to the inspection window, a fixed panel and a settings window are also needed.

| Component | Content |
|---|---|
| `ts-vision::cell` | finds the item cell under the cursor: gray-blue grid borders, width a multiple of 63 × scale. Then locates the short name at the top right (white text with a black outline), stopping at the colored tags placed to its left |
| `ts-scan` | `Cell` target and `Quick` scan; separate `locate` and `read` steps, so that the automatic scan does not re-read a name already seen (fingerprint of the text rectangle); `identify_short`: search on the short names, tie-break by the item size in cells, tolerance to the font confusions (0/O, 1/I, 5/S); `auto::Dwell`: when to read (stillness, attempts, check, giving up), pure and tested logic |
| `ts-input` | mouse hotkeys (`Shift+MouseLeft`…) polled with `GetAsyncKeyState` every 8 ms: no hook and no Raw Input, the click is never consumed |
| `ts-overlay` | configurable placement side, including "beside" (the side with the most room, aligned at the top) for the inspection window; the card follows the item (hidden when the cursor leaves it); **fixed panel**: *layered* window that is never activated, transparent to clicks once locked, otherwise draggable with the mouse (`HTCAPTION`), position saved as fractions of the screen; message from another instance (`WM_APP+3`) |
| `rublens --settings` | egui/eframe settings window (OpenGL rendering), **separate process** started from the icon. It shows a full-size preview, drawn by the card engine, and a map of the screen where the panel can be dragged. It saves automatically (validation, atomic write) then notifies the application, which applies the change at once. Single instance, tested off-screen (`Context::run_ui`) |

Measurements (`ts-bench cells` on 3 real inventory captures, 3440×1440): 50 cells found, 21 certain names, all correct. Median **4.6 ms** per read, excluding capture (10 to 16 ms for 340×340 px). The failures are cells covered by a tooltip, tagged containers or empty areas. In automatic mode, only certain reads are shown.

The executable grows from 4 to 8.9 MB (egui), but the in-game application never initializes egui: its memory does not change.

Points to watch in game: in Tarkov, Shift+click also moves the item. The capture happens within 8 ms of the press, usually before the game redraws (otherwise the hotkey can be changed). Container tags are sometimes read along with the name.

### Selling advice: flea or trader (2026-12-19)

The card starts with a "Sell: Flea / <trader>" line with the difference. `ts_core::pricing::advise` is pure and tested logic. The flea is advised only if its net gain (fee deducted) beats the best trader by at least `sell.min_gain_percent` % (10 by default) and by at least `sell.min_gain_rub` ₽ (0 by default). A listing costs time and a slot, and the price can drop. The flea price used is configurable (`last`, `average`, `lowest`). The fee uses the tarkov.dev formula with the API rates. The level 3 intelligence center discount becomes a setting (`fees.intel_center_discount_percent`, 30 by default). Distinct reasons: enough gain, below the percentage, below the amount, trader pays more, banned from the flea, no flea price, no trader.

On real prices, the fee sometimes reverses the decision. Example: the LEDX, 563,333 ₽ on the flea, brings 478,113 ₽ net, against 494,700 ₽ at Therapist.

### Stable card, updates, repositories, documentation (2026-12-19)

**Stable card.** In game, the card moved when the tooltip appeared afterwards. The automatic scan now remembers the item shown. The rules:
- a new read of the same item only updates its fingerprint, without redrawing or moving the card;
- a transient read failure (tooltip covering the name) keeps the card for 1.2 s;
- a pressed mouse button pauses the timer without hiding the card.

**Updates (`ts-update`).** The application reads `latest.json` (version, URL, size, SHA-256, page) from the latest release of the public showcase repository, at startup then every 12 h. The install happens on a click in the icon menu:
1. download over HTTPS (64 MiB at most);
2. check of the size, the SHA-256 hash (Windows CNG, no embedded library) and the `MZ` header;
3. since 0.3.0, silent run of the installer (see "Installed application"). Before, the executable was swapped by renaming.

**Automatic install (2026-12-23).** Asked for by the user: an update must not wait for a click.
- The first check is immediate. It used to wait 20 s, so a player who looked sooner thought there was none. The delay stays right after an update only, while its installer still runs.
- The installer is downloaded at once, with its manifest next to it (`staged.json`), and runs at the next start, before anything is shown. Size and hash are checked again just before.
- Installing at exit was left out: the application often exits with Windows, which would cut the installer.
- The mark is removed before the installer runs. If it fails, it starts the old version again, which must not loop.
- Only the installed copy does it (`unins000.exe` next to it). Setting `update.auto_install`, on by default.

A pre-release is offered only to users who already run one. If the folder is not writable, the release page opens.

**Name, repository and CI.** The application is now called **Rublens** (ruble + lens), a distinctive name with no namesake on GitHub. This change implies:
- executable `rublens.exe`;
- folders `%APPDATA%\Rublens` and `%LOCALAPPDATA%\Rublens`, taken over at first launch from the old name `TarkovScanner` (moved, or the configuration copied if the old version still holds its files);
- window classes, mutex and User-Agent renamed.

The internal crates keep their `ts-` prefix. The code is published directly in a public repository, `Fofonew/rublens`, with its releases: no separate showcase repository. CI runs on the GitHub Windows runners, free for a public repository. There is no self-hosted runner, because a pull request from a fork would run its code on it. MIT license.

**README images.** `rublens --readme-images` produces the images of the settings window without showing anything. egui provides triangles and textures; `snapshot.rs` rasterizes them in software, with the clipping of each primitive. Textures are kept from one frame to the next, because egui does not send the font atlas again. The cards are drawn by their own engine (Direct2D, off-screen).

These renders revealed that ↖, ↘ and ⚠ showed as empty boxes in the settings. Segoe UI Symbol (a Windows font) is now the last fallback. A test checks that each symbol written in the window has a glyph.

Measurement with the application in game: 44 MB of private memory, 75 MB of working set with the shared system libraries. The executable is 9.1 MB.

### Doubtful names, inspect windows, PvP/PvE, translations (2026-12-19)

**Doubtful short names: icons, then the tooltip.** A short name shared by several items ("Bandage", "M62") or misread by one letter is not shown as is. Options compared:

| Option | + | − | Verdict |
|---|---|---|---|
| Always wait for the tooltip | Exact full name | About 0.5 s more for every doubtful read | fallback |
| CNN embedding over every icon (4.4) | Works without a name | Model to train and ship, index to rebuild per patch | ❌ not needed for now |
| **Compare the captured icon with the reference icons of the few candidates** | No model, a few KB per icon fetched on demand | Near-identical variants stay ambiguous | ✅ |

`ts-vision::IconSample` resamples the cell to 64 px per slot, masks the border and the text bands, and scores with per-channel ZNCC, trying both quarter turns. `ts-scan::icons` keeps the best candidate only above a similarity of 0.55 and a margin of 0.12 over the next one; one missing reference icon blocks the decision. `ts-data::IconStore` fetches `{icons_url}/{id}-grid-image.jpg`, then `.webp` (recent items only have WebP), checks the format by its magic number (256 KiB max) and caches the file atomically.

Measured with `ts-bench cells --icons` on 30 fullscreen stash captures: 926 objects, 396 sure reads, 46 doubtful reads settled by the icons, all plausible (L1A1 and the black 6L23 checked by eye). What stays doubtful ("Docs", assembled weapons, near-identical variants) waits for the tooltip, with a thin loading bar along the bottom of the item.

**Unreadable short names.** On a hovered cell, the game draws a light grey highlight behind the name; after inversion it became a grey box with white halos. Two changes:
- `ts_ocr::stretch_levels` maps the 2nd percentile to black and 75 % of the way to the median to white, on short names only;
- Windows OCR returns an empty text for some thin words ("Alkali") at one size and reads them at another, with no threshold (a 10 px margin reads, 30 px does not, 40 px reads again). An empty short-name read is retried once at upscale ×4 (`ScannerConfig::cell_retry`).

A name that still cannot be read, or matches nothing, starts the same doubtful state as a doubtful name: the card waits for the tooltip.

Measured on 38 fullscreen captures (989 objects, `ts-bench cells --icons --prep …`):

| Short-name preparation | Sure reads | Settled by icons | Unreadable |
|---|---|---|---|
| before | 425 | 53 | 360 |
| levels stretched | 435 | 56 | 347 |
| second size on empty read | 434 | 57 | 335 |
| **both (kept)** | **444** | **59** | **331** |

No sure read changed item. Most unreadable points are empty slots and cells covered by a tooltip.

**Inspect windows.** The card of an inspect window shows by itself, next to it. A whole-window capture is not free, so the search runs only after a click (the game opens the window on a double click or from the context menu), at +250, +600 and +1200 ms (`ts_scan::InspectLooks`, pure and tested). The card stays while the cursor moves. Every 500 ms the title text is captured again: when its fingerprint changes, the window closed or moved and the card goes. Setting `scan.auto.inspect` (on by default).

**Our card in the way.** A card left over from the previous item covered the next tooltip and broke its read. Two fixes: the overlay windows are excluded from screen captures (`SetWindowDisplayAffinity(WDA_EXCLUDEFROMCAPTURE)`, setting `overlay.hide_from_captures`), and a card read from a tooltip alone goes once the cursor moves `scan.auto.leave_px` (48 px at 1080p) instead of 180.

**PvP/PvE.** The game writes `Session mode: Regular|Pve` to its `application` log when a mode is picked in the main menu (the approach of TarkovMonitor). `ts-platform::game_logs` finds the install folder in the registry (`EscapeFromTarkov` and Steam app 3932890 uninstall keys), follows the newest log by offset (whole lines, 4 MiB at most) and reports changes only. A manual switch holds until the game reports a mode again. Setting `general.follow_game_mode`.

**Intelligence Center level.** The flea fee depends on it, so the advice stays off until it is set (`fees.intel_center_level: Option<u8>`, schema 2; an old `0` becomes unset). A banner at the top of the settings leads to the setting.

**Translations.** Interface texts live in `apps/rublens/locales/<code>.toml` (English and French, 196 keys), embedded at build time by `build.rs`; a missing key falls back to English. Punctuation (`label: value` against `label : value`), quotation marks and the day unit are locale texts too. Adding a language is one file. Code comments, logs and documents are in English.

**Interface review (2026-12-19).** Every card kind and settings tab was rendered off screen in English and French (`cargo test -p rublens review_ -- --ignored` with `RUBLENS_SHOTS`) and reviewed:
- uncertain cards now have a blue stripe: the orange was too close to the gold of sure reads;
- a flea ban or a missing flea price is said once, on the flea row, not also in the advice detail;
- the hide distance of tooltip cards and the capture exclusion moved to the Display tab, next to the other hide distance; the Scan tab fits without scrolling;
- the font is picked from one list (other fonts in `config.toml`);
- the README cards wait up to 20 s for fresh prices before rendering.

## Ammo chart (2026-12-21)

A shortcut opens the damage / penetration chart of the rounds over the game, like the one of tarkov.dev.

| Option | Pros | Cons | Verdict |
|---|---|---|---|
| Open tarkov.dev/ammo in the browser | Nothing to draw | Leaves the game, slow, no control over the display | ❌ |
| WebView over the game | The real page | A browser engine to start and a page to load each time, network needed | ❌ |
| Draw it in the Direct2D overlay | No process to start | Mouse, scrolling and lists to write by hand; that window must never take the focus | ❌ |
| **egui window in its own process (`--ammo`)** | Same base as the settings, nothing in memory once closed, tested off screen | About 0.4 s to open (measured) | ✅ |

**Data.** The statistics are already in the `items` file the app downloads for the prices (`properties` of type `ItemPropertiesAmmo`): no extra request, and the chart works offline. `Item.ammo` keeps bullets and buckshot; an unexpected format loses the statistics of that round only, never its prices. The cache format goes to version 2: without it, a 304 answer would keep old files that lack the statistics. Rounds have no price column: all of them are banned from the flea.

**Window.** Borderless, topmost, placed in physical pixels at the center of the game screen (`ammo.size`, share of the height). It takes the focus when it is used, since the player opened it. The game is then no longer in the foreground and the application drops its shortcuts, so the window closes itself on the same shortcut (key repeats ignored) or Esc. When the game still has the focus, the application asks the window to close (`WM_CLOSE`, titled windows only: the window library owns an untitled one that must stay). The window is excluded from captures like the cards, and the automatic scan reads nothing while the cursor is over it.

**Colors.** Three calibers at most: with every pair of colors side by side on a scatter plot, three hues pass the color-blindness checks and a fourth does not. Each caliber also has its own shape, and keeps its color while others are added or removed. The other rounds stay as faint dots.

**Default key.** F5: next to F4, and no function key is bound in the game settings that were checked.

Checked on a separate Windows desktop that is never displayed, so that nothing shows during a game: window topmost, centered, excluded from captures, closed by `WM_CLOSE`.

## Installed application (2026-12-21)

Up to 0.2.0, Rublens was one exe to keep somewhere, with no shortcut and no entry in the installed apps. It is now installed like any other program.

| Option | Pros | Cons | Verdict |
|---|---|---|---|
| MSIX | Clean install and removal by Windows | Refused without a trusted signature | ❌ |
| MSI (WiX) | Standard in companies | Made for all-user installs, heavy to write for one file | ❌ |
| Velopack | Install and updates in one tool, small update downloads | One more library in the app, and it replaces an updater that works | ❌ |
| **Inno Setup, per user** | Usual wizard in English and French, uninstaller, silent mode, already on the GitHub images | Not signed: SmartScreen warns, as before | ✅ |

**Per user.** `%LOCALAPPDATA%\Programs\Rublens`, no administrator rights: an update never opens a UAC prompt over the game.

**Updates.** The release holds a single file, `Rublens-Setup.exe`, for both the first install and the updates. The application downloads and checks it, then runs it with `/VERYSILENT /UPDATE=1`. The installer closes the application with `rublens --quit` (message to the running instance, wait for its end), copies the files and starts it again. Until then the application keeps running, so a failure of the installer is seen and reported.

**From 0.2.0.** The old updater replaces its own exe with the downloaded file, then runs it: the installer opens in place of the application. The old `rublens.exe` is then the installer, and can be deleted. The settings were already in `%APPDATA%\Rublens`: nothing to move.

**Second start.** Started again from the Start menu, the application opens its settings instead of an error.

**Portable mode.** `portable.flag` is gone. `TS_PORTABLE=1` stays for the development tools.

**Checks.** `installer/test.ps1` installs, updates a running copy and uninstalls. The update from 0.2.0 was run through the wizard on a Windows desktop that is never displayed.

**Icon.** `ts-bench icon` writes the `.ico` file and the installer pictures with the drawing of the notification icon.

## Items with a loading bar and no card (2026-12-21)

A user log showed doubtful icon names whose tooltip was read, then refused. `ts-bench log` was written for this: it runs the reads of a log through the current identification and lists those that end with no card. Causes and fixes, all in `ts_scan::identify`:

| Cause | Read | Fix |
|---|---|---|
| Near-twin names: the score of a long name hardly changes with one character | "KMZ IP59 3-10x riflescope" (1P59 or 1P69) | look-alike characters merged, then the number of wrong characters compared; a perfect read is never ambiguous |
| Lines under the name | "Weapon case" + "The trader cannot buy this item." | the last lines are dropped one by one, a shorter text wins only when clearly better (long names wrap) |
| Slot and durability around the name | "BK. PLATE: Granit Br4 ballistic plate - 132/55" | the name alone is tried too |
| Very short names | "AWI" (Awl) | look-alike characters merged for full names too |
| Name shorter in the game than in the data | "RPD 7.62x39 Buben box" | the only name with all the words read, in order, from four words |

A tooltip that still has a near twin shows its card, marked as uncertain with the other names: nothing better will come.

The icon name often hid the problem: on an item lying flat, the tooltip covers the name, so the tooltip is the only read left.

Measured on the 220 captures of a real session (`ts-bench scan`): 141 sure reads before, 160 after, no sure read changed item.

## Prices on the items (2026-12-21)

A shortcut (F6) labels every item on screen with the best place to sell it and the price there.

| Option | Pros | Cons | Verdict |
|---|---|---|---|
| Recognize every icon | Works without a name | About 5,000 references to compare per cell, twins, items with attachments | ❌ |
| Read the names in the main loop | No new thread | 200 to 300 ms per screen: the hover scan and the shortcuts would wait | ❌ |
| **Read the names on a separate thread, icons for the twins only** | Same reads as the hover scan, nothing waits | One more OCR engine while the labels are shown | ✅ |

**Finding the items.** `find_item_cells` runs the cell detector on points half a cell apart, on up to four threads. Of two overlapping frames the smaller one is the item.

**Following the screen.** While the labels are shown, the game is captured every `stash.refresh_ms` (300 ms). If all the names are where they were, nothing else happens. The whole screen is read again when one changed, and every 1.5 s in case an item came into an empty slot. A name already read is recognized by its pixels and is not read again. Items under the tooltip or the cursor keep their label.

**Doubts.** Many items share a short name. The icon rules out those that look different; the others are "twins". A price is shown only if all the twins sell at the same kind of place for about the same price (25 %). Otherwise the label says to hover. A wrong price is worse than none.

**Captures.** GDI captures do contain layered windows (seen on our own captures), so the label window is always excluded from them, whatever `overlay.hide_from_captures` says. Otherwise each read would see the labels of the previous one.

**Names of two letters.** Windows OCR finds no text in "EC" alone, at any size. Repeated four times on one line, it is read. "BP" and "BT" need a larger image and six copies: a second try. These last tries only run on names that gave nothing. "TP" is still not read: the white roll of the icon touches the name.

**Light backgrounds (0.5.2).** The grids are see-through, and the first row of the stash has a brighter top line. Its borders were outside the accepted range, so the whole row had no price. The range now goes up to 138 in green (it stopped at 104). On the 44 full-screen captures, 35 more items are found, none is lost, and the search takes 5 ms more per capture. A light background also spoils a letter of some names ("PlexigBss"): a name of six characters or more, of the right size, is now sure from a score of 0.7 when no other name reaches 0.5.

Measured on 3440×1440 captures: 70 items in about 190 ms the first time, 60 ms once the names are known, 4 ms for a look with no change (plus the capture itself). The 252 captures of the hover scan give the same reads as before.

## Rounds worth keeping (2026-12-23)

Wanted: see at a glance, on a round or an ammo pack, whether to keep it. A good round is one the player cannot buy and that beats what they can buy, or the best one they can buy.

**Data.** Only the quest names are a new download: `buyFromTrader` in the `items` file gives the trader, the loyalty level and the quest of each offer, and `containsItems` the round of each pack. On 2026-12-23, 185 rounds are compared, 12 offers need a quest, and all 229 packs hold a single kind of round. The cache format goes to version 4, for the same reason as version 2.

**Rule** (`ts_core::ammo::judge`). Rounds of a caliber are ranked by penetration, then by the damage of a whole shot.

| Trader levels, no quest done | Rounds marked, out of 185 |
|---|---|
| 1 | 123 |
| 2 | 100 |
| 3 | 85 |
| 4 | 67 |

Many rounds are marked, so the two reasons have two marks: ★ gold for a round that cannot be bought, ✓ green for the best one on sale, which can be bought again. The others get a gray band on the card (✗): without it, "not worth keeping" and "not recognized" looked the same in game. Their F6 labels stay unmarked. Each band can be hidden or reworded (`overlay.ammo`), because players do not sort their stash the same way. Asked for next: the rounds just better (▲) and just worse (▼) in the caliber, one colored line each. They take the color of their own band, so a color always means the same thing.

Barters, crafts and flea packs do not count as "on sale": they cost items, time, or many times the price of a trader. Example: a pack of 50 M856A1 costs 69,999 ₽ on the flea, against 1,037 ₽ a round at Peacekeeper level 4.

When the count of a pack is not read ("PS gs ammo pack pcs)"), the round is still known. The band stays, and only the price is marked as uncertain if the round comes in several sizes of pack. Checked on the 229 packs of the data. A count read as letters ("(IDC pcs)" for "(100 pcs)") is turned back into digits, and kept when the round has a pack of that size.

**Progress of the player.**

| Option | Pros | Cons | Verdict |
|---|---|---|---|
| Player level only | One number | Trader levels also depend on reputation: often wrong | ❌ |
| TarkovTracker only | Nothing to type | Wrong when the tracker is not up to date, needs an account | ❌ |
| **TarkovTracker, corrected by hand** | Works with, without, or against the tracker | A few more settings | ✅ |

- The API is `https://api.tarkovtracker.org/progress`. The old address `tarkovtracker.org/api/v2` answers 410.
- Its answer holds the trader levels, the quests and the hideout. A token belongs to one game mode, named by its prefix; a token of the wrong mode is not sent.
- One read every 5 min with an ETag, 288 a day at most (the free limit is 1,000). It runs in the application, whether the settings are open or not. The interval has a slider, and a button reads at once, 15 s apart at least.
- The names of the quests come from the `tasks_<language>` file of tarkov.dev (68 KB, read again only when it changes), with an English copy in the executable.
- The Intelligence Center level comes from the tracker when it is not set by hand.
- Only the levels and the quests are stored in the cache folder, not the name of the player. The token is in `config.toml`, and never in the logs.
- While no trader level is known, nothing is marked: with every trader at level 1, two rounds out of three would be.

**Doubts.** Several calibers share the same short names (BP, PS, FMJ). A low-confidence read marks nothing, and a label is marked only if all its possible twins get the same verdict.

**Tried in game** with a real token (2026-12-23).

- Rounds got no mark because their name was misread, hence doubtful: "gx39rnm PAB-g gs" for "9x39mm PAB-9 gs", "7.62x51mrn Mea" for "7.62x51mm M80". The comparison of full names now merges 9 and "g", "m" and "rn", 8 and "e" or "B". None of the 5,239 English names becomes equal to another. On 252 captures, every item found stays the same. Short names do not merge 8 with letters: "M855" and "MBSS" would become equal.
- The card said that no trader sells the M80, while Peacekeeper does after a quest. It now names the trader, the level and the quest left to do, so a tracker that is not up to date is noticed.

## Wiki page of an item (2026-12-22)

A shortcut (F7) opens the wiki page of the pointed item, mostly to know what a key opens.

| Option | Pros | Cons | Verdict |
|---|---|---|---|
| Show the page over the game | The game stays visible | A browser engine, for a page the player may want to keep open | ❌ |
| Build the address from the item name | Nothing to store | The wiki names are in English, and some pages have another name | ❌ |
| **`wikiLink` of the `items` file, in the default browser** | Exact page, nothing more to download | Takes the focus from the game, as asked | ✅ |

**Data.** On 2026-12-22, 5,343 of the 5,462 items have a page, and 250 of the 259 keys. The others open a search for the English name. The cache format goes to version 3, for the same reason as version 2.

**Which item.** The one of the card on screen, else a new read. An icon name that stays doubtful opens nothing: five keys are called "Safe", and a wrong page would send the player to the wrong door.

**Safety.** The address comes from downloaded data. Only the page name is kept, with a short list of characters, and it is always opened on the wiki. `open_url` refuses anything but `https`.

## Copy of a price for an offer (2026-12-21)

Wanted: put a price just below the lowest one of the offer window in the amount field, to sell first. A round price goes one step lower too (36 000 → 35 900).

| Option | Pros | Cons | Verdict |
|---|---|---|---|
| Type the price and click "Place offer" for the player | No key to press | Input sent to a game protected by BattlEye: possible bans, for every user of a public app | ❌ |
| **Put the price on the clipboard, the player pastes it** | Rublens only reads the screen, as before | Ctrl+C, then Ctrl+V | ✅ |

**Shortcut.** Ctrl+C is read by polling, like Shift+click: registered with `RegisterHotKey`, it would no longer reach the game nor the other applications. It only acts over the game, with the cursor free.

**Reading.** Windows OCR misreads the slashed zeros of the game font: "22 000" gives "22 aaa" or "22", a price a thousand times too low. The digits are compared with ten templates instead (`ts_vision::digits`), made from real prices. An amount is refused when a digit is unsure, when the groups of three digits are wrong, or when another digit is close by. From four digits on, each digit is also tried half a pixel off: a 6 of 13 pixels was too close to a 5.

Checked on six captures (3440×1440): all the prices of the flea lists and of the two offer windows are right, about 0.3 ms each. The same captures scaled to 1080p and 4K give no wrong price, but one is refused at 1080p. Real captures at these sizes are still to be tried.

## PvP Seasonal (2026-12-26)

Game version 1.4 comes with season 2 of the seasonal PvP. It is a third mode next to PvP and PvE, with its own character.

**Data.** json.tarkov.dev serves it under `pvp-season`, in the same format. On 2026-12-26 it has the same 5,462 items as PvP. 2,740 of them have a 24 h flea price, against 3,551 in PvP. The path has no season number: it is always the current season, so nothing changes in Rublens for season 3.

**Game logs.** The mode follows `Session mode: PvpSeason`. `Seasonal` and `SZN` are accepted too, as in TarkovMonitor. Checked on a real log of 1.4.0.0.49581.

**Progress.** The tracker gives `SZN_` tokens for the seasonal character. They used to be accepted in the PvP mode. They now have their own section, `[progress.season]`. Schema 3 moves a `SZN_` token entered in PvP, with the trader levels and quests set by hand next to it. This happens once: later, a token pasted in the wrong mode is refused with a message.

**A round without a band.** After the first evening in season 2, the 9x19 Pst had no band: neither a token nor a trader level was set for the seasonal character. The card now says it at the bottom ("Round not judged: no trader level known (PvP Seasonal)").

**Intelligence Center level.** It is now set per mode (`progress.<mode>.intel_center_level`, schema 4). The old single level goes to PvP and PvE. The seasonal character starts from nothing, so its level is asked for.

**Switch.** The shortcut goes to the next mode (PvP, PvE, PvP Seasonal). The icon menu and the settings pick one directly.

## Items needed for the hideout and the quests (2026-12-28)

Wanted: know at a glance whether an item is still needed, before selling it.

| Option | Pros | Cons | Verdict |
|---|---|---|---|
| Ask TarkovTracker for the needs | Nothing to compute | It only gives the progress, not the list of items | ❌ |
| **`tasks` and `hideout` files of tarkov.dev, minus the progress of the tracker** | Same source and cache as the prices, works without a token | Three more files per mode | ✅ |

**Data.** The embedded snapshot is 2.60 MB in all, with the quests and the hideout of the three modes.

**What counts.** Finding an item and handing it over are one need. Money, optional objectives and objectives that accept more than 12 items are left out: they would mark half of the stash. Quests of the other faction, failed ones, and the variants of a quest already done count as closed.

**Without a token** everything shows, and the settings say so.

**Items already gathered** (0.21.1). Once ticked on TarkovTracker, an item lost its lines, and the "what to sell" view offered to sell it while the hideout still needed it. Seen on the sewing kit: three ticked, for two levels not built. A need now lasts until the level is built or the quest done. The number told is the whole amount to keep, and what the player has is what they ticked, plus the rest of the stash seen: an item serves only once. When an objective takes any of several items, the tracker does not say which: each of them shows its progress. The tracker does not tell an item set aside from one handed over, so a quest item ticked is kept until the quest is done: keeping one too many costs less than selling one too many. Items placed or used in raid are gone once done, and are left out. The stored data now says which ones are handed over (cache format 7).

**Checked** on real progress (2026-12-28, when the items already gathered were left out). Seasonal character, 5 quests done: 53 bolts left of 63, 4 Salewa kits of 7. PvP character, 245 quests done: no spark plug left of 25, 31 CPU fans of 60 for the hideout.

**Cache.** The stored progress has a format number. A file from an older version is asked for again in full, else the tracker would answer "not modified" and the new fields would stay empty.

**A tooltip over the edge of its item** (0.14.2). The tooltip may hide the top edge of the item it names. The frame found then takes in the row above, with the name of a neighbor in its corner: a Rotor 43 silencer became a SCAR-L flash hider. When a tooltip covers a part of the frame found, it is now read instead. A quick look at the frame decides whether to search for one, so other reads keep their speed. A doubtful tooltip does not replace the card of a near twin already shown. Checked on 252 real captures, frame first (`ts-bench scan --quick`): 12 reads change, 8 of them named another item before; the median goes from 5.2 to 5.5 ms.

**Misread rounds** (0.14.1). Three rounds had no band or no card because the game font was misread. "M80" read as "Maa" was as close to M61. "LPS" read as "cps" came out as PS; the price at Fence, 122 a round, showed it was LPS. ".300 Blackout AP" had lost its caliber. Known confusions (8 or 4 read as "a", L read as "c") now count for half a wrong character, a round is found without its caliber when only one name ends that way, and a sure name wins over the same name with the price stuck to it. When a good read still hesitates between rounds of the same verdict, the band shows and the card names the other round. Checked on the 1,701 different tooltip texts of a real log, read again before and after.

**Settings reviewed as a whole** (0.14.0). A neutral review of every tab found the player split over three tabs, two tabs out of reach in a small window, and a reset that erased the tokens. Now the Character tab holds what describes the player in each mode, Display and Look are one Card tab, and every shortcut is in one tab. The tabs and the mode bar span the window. Only values set by hand stand out; an automatic value is gray and tells what it is worth. A reset keeps the tokens, levels and quests. A test draws every tab at the smallest window size, in both languages, and fails if a text is cut.

**Place of the windows** (0.17.1). Only the map opened again where it was left. The settings window now keeps its place, its size and whether it is maximized; the ammo chart keeps its place, as its size is a setting. Each has its own file in the cache folder (`window-settings.json`, `window-ammo.json`), since each window is a separate process. When no screen shows the saved place any more, the window opens as before. Checked on a hidden desktop: moved, closed and opened again, on two screens.

**Tokens and quests** (0.13.1). One field takes the tokens of every mode; the prefix (`PVP_`, `PVE_`, `SZN_`) tells where each one goes. The three modes are listed with the state of their token, and removing one takes a second click. Like TarkovMonitor, a new token is checked at once, whatever its mode. Then only the active mode is read again, to spare the daily quota. In the Ammo tab, a "?" names the quest that unlocks a round and links to its wiki page.

**One active mode** (0.13.0). The mode was chosen in three tabs, and some settings of the character were shared by the modes. It is now a bar above every tab, the only place of the window to change it. The needs shown and the Hideout management skill join the token, the levels and the quests in `progress.<mode>` (schema 5, the shared values are copied to each mode). A save from the window no longer undoes a mode change that came from the game meanwhile.

**What the traders pay** (0.12.1). The API gives the price at loyalty level 1. The game applies the rate of the player's level to the base price: Mechanic pays 44, 46, 48 then 50 %. The rates come with the traders (`payRate`), the level from the settings or the tracker, and the best trader is chosen after that. A weapon was priced as its bare receiver. It now takes the price of its standard version (`defaultPreset`, 167 weapons), marked as an estimate. Checked on prices seen in the game at Mechanic's, level 2: MS2000 6 404, compass 30 222, Mosin 11 873, all exact. The rounds in a magazine are not counted: a Saiga-9 one sells for 689 empty and 914 loaded. The cache format goes to version 5. The trader levels move from the Ammo tab to the Tracking tab, since they now act on every price.

**A card left behind** (0.12.0). A card could outlive its item for up to ten minutes. Back in raid, the card of an inspect window was forgotten without being hidden. After a menu change under a still cursor, anything that looked like a slot counted as the item. After 20 s on an item, nothing was checked any more. Now only the same name, the same slot or a tooltip keeps a card. Otherwise it goes after 1.2 s, the time a tooltip may need to appear. The checks never stop, they go down to one per second. Tab and Escape are read by polling, like the mouse buttons: right after one of them, a missing item hides its card at once. If the player uses other keys, the 1.2 s apply. Not measured in game yet.

**Found in raid or not** (0.12.0). 79 of the 320 hideout needs and 237 of the 539 quest needs of the PvP data ask for it, so it has to be told. A sentence at the end of the line was long and easy to miss. It is now a short mark right after the number: "FIR" in gold, "2 FIR" when only a part must be, "not FIR" in gray. No line is added to the card, the item prices stay as they are, and a setting turns it off (`needs.found_in_raid`).

**Items to sell to a trader** (0.11.1). Their frame shows a price in place of the short name. The automatic scan found the frame, saw no name, and stopped there without looking for the tooltip. The card only came for grayed items, whose frame is not detected. A frame without a name now gives way to the tooltip.

## Wiki page of a quest (2026-12-28)

F7 also opens the page of the quest under the cursor, in the Tasks tab of the character and in the one of a trader.

| Option | Pros | Cons | Verdict |
|---|---|---|---|
| Read the text around the cursor | No layout to know | The text of a quest names items, places and other quests | ❌ |
| **Read the names where the game writes them** (`ts_scan::quests`) | A name is never taken from a description | Layout to measure again if the game changes it | ✅ |

**Order.** The item under the cursor comes first. The quest is only read when there is none.

**Which screen.** The trader screen is known by its light tab. The rows of the character screen are known by the dark lines between their columns, which the text of an open quest does not have. On that text, the quest is the light row above. When that row has scrolled out, nothing opens.

**Which quest.** At most 15% of the name may be misread, and no other quest may be as close: "Part 1" and "Part 2" differ by one character. The names of the 1.4 operational tasks are not in the data. They open a search on the wiki. So does a name shared by several pages. Such a name only counts at the exact place where the names start.

**A name cut at its dash** (0.11.1). In game, F7 on "Gunsmith - AKS-74U" opened the page "Gunsmith": Windows OCR gave the line in two parts, and only the first was kept. The parts of a line are now joined. What follows the dash allows 20% of errors, so none for "AKM": it is all that tells two quests of a series apart. The start of a series alone opens nothing. Checked on 84 reads of eight Gunsmith names drawn on the captures with three fonts, at 1440p and 1080p: all are right.

**New quests, whole names** (0.17.1). F7 on "[UNTAR Control] Rerouting..." answered that no item was under the cursor, and "Decapitate the Hydra" searched the wiki for "Decapitate the". In a whole list, Windows OCR dropped the word after the group on the light row under the cursor, at every size. A name on two lines was read as two names. The two lines are now joined. A name that is not in the data is read again alone, with the polarity of its row and stretched levels, up to three times. A group in brackets without a name is never searched. Checked on one real capture at 1440p, and scaled to 1080p: both names are whole at every point tried, in 41 to 73 ms.

**Measured** on five captures (3440×1440, English): every quest pointed at is right, in 10 to 113 ms. An empty spot of the list takes 214 ms, as it is read at two sizes. The same captures scaled to 1080p or cropped to 16:9 give the same quests. A capture of the stash gives none. Still to be tried: other languages, real captures at other sizes.

**In the language of the player** (0.15.0). The English wiki links each page to its translations: one request (0.25 s) gives the French name. On 2026-12-29, 455 of the 498 quests had a French page, nearly all of a sample edited in 2026. Of 405 items, 308 had a link, but 9 links out of 50 led to a missing page and many pages dated from 2023 or 2024. So quests open in the language of the interface, with the English page as a fallback, and items stay in English.

## Game language changed while Rublens runs (2026-12-29)

The language was only read at startup. After a change in the game, French names were looked up in the English list: every tooltip was unknown, and some icons gave a wrong item. The game writes `Game.ini` at once, so the file is now checked every 2 s by its date and read when it changed (0.15.0). The names, the OCR and the item prices follow.

**Measured** by replaying the 447 reads of the session with the French list: 382 end with a card, and every name that was unknown is found. The OCR sometimes loses the number of rounds of a magazine ("mm coups pour" for "mm 30 coups pour"). When several sizes exist, the card is marked as uncertain.

**A language fixed by hand is given up when the game contradicts it (0.15.1).** With the setting on English and the game in French, only the names common to both languages were found: about half of the stash. When `Game.ini` is read, at startup and at each change of the file, and gives another language than the fixed one, the setting goes back to automatic. A language chosen while the game runs holds until then.

**A short name cut at its dot.** "Out. Méd" was read "Méd", and gave another item without a doubt. The dot can be too dim to count as text, which makes the space look wider than the limit. The limit goes from 9 to 11 px (1080p). Eight captures of the game, read in both languages, keep all their certain reads.

## The item is found wherever the cursor is in it (2026-12-29)

The side borders of an item were looked for on a band of rows centered on the cursor (12 px each side at 1440p). Near the top or the bottom of the item, that band ran into the next row of the grid, where the border may not go on: nothing was found, or a frame around several items. The bands just above and just below the cursor are now tried too, and the smallest valid frame is kept.

**Measured** with `ts-bench hover`, which puts the cursor at random points of every item, on captures of a French stash (3440×1440). Before: 10% of 3,504 points failed. After: 1.8% of 28,680 points, nearly all outside the real items (quick-use bar, armband slot, bottom edge of the panel). The older captures give the same number of reads. The median time of a read goes from 13.9 to 16.1 ms.

## Raid map and squad (2026-12-29)

A map opens with the raid. The player's screenshots place them on it, and an invite code shares the positions with their mates. The idea comes from the tarkov.dev remote map (TarkovMonitor) and from Stashlight.

**Where the position comes from.** The game writes the position and the rotation in the name of each screenshot. Only the names are read. The raid comes from the application log: the loaded scene opens the map, the server line gives the exact map and an identifier of the raid (its last character is the one of the player, see 0.20.2), and the character loaded again means the menu. On 69 real logs: 207 raids loaded, 185 started, none left open when the next one began. A game that crashes in a raid leaves its log as it was, so the window of the game is checked too.

**The window.**

| Option | Pros | Cons | Verdict |
|---|---|---|---|
| tarkov.dev in a WebView | Nothing to draw | A browser engine in memory, a page made for a full window, depends on their server | ❌ |
| Rasterized map image | Simple | Blurry when zoomed, or tens of MB | ❌ |
| **SVG turned into triangles, drawn by egui** (`usvg`, `lyon`) | Sharp at every zoom, no texture, same toolkit as the other windows | Two libraries more | ✅ |

The 11 drawings take 1.3 to 9.6 ms to convert, and at most 1.4 MB (Shoreline, 57 000 triangles). The Lab, the Labyrinth and the Icebreaker have no drawing: their tiles are joined at one zoom level. The window only draws when something changes.

**Measured** on the release build, map open: window shown after 0.9 s, 105 MB of memory, 0.8% of one core at rest. It is a separate process: out of a raid it does not exist.

**Projection.** Checked by drawing the positions of the player's own screenshots, sorted by raid with the logs, on nine maps: every position of a finished raid falls inside its map, on the paths and in the rooms.

**The focus.** A click on the map must not take the keyboard from the game: the window has `WS_EX_NOACTIVATE`, removed only while a name or a code is typed. The window that had the keyboard then gets it back.

**The relay.**

| Option | Pros | Cons | Verdict |
|---|---|---|---|
| Socket of tarkov.dev | Exists | Theirs, made for their own site; positions in clear | ❌ |
| Direct link between players | No third party | Routers in the way, IP addresses shown to the mates | ❌ |
| Own server | Full control | To host, to pay, to watch | ❌ |
| **ntfy** (`ntfy.sh`, or one's own server) | Public, documented, plain HTTPS, late joiners get the last positions | 250 messages a day per address, a third party | ✅ |

The invite code has 60 random bits. PBKDF2 derives from it the name of the topic and an AES-256-GCM key, with the cryptography of Windows. The code is never sent, so the relay cannot read the names or the positions. A message is only sent when the map, the raid or the position changes. It carries the date of the screenshot next to its own, on the same clock, so an old position sent again keeps its age. From the screenshot to the map of the mate: 0.9 to 2.3 s with the real relay, depending on the 2 s kept between two messages.

**License of the images.** They are under CC BY-NC-SA 4.0, with a term that excludes software made to cheat or to gain an unfair advantage, in-game radars and ESP overlays named. tarkov.dev itself shows the position of the player and of their mates on these maps, from the same screenshots. Rublens does the same, for free, and shows the author on the map. The images are not in this repository or in the installer: they are downloaded from tarkov.dev at the first use.

**Conditions of the extracts.**

| Source | Pros | Cons | Verdict |
|---|---|---|---|
| Rules of tarkovtracker.org | Complete, season included | Their documentation calls the route internal: used since 0.19.0, with their agreement | ✅ |
| `switches` of tarkov.dev | In the data already | Every extract of Customs is tied to the same lever: wrong | ❌ |
| **`transferItem` of tarkov.dev** | Per game mode, always up to date | Only what is handed over | ✅ |
| **Public copy of their data** (version 1.235, 2026-12-23, CC BY-NC 4.0) | Chances to be open; confirms the table | From before season 2 | ✅ chances only, not for the season |
| **Table in `data/extracts.json`**, checked against the wiki | Keys, flares, co-op, gear, trains, levers | By hand | ✅ |

Season 2 (2026-12-26) limits other extracts. Without the rules of tarkovtracker.org, the card of a PMC extract says so in that mode. A car extract without a price while its twin (`_UN`) has one is hidden: it belongs to another mode.

**Keeping them up to date.** The table is built in, and the application downloads the one of the main branch once a day: a correction needs no new version. It is used when its date is not older than the built-in one. A condition of an unknown type is shown as such rather than left out. A daily workflow compares tarkov.dev and the wiki with the last reviewed state and opens an issue. It corrects nothing: the wiki can be wrong. Embedding the site of tarkovtracker.org was rejected: a browser engine in memory, without the squad or the screenshots.

**Quests.** The maps of tarkovtracker.org use the same drawings. What makes them livelier is the link between the list and the map. The Quests panel does the same: pointing at a quest brings its markers out, a click frames them.

**Places shown to the squad.** One per player, carried by the same message as the position: the relay only keeps what matters last, and a mate who joins late gets it too. Set out of a raid, it is kept for the next one. The end of a raid removes it. It has no height: a click on a flat map does not give one.

**Path.** The line joins the screenshots of the raid. They are read again from the folder when the map opens, so closing the map loses nothing. The line is dotted: between two screenshots, the way is not known.

**Mates in the wrong raid, or in none (0.15.2).** Seen in a squad of four, from the messages kept by the relay: one mate was announced in a raid of 20 days before, two were never in a raid, and their positions were not drawn. The logs were looked for at the root of the install, launcher first. Steam keeps them in `build\Logs`, and an install that is no longer used still has its own. Now:

- the folder of the game that runs is used first, then the install whose log was written last; it is looked for again every 10 s;
- a log silent for 2 h has no raid in progress;
- a mate silent for 75 min is no longer shown in a raid, and a position older than that is ignored (old versions still send some);
- the last message, on closing, is tried a second time;
- a screenshot with a position while no raid is known shows a warning in the squad panel.

**Always on top, minimize (0.15.2).** Both are buttons next to the cross; the first is also a setting, on by default. The map now has a button in the taskbar: without it, a minimized or covered map could only be found again with the key. The key and the start of a raid also bring back a minimized map. A click on the map does not activate it, so it does not come to the front by itself either: it is raised by hand when it is not kept on top.

**Standard window (0.17.1).** Asked by the user: a map that behaves like any other window. `map.standard_window` gives it the frame of Windows: title bar, resizing, snapping, maximize, Alt+Tab. It then takes the keyboard on a click, so it is off by default, for those who play with the map over the game. Opening and showing it never take the focus, in both cases. The switch applies to the open map.

**A window stays on its screen (0.17.2).** Reported by the user: moved to the second screen, the map opened on the one of the game at each raid. Its place was saved and read well, but FancyZones (PowerToys) has an option, "Move newly created windows to the current active monitor", that sends every window that shows up to the screen of the game. The new place could then be saved over the good one. A window that changes screen while the player neither drags it nor has it active is now put back, at most six times in a row. The window library ignores moves, so the event of Windows is listened to. Checked on a hidden desktop with a script that moves the window as FancyZones does, not yet with FancyZones itself.

**Markers as icons (0.18.0).** Asked by the user, who prefers the look of the maps of TarkovTracker. `map.marker_style` chooses between the simple shapes, kept as the default, and pins with an icon.

- One pin for the spawns of a team. On Woods, 140 PMC points make 28 places at 20 m, and 27 at 50 m: the distance is not critical. Customs has 25 pins left.
- Quest icons say what to do: find, leave an item, place a beacon, eliminate, act.
- Close markers of the same layer become a number; a click lists them. The groups depend on the zoom only, so that nothing changes while the map is dragged or a quest is pointed at. An objective with several possible places counts once.
- The card of a quest, in both styles, shows the trader, what to do, the items and the keys. Its buttons open the wiki and take the quest off the map. It stays while the cursor is on it.
- Portraits and items come from the site of the item icons, when a card first shows them, and are kept 30 days.
- Marking an objective as done was left out until 0.21.0.

**The elements of TarkovTracker (0.19.0).** The icons drawn by hand in 0.18.0 were not good enough, and two cards could cover each other. The user has the agreement of TarkovTracker.org to take the elements and the data of its map.

- The icons are those of its map. They all come from Material Design Icons (Apache 2.0), so they can be in this repository. They are made at the size they are drawn at, to the pixel, from the triangles of `ts-map`: no new dependency.
- Extracts take their conditions from `/api/tarkov/extract-requirements`, read without an account, at most once a day (`data.extract_rules_url`). It has the conditions of the season, and tells which extracts are not in a mode. Of the 174 extracts of the usual mode, 155 are in it; the others keep the former sources. `data/extracts.json` still says which key, which lever, and where flares are needed.
- Ground Zero 21+ and the night Factory do not say whose their extracts are: it is taken from the map they come from. An extract of both sides had two markers at the same place, each with its card. It now has one.
- One card at a time. An open card stays until it is closed, and pointing at another marker opens none over it. With the icons, pointing at an extract shows its name, and a click its conditions.
- Without the network, or if the address changes, the map works as in 0.18.0.

**Quests of TarkovTracker and what to bring (0.20.0).** Under its map, TarkovTracker.org lists what the open quests need in the raid. The user asked for the same list, with the same data.

- The quests of the map come from its public addresses, read without an account at most once a day: `tasks-core`, `tasks-objectives` and `strings` (`data.quests_url`), about 5 MB compressed with the English names, kept for the search. Measured in the seasonal mode: 506 quests and 1,510 objectives, against 1,431 objectives for tarkov.dev, with 20 more items to plant. Every text exists in French.
- tarkov.dev is still used when they do not answer. The two have the same identifiers, so one reader does for both.
- The list has the rule of the site: items to plant, markers, quest items and keys, for the objectives on this map that are not done. Two changes: what is already planted is taken off, and a quest item still to be picked up on the same map is left out. Items to use (flares) are added.
- Many quests open after a number of quests of a trader, whichever they are (170 in the season). Rublens did not know this and showed them as open. They are now locked, and say how many are left.
- Not told by the tracker, so not checked: the chapters of the story and the loyalty levels a quest asks for. A few quests may show as open too early.
- The list is a panel, like the others: nothing comes up by itself over the map. The names of the squad are not beside the items, as the squad does not share its quests.

**Optional objectives (0.20.1).** 37 objectives with a place are optional, as the apartment of Glory to CPSU on Streets. They looked like the others, and were taken for wrong places. Their marker is smaller, and the card, the list of a number and the Quests panel say so. They are not hidden: many help to find the place of the next objective.

**Numbers and places (0.20.1).** A number was drawn exactly on its first marker, so that a quest seemed to have taken the place of its neighbours, and choosing one of these only lit the number. The number is now in the middle of its markers, and the quest brought out is drawn at its own places, over the numbers, unless its number is already there. Numbers that would touch make one. Checked at the same time: names, texts and places of the season quests are the same in TarkovTracker and tarkov.dev, but for a few (the bunker of Ice Cream Cones is right in TarkovTracker only).

**Mates in the same raid, not drawn (0.20.2).** Seen with two players, from the messages kept by the relay: every position had arrived within a few seconds, with the right map, but the raids were `5TRTH8` and `5TRTHH`, `5TN7L4` and `5TN7LT`, `5TSBB8` and `5TSBBH`. The identifier of the game was thought to be the same for everyone, and never compared between two real players: the test used one log for both. Only its last character differs. It is left out of the comparison, on the receiving side, so that the character of a mate never matters. In 217 raids of real logs, no two had the same first five characters.

**Session of the raid (0.20.3).** The rule of 0.20.2, all but the last character, came from three raids and did not hold: two mates had `5K7RKB` and `5K7R4M`, and did not see each other. A third one, out of a raid, saw them both. The short identifier is not meant to be compared. The same line of the log has `Sid`, the session on the server: its name, its number and its start. It is now sent too, encrypted as the rest, and compared first. The first characters of the short identifier, all but two, still count: for a mate on 0.20.2, who does not send the session (they still apply their own rule, so everyone has to update), and in case the session is not the same for everyone. In the logs of one player, 233 entries in a raid give 221 sessions and 221 different beginnings of four characters. The session itself was not compared between two real players.

**Messages of a day (0.20.2).** Seen the same evening: nothing left one player any more in the middle of the third raid. ntfy.sh takes 250 messages a day per address, and 242 of theirs were still on the relay. Of their 146 positions, 112 were sent while no mate was in the raid. A position is now kept while every mate is surely in another raid, or silent for 3 h. It leaves as soon as one of them can use it. A mate last heard before our raid began still gets the positions: past the limit, they receive but can no longer tell that they changed raid. So does one out of a raid, who may have died and still look. The start and the end of a raid, and the places shown, are always sent. On the messages of that day: 181 instead of 242 (155 with a shorter delay, which would leave out a mate who only looks). The limit is now written in the log.

**Relay of the project (0.20.2).** Fewer messages only put the limit off, so the default relay is now an ntfy server on the homelab of the project, next to the reports service.

| Option | Pros | Cons | Verdict |
|---|---|---|---|
| `ntfy.sh` | Nothing to run | 250 messages a day per address | Still possible, in the settings |
| **ntfy on the homelab** | Same protocol, already tried; 5,000 messages a day; 10 MB of memory | No squad when it is down | ✅ |
| Relay added to the reports service | One service | A streaming server to write | ❌ |

It only takes the topics that start with `rublens-`. Configuration: `server/relay/`. A squad meets on one relay: with schema 7, the settings that had `ntfy.sh` move to the new one, once. A mate on an older version stays on `ntfy.sh` and is not seen.

**Map shown last (0.20.3).** The window always asked for Customs when it opened, and saved it as the map shown last, which the keys of the stash use too. It now opens on the saved one.

**Alt+Tab to the map (0.20.3).** Windows sorts Alt+Tab by last use. The map is shown without the focus, so it was never used and stayed far in the list. With a setting, off by default as it is the only thing that takes the focus from the game, the map takes it for about 30 ms when the shortcut shows it over the game, then gives it back. Not tried in the game yet. It is done only if the game is in front, and only for the shortcut, never when a raid opens the map. The main program does it: Windows allows it to the one that received the key. When the game does not take the focus back at once, it is asked again through the thread of the map, and the map is hidden as a last resort. Not handled: the first F8 that starts the map, since its window comes too late. An Alt+Tab of our own was refused: it would change the choice of the player.

**Overview, plan and ticked objectives (0.21.0).** Asked by the user, from Stashlight: every map with its quests, what to bring, and ticking one step or one of three markers, sent to the tracker.

- *Local first.* A tick is written on the PC and counts at once, without a network or a token too. Only the main program talks to the tracker. It sends 3 s after the last click, so that three clicks on the same objective are one write: a free account has 100 a day.
- *Who writes what.* The map writes `steps_<mode>.json`, the main program writes `steps-sent_<mode>.json`. One writer per file: no lock. A tick counts over what the tracker says until it says the same, or for 10 min once accepted.
- *The site wins.* A tick remembers what the tracker said at the time. The progress is read again just before each sending: if it says something else since, it was changed on the site, and the tick is dropped instead of being written over it. This matters for ticks that wait for weeks, without a token able to write. Limit: two accounts cannot be told apart from one account with a new token, so ticks not sent yet go to the token of the mode, under the same rule.
- *Replaced files.* While one program replaces a file, Windows may tell the other that it does not exist (327 reads out of a tight loop during 20,000 replacements). The read is tried again, and a file that cannot be read is never taken for an empty one.
- *List of the quests.* A first version showed every step at once, with the number before the text: refused by the user, hard to read. Each quest is now one row with its progress, and a click shows its steps. The text of a step has the whole width, its number is under it, and a target at the right shows where it is. Several quests can be open, and none is at first.
- *Nothing moves under the cursor.* What is done leaves the list once the cursor leaves the panel.
- *Rights.* Writing needs a token with this right. Without it, the ticks stay on the PC and the panel says so. `progress.send_objectives` turns the sending off.
- *Objectives without a place.* Kills, extractions and some items to place have a map but no position (162 kills in the season data). They were not shown; they are in the panel now. Objectives valid on any map are not: they would be on every list.
- *Overview.* It replaces the menu of the maps. The order, most quests first, is fixed when it opens. It closes when a raid starts, and `map.overview` keeps it closed out of a raid too.
- *Small pictures.* Made here from the drawings already in the cache, or from the tiles at a low zoom, then kept as PNG. Measured in a debug build: 80 to 220 ms each, 800 ms for one whose tiles had to be downloaded, 3 ms once kept. Pictures from a site were not needed.
- *Stash.* The number held comes from the stash as Rublens last saw it. The secure container and the key tool are not in it, so a missing item may be there.
- Not tried: a write to a real account, and the panel during a raid.

**Mouse over a panel (0.15.2).** The background of the panels let the mouse through: the wheel scrolled the list of quests and zoomed the map behind. The panels now take the mouse.

**Screenshots removed after the raid (0.15.1).** Off by default, as it touches the files of the player. The main program does it, since the map may be closed. It takes the files whose name holds a position and a minute of the raid, and moves them to the Recycle Bin. A game that closes in a raid does not start it: its log stays as it was until the game starts again.

**Typing (0.15.1).** The window never takes the keyboard by itself. The fields waited for `Response::has_focus`, which is only true once the window has the keyboard, so nothing could be typed. A click on a field now asks for the keyboard; leaving the field or the window gives it back.

**List of quests (0.15.1).** One box per quest of the map. The quests that the tracker gives as open are ticked. The others are below, with what they wait for: quests, a level. A quest that asks for another one to be started is open only if that one can be started. Choices made by hand are kept for each game mode; those on finished quests last until the map closes. Without a tracker, all are in one list, unticked.

**Language of the map (0.15.1).** Extracts, quests, items and places follow the language of the interface, not the one of the game: the map is read, never compared with the screen. The names of places come from the `[places]` table of the locales. About a quarter of the quests have no translation in the source and stay in English.

**Shared settings file.** The application, the map and the settings window all write `config.toml`. Each reads it again before writing if it changed, and the settings window only writes what was changed in it.

**One look for every window (0.16.0).** Colors, fonts, panels, switches and the side menu are in `ui_kit.rs`: night blue, a colored line at the top of each panel, Bahnschrift (shipped with Windows 10 and 11, one file for every weight). The in-game card has the same colors. The old default font is always written in the configuration, so schema 6 replaces it once.

**"Keep" band.** Shown only when TarkovTracker confirms the need: without it, a quest done long ago would say "keep" forever. The card then keeps its short form.

**Sorting the stash, keys.** Two more views on the reader of the price labels, with their own shortcuts. To sell: barter items nobody needs, rounds not worth keeping, weapon parts if asked. Everything else is kept. The maps of the keys come from the `locks`, `padlocks` and `accessKeys` of the maps file (10 MB), read on a thread that keeps only the table. A key read without its full number is not guessed: the icons of the keys are alike.

**Search in the ammo chart.** It looks in every caliber and takes over the selection, which comes back when the search is emptied. The other rounds leave the table and stay as faint points. The scale does not change while typing.

**Remembering the stash.** Out of raid, a second reader looks at the stash twice a second and keeps what each cell holds, by game mode (`stash-<mode>.json` in the cache folder, ids and counts only). The scroll bar gives the number of the first row: 15.73 pixels a row at 1440p for a handle of 238, checked on a stash scrolled by 0, 3, 14 and 15 rows. So the images are not stitched. A row seen again replaces what was known; a shift of one or two rows is put right by the items already known; a stash that no longer looks like itself was sorted, and starts again.

Measured on four captures of a French stash (318 items): 82 % read for sure, nothing counted twice, every stack right. The others are mostly weapon parts that look alike: they count for nothing. A new screen takes 0.45 s, then 0.1 to 0.16 s for a full read; a look that finds nothing new takes a few milliseconds.

The first two rows of the stash never had a price label: the game adds a blue reflection there, and the borders were not recognized.

**One line per need.** Without the tracker, or on a doubtful read, the card added up all the hideout levels on one line, with their names cut short. Each level and each quest now always has its line and its amount: "×15", or "4/15" when the stash is known. The stash fills the first levels first, and the quests only take what was found in raid. The last line adds up those left out.

**Names read in the font of the game.** Windows OCR does not know this font. It read "M80" as "Maa", "UH-1" as "LIH—I", and nothing in ".45 ACP AP". Each case had got its own fix: a second size, a word repeated side by side, a list of confusions. Options compared:

- *More fixes on Windows OCR*: each one helps a few names and can break others.
- *An embedded OCR (PaddleOCR)*: about 25 MB, and it does not know the font either.
- *Comparing the picture with the letters of the game* (chosen): the names are a closed list, the font never changes, and the prices were already read this way.

`letters.rs` in `ts-vision` holds the 80 letters (15 KB of text, the mean of real captures) and walks the list of names as a tree. It gives a name of the list or nothing. The item frames, the tooltips and the titles share the same letters, at two sizes. A name is certain when the closest other name is far enough, all the more so as the text is dim, and when no letter touches it. The OCR is only used for what remains: a name partly hidden, a text that is not an item, a quest.

**Review before 0.16.0.** An independent review found defects, fixed with a test for each rule:

- A name that starts at the left edge of its cell fills it. When a longer name of the list starts the same way, nothing tells if it is cut: it is not sure any more. The last letter of a cut name must also fit as well as the others, because half an "A" reads as "F". Cost on 2,122 reads: "T-5000M", "SA58/FAL" and one "Toothpaste" now go through the Windows OCR or the tooltip.
- An empty cell of the stash needs the borders of the grid around it. The black body of a window opened over the stash was taken for empty cells. The borders are about 7 levels brighter than the cell between two rows, 15 between two columns: with 3 asked, 274 of 294 cells stay empty.
- The remembered stash only follows the mode the game reports, and an item that cannot be read no longer keeps the name of the one before it.
- The new shortcuts leave the ones the player had chosen.

**Measured** on 2,122 names of real captures (3440×1440, English and French), the whole chain before and after: 122 more reads are certain and one no longer is. On the 1,385 certain both times, the name is the same. The 52 closest calls were checked by eye: all right. A frame takes 3 ms and a tooltip 9 to 13 ms; the names are ready in 9 ms. The second size and the repeated words are gone. The rules that forgive the misreads of the OCR stay, for the names it still reads.

**Reading the network of the game: not done.** It is the only way to get the whole stash at once, containers included. It means a local proxy, a root certificate and the hosts file, on a connection that carries the session of the account, and the license of the game forbids it.

**Still to be tried** in a real raid: opening with the game in the foreground, two real players in the same raid.

---

Sources: [RatScanner](https://github.com/RatScanner/RatScanner) · [RatEye](https://github.com/RatScanner/RatEye) · [tarkov.dev schema](https://github.com/the-hideout/tarkov-api) · [Patch 1.3.5.0, GameLeap](https://www.gameleap.com/articles/escape-from-tarkov-1-3-5-0-patch-notes-all-changes) · [Patch 1.3.5.0, patched.gg](https://patched.gg/games/escape-from-tarkov/patch-1350) · [Tauri v2 for an overlay (DEV)](https://dev.to/manasightgg/why-i-chose-tauri-v2-for-a-desktop-overlay-in-2026-597h) · [Tarkov Bazaar](https://www.overwolf.com/app/chaisoft-tarkov_bazaar)

**Levels of the traders (0.16.1).** Reported by the user: level 2 on the pages of TarkovTracker, level 1 in Rublens. The answer of its API keeps the last value stored, while the pages work the level out from the character and the quests done.

| Source | For | Against | Kept |
|---|---|---|---|
| Level of the API | Nothing to do | Often old: 1 instead of 2 for six traders of seven | As a minimum |
| Same calculation as the pages: level of the character, reputation of the quests done, 0.20 from Edge of Darkness on | Follows the quests; the rules are in the tarkov.dev data | Up to 0.30 short, or 0.15 over, on the reputation shown by the pages | Without anything better |
| **Screens of the traders in the game** | The truth; one screen shows every trader | The player must open it once | First, unless a level is set by hand after it |

The badges are read by counting strokes (I, II, III) or by the solid foot of the crown, and the names with the letters of the game font: 9 traders in 27 ms on a real capture, nothing found on the other captures. Two reads in a row must agree. The latest of the two wins between a level set by hand and one read in the game: a level read replaces the one set by hand, which was often forgotten, once it is saved and when the logs tell the mode. Badges under 13 pixels (below 1600×900) are not read: a crown looks like III there. Two screens are read: the page of a trader (one row at the top) and the list of the traders (centered rows, larger names, no badge on a locked trader). I, II and the crown come from real captures; III was only checked on drawn badges, no capture of it was found.

**View of each map (0.16.1).** The window came back to its place, but the map started whole at each raid. Its center and zoom are now kept by map, in the cache rather than in the settings: they change at every drag, and each change of the settings makes the application read them again. They are written after one second at rest, and when the window closes.

**A game drawn smaller than its screen (0.16.2).** A player saw nothing on some items, and cards that came and went on others. On their pictures, the lines of the interface are 5/6, 1/2 and 1/6 of their color: a 1440p game stretched to a 4K screen, to 0.14 level near (1.5 to 3.5 for any other hypothesis). On five real captures stretched the same way, 81 names were read instead of 119.

| Option | For | Against | Kept |
|---|---|---|---|
| Wider color thresholds | Short | Every detector to loosen, more false finds, letters still blurred | No |
| Plain reduction of the capture | Simple | Lines stay blurred: nothing found on the pictures of the player | No |
| **Undo the stretch** (least squares on each axis) | The image of the game to a few levels: same names as native (119 for 119, one more and one less) | On a 4K screen: 2.5 ms for the zone of an item, 23 ms for a tooltip, 0.14 s for the whole window (four threads gained nothing) | Yes |

Everything read is in pixels of the game; only the cursor, the capture and the overlay know the screen (`ts-capture/src/stretch.rs`). The screen tells the size: the usual ones are undone then shown again on a 300×200 zone around the cursor, and the one that gives the same image is right. The settings of the game (`Graphics.ini`) are only the first guess, since they were wrong for that player. Measured on 44 captures: 6776 zones, native and stretched, none wrong; about a third are too plain to tell; 12 ms at most for a look, every 10 s once known (`ts-bench size`). Not covered: another shape than the screen (black bars), and a stretch that is not bilinear, which is refuted and read as before.

The icons of all the items with the same short name are compared, up to 40, or none: 26 are named "FMJ" and only 12 were compared, so the right one could be missing. Beyond 40 (sealed weapons, streaming drops), no price is shown rather than a guess.

Reviewed before 0.16.2. Fixed: a name shared by too many items passed for certain; the size was only looked for with the automatic scan on; another program over the game could turn a right size off (two looks at two places must now agree); the cursor was converted before the size was known.

## Reports of wrong reads (2026-12-29)

A screenshot sent by hand says neither the size the game draws at nor what was read. Shift+F7 on an item prepares a
report: the picture around the cursor as it is on the screen (before a stretch is undone), the text read, the item
matched, the sizes, the languages and the version. A window of its own process shows all of it; nothing leaves before
"Send". The draft is deleted from the disk as soon as the window has read it. A picture too heavy for the service is
cut around the cursor.

Service that receives them, on a home server behind a reverse proxy that does the HTTPS:

| Option | For | Against |
|---|---|---|
| **One Python file, standard library** (kept) | nothing to install or update besides Debian, easy to read | the limits and the pages are written by hand (tested) |
| Rust binary | same language as the application | a Linux build and its deployment for a few reports a day |
| GitHub issues | no server | an account for each player, or a token in the application; pictures made public |
| Hosted service (Sentry and the like) | dashboards | pictures of the players sent to a third party |

The application only talks to an `https` address (`report.url`). The service refuses any unknown field, limits each
sender, and never writes an address (the access log of the proxy is turned off). See `server/README.md`.

## Redesign of the windows (1.0.0, 2026-12-31)

Rules and values are in `DESIGN.md`; the code is in `theme.rs` (values) and `ui/` (components). Settings, ammo chart,
reports, raid map and overlay were redone in that order, one commit each. `ui_kit.rs`, the previous kit, is gone.

- egui is kept. It has no tabular figures and no blur; neither is needed, as the numbers use Geist Mono.
- The fonts are embedded (1 MB) so that every PC shows the same thing.
- The items are read by a thread when the settings open: the window no longer waits for them.
- The components are seen in every state with `rublens --gallery`, in debug builds only.
- Quests are white on the map. Gold stays for the player and for what is selected.
- The overlay only changed colors. The icon follows, drawn again with `ts-bench icon`.
- Ctrl+K palette: not kept for now.
