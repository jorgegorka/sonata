import { createRequire } from "node:module";
import { mkdtempSync, rmSync, readFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const require = createRequire(process.env.PLAYWRIGHT_ROOT ? resolve(process.env.PLAYWRIGHT_ROOT, "package.json") : import.meta.url);
const { chromium } = require("playwright");
const sharp = require("sharp");
const here = fileURLToPath(new URL(".", import.meta.url));
const root = resolve(here, "../../app");
const { build } = await import(pathToFileURL(createRequire(resolve(root, "package.json")).resolve("vite")));
const outDir = mkdtempSync(resolve(tmpdir(), "tempo-"));
const assets = resolve(here, "../../site/assets");
const browser = await chromium.launch({ channel: "chrome" });
try {
  await build({
    root, base: "./", logLevel: "error", build: { outDir },
    plugins: [{
      name: "tempo", enforce: "pre",
      resolveId(id) { if (id.startsWith("@tauri-apps/")) return resolve(here, "tempo.js"); },
    }],
  });
  // Each group has its own page, so they can be captured side by side. Name groups to capture only those.
  async function open() {
    const page = await browser.newPage({deviceScaleFactor: 2, locale: "en-US", timezoneId: "UTC"});
    page.setDefaultTimeout(8000);
    await page.addInitScript(() => { if (location.origin === "https://tempo.test") localStorage.clear(); });
    const errors = [];
    page.on("pageerror", e => errors.push(e));
    await page.clock.setFixedTime(new Date("2026-06-08T10:00:00Z"));
    await page.route("**/*", route => {
      const url = new URL(route.request().url());
      return url.origin === "https://tempo.test" && /^\/[\w./-]+$/.test(url.pathname)
        ? route.fulfill({ path: outDir + url.pathname }) : route.abort();
    });
    const find = selector => page.locator(selector).first();
    const click = selector => find(selector).click();
    async function load(colorScheme = "dark", width = 1140, height = 680) {
      await page.setViewportSize({ width, height });
      await page.emulateMedia({ colorScheme });
      await page.goto("https://tempo.test/index.html#capture");
      await find(".hub-dashboard").waitFor();
    }
    async function shot(name, selector, crop) {
      await find(selector).waitFor();
      await page.mouse.move(0, 0);
      await page.waitForTimeout(420);
      if (errors.length) throw errors[0];
      if (await page.locator(".error:visible, .task-owes, .wf-problems .error-text").count()) {
        throw Error("Unexpected error in " + name);
      }
      const png = await page.screenshot({ animations: "disabled" });
      const output = sharp(png);
      if (crop) {
        const [left, top, width, height] = crop.map(v => v * 2);
        output.extract({left, top, width, height});
      }
      await output.webp({quality: 90}).toFile(resolve(assets, name + ".webp"));
      console.log(name);
    }
    return { page, find, click, load, shot };
  }
  const groups = {
    async project({ page, click, load, shot }) {
      await load();
      await shot("dashboard", ".hub-dashboard");
      await shot("dashboard-mobile", ".hub-dashboard", [265,228,459,436]);
      await click(".rail-board");
      // The film's poster has the film's 16:9 shape.
      await page.setViewportSize({width:1140,height:641});
      await shot("film-poster", ".task-title");
    },
    async run({ page, load, shot }) {
      await load("dark", 1140, 1240);
      await page.locator(".hub-attention button").filter({ hasText: "Tempo website" }).click();
      await shot("run", ".wf-current", [544,432,574,724]);
      await shot("run-mobile", ".wf-current", [632,631,380,508]);
    },
    async feedback({ page, find, click, load, shot }) {
      await load("light", 1280, 740);
      await click(".rail-board");
      await page.locator(".task-title").filter({ hasText: "Update the launch page" }).first().click();
      await click(".drawer .panel-toggle");
      // The desktop runtime places a native webview here. Render the offline sample page in its place.
      await find(".browser-page").evaluate((slot, html) => {
        const frame = document.createElement("iframe");
        frame.style.cssText = "border:0;width:100%;height:100%";
        frame.srcdoc = html;
        slot.append(frame);
      }, readFileSync(resolve(here, "speaker.html"), "utf8"));
      await shot("feedback", ".browser-page");
      await shot("feedback-mobile", ".browser-page", [801,0,479,740]);
    },
    async editor({ page, click, load, shot }) {
      await load("light", 1140, 940);
      await page.locator(".hub-nav button").last().click();
      await click(".task-row .actions button:nth-child(2)");
      await page.locator(".wf-step", { hasText: "Review the copy" }).click();
      await shot("workflow", ".wf-panel fieldset", [56,52,1084,888]);
      await shot("workflow-mobile", ".wf-panel fieldset", [345,274,294,666]);
    },
    async bot({ page, load, shot }) {
      await load("light", 1140, 940);
      await page.locator(".sidebar > button").nth(2).click();
      await page.locator(".bot-card", { hasText: "@editor" }).click();
      await shot("bot", ".editor-page", [220,66,756,662]);
      await page.setViewportSize({ width: 480, height: 940 });
      await shot("bot-mobile", ".editor-page", [56,60,424,680]);
    },
  };
  const names = process.argv.slice(2);
  const wanted = names.length ? names.filter(name => name !== "social") : Object.keys(groups);
  await Promise.all(wanted.map(async name => {
    const view = await open();
    try {
      await groups[name](view);
    } catch (error) {
      console.error(name, await view.page.locator("body").innerText());
      throw error;
    }
  }));
  if (!names.length || names.includes("social")) {
    // Compose the sharing image from the same type, illustration and current board.
    const social = await browser.newPage({ viewport: { width: 1200, height: 630 }, reducedMotion: "reduce" });
    await social.goto(pathToFileURL(resolve(assets, "../index.html")).href);
    await social.addStyleTag({ content: `
      header { justify-content:center; padding: 18px 0 0 }
      nav, .actions, .hero p { display:none }
      .hero { padding-top: 20px }
      .overture { padding-bottom: 60px }
      .score { top: 10%; bottom: -40% }
      .opening { width: 73% }
      .film button { display: none }
    ` });
    await social.evaluate(async () => {
      await document.fonts.ready;
      const poster = new Image();
      poster.src = document.querySelector(".film video").poster;
      await poster.decode();
    });
    await social.screenshot({path:resolve(assets,"social.jpg"),quality:90});
  }
} finally {
  await browser.close();
  rmSync(outDir, { recursive: true, force: true });
}
