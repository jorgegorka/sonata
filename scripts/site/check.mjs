import { createRequire } from "node:module";
import { mkdirSync } from "node:fs";
import assert from "node:assert/strict";
import { resolve } from "node:path";

const { chromium, webkit } = createRequire(process.env.PLAYWRIGHT_ROOT ? resolve(process.env.PLAYWRIGHT_ROOT, "package.json") : import.meta.url)("playwright");
const url = "http://127.0.0.1:4876/";
const out = resolve(".cache/site-review");
mkdirSync(out, { recursive: true });

async function check(browser, width, height, javascript) {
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
  await page.locator(".opening img").evaluate(img => img.decode());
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
    if (width > 900) {
      await find(".chapters button").first().press("ArrowRight");
      await visible("#plan");
      await page.keyboard.press("Home");
      await visible("#brief");
    }
    await click("#brief .view-picker button:last-child");
    await visible('[data-view="Conversation"]');
    await find('[data-view="Conversation"] img').press("Enter");
    await visible("dialog");
    await page.keyboard.press("Escape");
    assert(!await find("dialog").isVisible());
    if (width > 900) await click("#brief .next");
    await click("#plan .view-picker button:last-child");
    await visible('[data-view="Task board"]');
    if (width > 900) await click("#plan .next");
    for (const choice of ["preorders", "waitlist"]) {
      await click('[data-choice="'+choice+'"]');
      const group = '.views[data-result="'+choice+'"]';
      await visible(group);
      assert.equal(await find("#result .views:visible").count(), 1);
      assert((await find(group+" picture img").getAttribute("src")).endsWith(choice+".webp"));
      await save(choice);
      await click(group+" .view-picker button:last-child");
      await visible(group+" > img");
      await fits();
      if (choice === "preorders") await click(".revise");
    }
    await click("#restart");
    await visible('[data-view="New task"]');
    assert.equal(await find('[data-choice][aria-pressed=true]').count(), 0);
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
    assert.equal(await find(".stage article:visible").count(), 4);
    assert.equal(await find("#result .views:visible").count(), 2);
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
  console.log("PASS", width, javascript ? "interactive" : "no script");
}

for (const engine of process.argv.includes("--webkit") ? [chromium, webkit] : [chromium]) {
  const browser = await engine.launch(engine === chromium ? { channel: "chrome" } : {});
  console.log(engine.name(), browser.version());
  try {
    const page = await browser.newPage({ reducedMotion: "no-preference" });
    await page.goto(url);
    await page.locator(".actions .violet").click();
    await page.waitForURL(url + "#tour");
    await page.waitForFunction(() => Math.abs(document.querySelector("#tour").getBoundingClientRect().top) < 2);
    await page.locator(".workflow").scrollIntoViewIfNeeded();
    await page.waitForSelector(".workflow.play");
    await page.close();
    for (const [width, height] of [[1440,900], [1280,800], [768,1024], [390,844], [320,568]]) {
      await check(browser, width, height, true);
      if (width === 1440 || width === 320) await check(browser, width, height, false);
    }
  } finally {
    await browser.close();
  }
}
