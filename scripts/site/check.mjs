import { createRequire } from "node:module";
import { mkdirSync } from "node:fs";
import assert from "node:assert/strict";
import { resolve } from "node:path";

const { chromium, webkit } = createRequire(process.env.PLAYWRIGHT_ROOT ? resolve(process.env.PLAYWRIGHT_ROOT, "package.json") : import.meta.url)("playwright");
const url = "http://127.0.0.1:4876/";
const out = resolve(".cache/site-review");
mkdirSync(out, { recursive: true });

async function check(browser, width, height, javascript) {
  const label = [browser.browserType().name(), width, javascript ? "interactive" : "no script"].join(" ");
  const page = await browser.newPage({
    viewport: { width, height }, javaScriptEnabled: javascript, reducedMotion: "reduce",
  });
  const errors = [];
  page.setDefaultTimeout(5000);
  page.on("pageerror", e => errors.push(e.message));
  page.on("response", r => { if (!r.ok()) errors.push(r.url()); });
  page.on("request", r => { if (!r.url().startsWith(url)) errors.push(r.url()); });
  // Capture the copy request without touching the reviewer's system clipboard.
  await page.addInitScript(() => Object.defineProperty(navigator, "clipboard", {
    value: { writeText: async text => { window.copied = text; } },
  }));
  const find = selector => page.locator(selector);
  const click = selector => find(selector).click();
  const visible = async selector => assert(await find(selector).isVisible(), selector);
  const fits = async () => assert.equal(await page.evaluate(() => document.documentElement.scrollWidth), width);
  await page.goto(url);
  await page.evaluate(() => document.fonts.ready);
  assert.equal(await find("h1").textContent(), "Orchestrate projects not agents");
  assert((await find(".opening").boundingBox()).y < height);
  await fits();
  assert.equal(await page.evaluate(() => document.getAnimations().length), 0);
  const save = async name => {
    if (browser.browserType() === chromium && javascript) {
      await page.screenshot({path: resolve(out, name + "-" + width + ".png")});
    }
  };
  assert(await find(".film video").evaluate(async video => {
    const poster = new Image();
    poster.src = video.poster;
    await poster.decode();
    return poster.naturalWidth > 0;
  }));
  assert.equal(await find(".film video").evaluate(video => video.controls), !javascript);
  assert.equal(await find(".film button").isVisible(), javascript);
  await save("hero");
  await page.evaluate(async () => {
    const images = [...document.querySelectorAll("main img")];
    images.forEach(img => { img.loading = "eager"; });
    await Promise.all(images.map(img => img.decode()));
  });
  if (javascript && browser.browserType() === chromium && [1440,390].includes(width)) {
    await page.screenshot({path: resolve(out, "homepage-" + width + ".png"), fullPage: true});
  }
  if (javascript) {
    await page.keyboard.press(browser.browserType() === webkit ? "Alt+Tab" : "Tab");
    await visible(".skip:focus-visible");
    await page.keyboard.press("Enter");
    await page.waitForURL(url+"#tour");
    // Reduced motion is on, so each press of Next step moves the workflow once.
    const status = async text => assert.match(await find(".run-status").textContent(), text);
    const tool = step => find("#step-" + step + " .tool").textContent();
    const pick = value => find("[name=provider][value=" + value + "]").check();
    for (const step of ["write", "page", "approval", "review"]) {
      await find("#step-" + step + " button").press("Enter");
      assert.equal(await find(".step.selected").getAttribute("id"), "step-" + step);
      assert.equal(await find(".cast fieldset").isVisible(), step !== "approval");
    }
    const advice = () => find(".advice").textContent();
    assert.equal(await advice(), "");
    await pick("grok");
    assert.equal(await tool("review"), "Grok");
    assert.match(await advice(), /both use xAI.*runs either way/);
    await fits();
    await save("advice");
    await find("[name=provider]:checked").press("ArrowRight");
    assert.equal(await tool("review"), "OpenCode");
    assert.equal(await advice(), "");
    await click("#step-write button");
    await pick("opencode");
    assert.equal(await advice(), "");
    await click("#run");
    await status(/Writer, on OpenCode/);
    for (const text of [/goes back to the writer/, /round 2 of 3/, /It passes/, /Web, on Codex/]) {
      await click("#run");
      await status(text);
    }
    await find("#run").press("Enter");
    await status(/waiting for you/);
    assert(await find("#approve").evaluate(el => el === document.activeElement));
    assert.equal(await find("#step-review .visits").textContent(), "×2");
    await fits();
    await save("approval");
    await click("#changes");
    await status(/changes you asked for/);
    await click("#run");
    await status(/waiting for you/);
    await click("#approve");
    await status(/^Approved/);
    await visible(".done.visited");
    await click("#run");
    await status(/is writing the copy/);
    assert.equal(await find(".visits:visible").count(), 0);
    await find(".inside img").first().press("Enter");
    await visible("dialog");
    await page.keyboard.press("Escape");
    assert(!await find("dialog").isVisible());
    await click('.platforms a[href="#omarchy"]');
    await click("#omarchy button");
    assert.equal(await page.evaluate(() => window.copied), await find("#omarchy-commands").textContent());
    await fits();
    await click('.platforms a[href="#linux"]');
    for (const arch of ["aarch64", "x86_64"]) {
      await find("#linux-architecture").selectOption(arch);
      const group = find("[data-arch]:visible");
      assert.equal(await group.getAttribute("data-arch"), arch);
      for (const link of await group.locator("a").all()) {
        assert.match(await link.textContent(), /coming soon/);
        assert.equal(await link.getAttribute("href"), "https://github.com/jorgegorka/sonata/releases");
      }
      await fits();
    }
    await click('.platforms a[href="#macos"]');
  } else {
    assert.equal(await find(".step:visible").count(), 4);
    assert.deepEqual(await find(".tool").allTextContents(), ["Grok", "Claude Code", "Codex"]);
    assert(!await find(".desk").isVisible());
    assert.equal(await find("[data-platform]:visible").count(), 3);
    assert.equal(await find("[data-arch]:visible").count(), 2);
  }
  await visible("#macos [data-asset$=dmg]");
  assert(!await find("[data-binary-install]").isVisible());
  for (const link of await find("#macos [data-asset]").all()) {
    const response = await page.request.head(new URL(await link.getAttribute("href"), url).href);
    assert(response.ok() && Number(response.headers()["content-length"]) > 0);
  }
  await click("summary");
  await visible("#setup-commands");
  await fits();
  assert.deepEqual(errors, []);
  await page.close();
  console.log("PASS", label);
}

