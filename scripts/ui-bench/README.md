# Board and drawer benchmark

Use separate unmodified reference (de25fbf) and candidate checkouts with dependencies installed in each app directory. Run from scripts/ui-bench. The build uses each checkout's production Vite configuration and substitutes local fixtures for Tauri commands. No bot or project files are required. The macOS probe uses a private WebKit process selector for local diagnostics only. It has a separate Cargo workspace and identifier, and must never ship with Sonata.

```sh
export SONATA_DATA_DIR="$(mktemp -d)" SONATA_BOTS_ROOT="$(mktemp -d)"
node build.mjs base /path/to/reference/app
node build.mjs solid ../../app
npm install --no-save --prefix ./results/tools playwright@1.66.0
export PLAYWRIGHT_ROOT="$PWD/results/tools"
results/tools/node_modules/.bin/playwright install webkit
node browser.mjs base
node browser.mjs solid
sh pack.sh
python3 measure.py results/comparison.jsonl
```

Chrome must be installed. For a reference-only smoke test omit the Solid commands and pass --baseline to measure.py. Use a fresh output filename, or pass --summary to read an existing log. Rebuild the probe after changing either build. Run without other heavy activity on the same display and power settings. The browser check exercises 50 cards and captures the board and drawer for all 36 size, theme and language combinations per engine. Compare matching PNGs under results. The Omarchy palette is synthetic.

Each release launch uses a new 1100×720 WebView. The runner reverses candidate order each round for five rounds at 50, 200 and 500 tasks per project. Startup measures loading the instrumented frontend through the first populated board. Three warm-up inputs precede 30 inputs, 20 inputs with status and message events, ten background event pairs and five drawer close/reopen cycles. The final project round trip checks draft isolation and restoration. Inputs are synthetic and spaced two animation frames apart. Reported p95 pools dispatch-to-next-frame durations. WebContent CPU and end-of-stage RSS are medians, with CPU ticks converted via the host timebase. Card construction and taskExecution calls are separate counters. In Solid, check reactive computations as well as component construction.

This workload cannot verify native IPC latency, sustained memory use, real keyboard input or production desktop startup. Record live backend and sustained-session results separately.

To audit test coverage run the following from app. Keep test names and paths stable, or document and implement an explicit mapping for moved tests. The audit checks names and multiplicity. Review assertions independently.

```sh
npm test -- --reporter=json --outputFile=../vitest.json
python3 ../scripts/ui-bench/coverage.py ../vitest.json
```

For the shell checks, run `node build.mjs shell ../../app` followed by `node browser.mjs shell`. This checks project selection, navigation, localized project management and native dialog dismissal in both browsers. It skips card instrumentation and performance measurement.

Use `node browser.mjs solid board` after building the Solid fixture to check ten active and ten background events against 200 cards before running the long comparison.

Use `python3 compare.py` with ImageMagick installed to identify varying screenshot pairs. Moving the pointer off the card before capturing the drawer avoids measuring a hover underline during navigation.

## Canvas interactions

Run `node build.mjs flow ../../app` followed by `node browser.mjs flow` to exercise the editor with
a two-step fixture in Chrome and WebKit. It checks continuous typing into the inspector, selection,
mouse dragging, arrow-key movement, saving a definition, reloading, adding a step, deleting it,
drawing a connection and editing its outcome. This test stores its own JSON in an ephemeral browser
context. Tauri and SQLite compatibility must be verified separately.
