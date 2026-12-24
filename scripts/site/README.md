# Sonata homepage

Only `site/` goes to GitHub Pages. Preview it from the repository root with
`python3 -m http.server 4876 --bind 127.0.0.1 --directory site`, then open
<http://127.0.0.1:4876/>. The homepage has no build step or runtime dependencies.

## Refresh the product images

Use macOS with Google Chrome, Node 22.12+ and the locked app dependencies
(`npm ci --prefix app` if needed). Run the following from the repository root.
Keep the capture tools outside the deployed folder and the desktop app.

```sh
export PLAYWRIGHT_ROOT="$PWD/.cache/site-tools"
npm install --prefix "$PLAYWRIGHT_ROOT" playwright@1.66.1 sharp@0.35.6
node scripts/site/capture.mjs
```

Name one or more groups to refresh only those: `project`, `run`, `feedback`,
`editor`, `bot` or `social`. For example, `node scripts/site/capture.mjs editor bot`.

The script builds the real SolidJS entry point in a temporary directory.
It adapts the fixtures in `scripts/ui-bench` by replacing Tauri imports at build
time. The Playwright page serves only that local build and uses a fixed clock,
English labels and 2× resolution. It never opens the installed app or connects
to a provider. Edit `tempo.js` for the project, workflow and run. The interactive
workflow in `site/index.html` and `site/script.js` uses the same steps, bots and
tools, so change them together.
The app renders its own browser controls. An offline frame with `speaker.html`
fills the space where Tauri would place the native webview.

The script replaces the WebP files and renders the 1200 × 630 social JPEG from
the homepage. Inspect both themes, the message boundaries, and all mobile crops
after a UI change. Crop rectangles use CSS pixels, in left, top, width, height
order. Keep image and source dimensions in `site/index.html` in sync.

The hero plays `site/assets/film.mp4`, a 90-second film with music (H.264 1080p60,
AAC). It is made outside this repository, from the same Tempo project, so replace
the file by hand when the app's look changes. The `project` group captures its
poster. The page downloads the film only when a visitor presses play. Safari and
seeking need a server with range requests: GitHub Pages has them, the Python
preview server does not.

Compare the version in the tools section with `app/package.json` and the download copy with
`site/release.json`, `site/updates/linux-x86_64-arch.json` and `CHANGELOG.md`.
Keep the release renderer's `data-asset`, `data-release-notes` and
`data-binary-install` hooks. The renderer sets labels, links and installer
visibility before publication. Capturing and testing leave release files alone.

Typography uses Fontsource's Latin DM Sans variable weight and Instrument Serif
400 italic. Both SIL Open Font Licenses are in `site/assets/fonts/`.

## Check the page

With the preview server running and the environment variable above set, run

```sh
node scripts/site/check.mjs
python3 -m unittest discover -s scripts/tests
```

For a second engine, run `"$PLAYWRIGHT_ROOT/node_modules/.bin/playwright" install webkit`
and then `node scripts/site/check.mjs --webkit`. The checks use the current
Mac-only desktop release, run the workflow through both approval answers, change
providers, simulate clipboard writes,
verify keyboard and script-free access and save review PNGs in
`.cache/site-review/`. The Python tests cover additional release configurations.

Run Lighthouse against the local server with

```sh
npx --yes lighthouse@13.9.1 http://127.0.0.1:4876/ --chrome-flags="--headless" --only-categories=performance,accessibility --output-path=.cache/site-review/mobile.html
npx --yes lighthouse@13.9.1 http://127.0.0.1:4876/ --chrome-flags="--headless" --preset=desktop --only-categories=performance,accessibility --output-path=.cache/site-review/desktop.html
```