async function motion(browser) {
  const page = await browser.newPage({ reducedMotion: "no-preference" });
  await page.goto(url);
  await page.locator(".actions .violet").click();
  await page.waitForURL(url + "#tour");
  await page.waitForFunction(() => Math.abs(document.querySelector("#tour").getBoundingClientRect().top) < 2);
  // The workflow moves on by itself.
  await page.locator("#run").click();
  await page.waitForSelector("#step-review.current");
  await page.close();
  console.log("PASS", browser.browserType().name(), "motion");
}

// Nothing of the film is downloaded until the visitor presses play.
async function film(browser) {
  const page = await browser.newPage();
  let asked = 0;
  page.on("request", r => { if (r.url().endsWith("film.mp4")) asked++; });
  await page.goto(url, { waitUntil: "networkidle" });
  assert.equal(asked, 0);
  await page.locator(".film button").press("Enter");
  await page.waitForFunction(() => document.querySelector(".film video").currentTime > 1);
  const state = await page.locator(".film video").evaluate(v => [v.controls, v.muted, Math.round(v.duration), v.videoWidth, v === document.activeElement]);
  assert.deepEqual(state, [true, false, 90, 1920, true]);
  assert(!await page.locator(".film button").isVisible());
  await page.close();
  console.log("PASS", browser.browserType().name(), "film");
}

// Every check has its own page, so they run side by side. The motion check needs the browser to itself:
// scrolling and timers slow down while other pages are busy.
for (const engine of process.argv.includes("--webkit") ? [chromium, webkit] : [chromium]) {
  const browser = await engine.launch(engine === chromium ? { channel: "chrome" } : {});
  console.log(engine.name(), browser.version());
  try {
    await motion(browser);
    // Playwright's WebKit has no server ranges to stream from here, so only Chrome plays the film.
    if (engine === chromium) await film(browser);
    const runs = [];
    for (const [width, height] of [[1440,900], [1280,800], [768,1024], [390,844], [320,568]]) {
      runs.push(check(browser, width, height, true));
      if (width === 1440 || width === 320) runs.push(check(browser, width, height, false));
    }
    const failed = (await Promise.allSettled(runs)).filter(run => run.status === "rejected");
    for (const { reason } of failed) console.error(reason);
    if (failed.length) process.exitCode = 1;
  } finally {
    await browser.close();
  }
}
