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
  const page = await browser.newPage({deviceScaleFactor: 2, locale: "en-US", timezoneId: "UTC"});
  page.setDefaultTimeout(4000);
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
  async function load(scene = "", colorScheme = "dark", width = 1140, height = 680) {
    await page.setViewportSize({ width, height });
    await page.emulateMedia({ colorScheme });
    await page.goto("about:blank");
    await page.goto("https://tempo.test/index.html?" + scene + "#capture");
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
  await load();
  await shot("dashboard", ".hub-dashboard");
  await shot("dashboard-mobile", ".hub-dashboard", [265,228,459,436]);
  await click(".hub-attention summary");
  await shot("decision", ".hub-attention textarea", [252,52,888,472]);
  await page.setViewportSize({width:485,height:840});
  await shot("decision-mobile", ".hub-attention textarea", [56,365,429,312]);
  await page.setViewportSize({width:1140,height:680});
  await page.locator(".hub-nav button").nth(1).click();
  await shot("roadmap", ".hub-board", [252,52,888,628]);
  await shot("roadmap-mobile", ".hub-board", [266,238,440,374]);
  await click(".rail-board");
  await page.setViewportSize({width:1140,height:770});
  await shot("board", ".task-title");
  await shot("board-mobile", ".task-title", [420,111,356,352]);
  const task = text => page.locator(".task-title").filter({hasText: text}).first().click();
  await page.setViewportSize({width:1140,height:910});
  await task("Launch Tempo");
  await shot("conversation", ".messages", [581,223,559,488]);
  await page.setViewportSize({width:420,height:960});
  await shot("conversation-mobile", ".messages", [56,327,364,420]);
  await load("", "light");
  await click(".rail-board");
  await click(".board-header .primary");
  await find(".editor-title").fill("Launch Tempo");
  await find(".editor-description").fill("Prepare the launch copy for Tempo, our portable speaker. Update the website and review everything before release.");
  await shot("brief", ".task-dialog", [230,142,680,396]);
  await page.setViewportSize({width:420,height:640});
  await shot("brief-mobile", ".task-dialog", [16,129,388,382]);
  await load("", "light", 1280, 740);
  await click(".rail-board");
  await task("Update the launch page");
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
  await click(".panel-toggle");
  await page.setViewportSize({width:420,height:960});
  await find(".messages").evaluate(el => el.scrollTop = el.scrollHeight);
  await shot("feedback-chat", ".messages", [56,418,364,283]);
  await load("", "light", 1100, 990);
  await page.locator(".hub-nav button").last().click();
  await click(".task-row .actions button:nth-child(2)");
  await shot("workflow", ".wf-step", [56,52,744,938]);
  await shot("workflow-mobile", ".wf-step", [190,294,519,690]);
  for (const scene of ["preorders", "waitlist"]) {
    await load(scene,"dark",1140,890);
    await click(".rail-board");
    await shot(scene+"-finished", ".task-title", [766,110,360,518]);
    await task("Launch Tempo");
    await shot(scene, ".messages", [581,300,559,414]);
    await page.setViewportSize({width:420,height:960});
    await find(".messages").evaluate(el => el.scrollTop = el.scrollHeight);
    await shot(scene+"-mobile", ".messages", [56,376,364,384]);
  }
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
  ` });
  await social.evaluate(async () => {
    await document.fonts.ready;
    await document.querySelector(".opening img").decode();
  });
  await social.screenshot({path:resolve(assets,"social.jpg"),quality:90});
} catch (error) {
  console.error(await browser.contexts()[0]?.pages()[0]?.locator("body").innerText());
  throw error;
} finally {
  await browser.close();
  rmSync(outDir, { recursive: true, force: true });
}
