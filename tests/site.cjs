// Run from the repository root with Playwright and its Chromium browser available.
const assert = require('node:assert/strict');
const path = require('node:path');
const { chromium } = require('playwright');

async function run(browser) {
  const page = await browser.newPage({ reducedMotion: 'reduce' });
  const errors = [];
  page.on('pageerror', e => errors.push(e.message));
  // Exercise an API outage and an offline build, without starting a server.
  await page.route('**/*', route => {
    const url = new URL(route.request().url());
    if (url.origin !== 'https://velyx.test') return route.abort();
    const file = url.pathname.substring(1) || 'index.html';
    return route.fulfill({ path: path.resolve('site', file) });
  });
  const $ = selector => page.locator(selector);
  const click = selector => $(selector).click();
  await page.goto('https://velyx.test/');
  await page.evaluate(() => document.fonts.ready);
  assert.equal(await $('html').getAttribute('lang'), 'en');
  assert.match(await $('.cta .primary').getAttribute('href'), /releases\/latest\/download\/Velyx\.exe$/);
  assert.deepEqual(await page.evaluate(() =>
    [...document.images].filter(el => !el.naturalWidth).map(el => el.src)), []);
  assert.deepEqual(await page.evaluate(() =>
    [...document.links].filter(a => a.origin === location.origin && a.hash &&
      !document.getElementById(a.hash.slice(1))).map(a => a.hash)), []);

  await click('#try');
  await click('.lc-go >> nth=0');
  assert.equal(await $('.lc-go.is-live').count(), 3);
  await click('#new');
  await $('#instance-name').fill('Test <b>name</b>');
  await click('#create .primary');
  assert.equal(await $('.lc-name b').first().textContent(), 'Test <b>name</b>');
  await click('#reset-instances');
  assert.equal(await $('.lc-go').count(), 4);
  await click('#theme');
  assert.equal(await $('#theme').getAttribute('aria-pressed'), 'true');
  await click('[data-panel=hud]');
  const frame = $('.widget').first();
  const pos = await frame.boundingBox();
  await frame.press('ArrowRight');
  assert.ok((await frame.boundingBox()).x > pos.x);
  await click('#reset-hud');
  assert.equal((await frame.boundingBox()).x, pos.x);
  await click('[data-panel=shaders]');
  const sample = () => page.evaluate(async () => {
    await new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)));
    return Array.from(document.querySelector('canvas').getContext('2d').getImageData(400, 40, 4, 4).data);
  });
  const original = await sample();
  await click('[data-shader=soleil]');
  const soleil = await sample();
  assert.notDeepEqual(original, soleil);
  await $('#intensity').press('Home');
  assert.notDeepEqual(await sample(), soleil);
  assert.equal(await $('#value').textContent(), '0%');

  assert.equal(await $('.mcard').count(), 8);
  await click('[data-mode=advanced]');
  assert.equal(await $('.mcard').count(), 70);
  assert.ok(await $('[data-id=auto_perspective]').isDisabled());
  await click('.chip[data-cat=hud]');
  assert.ok(await $('.mcard').count() < 70);
  await click('.chip[data-cat=all]');
  await $('#find').fill('fullbright');
  assert.equal(await $('.mcard').count(), 1);
  await click('.mcard');
  await click('#lang');
  await click('[data-lang=fr]');
  assert.equal(await $('.mcard .nm').textContent(), 'Clarté');
  assert.equal(await $('.mcard').getAttribute('aria-checked'), 'true');
  await page.reload();
  assert.equal(await $('html').getAttribute('lang'), 'fr');

  for (const language of ['fr','en']) {
    await click('#lang');
    await click('[data-lang=' + language + ']');
    for (const width of [320,360,390,430,560,561,740,768,900,930,1024,1366,1920]) {
      await page.setViewportSize({ width, height: 850 });
      const overflow = await page.evaluate(() => {
        const selectors = 'body,.head,.intro,.cta,.side,.workspace,.pane,.pane-title,#lc-rows, #grid,.explorer,.install-box,.block';
        return [...document.querySelectorAll(selectors)]
          .filter(el => el.clientWidth && el.scrollWidth > el.clientWidth+1)
          .map(el => [el.className || el.tagName, el.scrollWidth - el.clientWidth]);
      });
      assert.deepEqual(overflow, [], language + ' at ' + width + 'px ' + JSON.stringify(overflow));
    }
  }
  await page.setViewportSize({width:360,height:720});
  await click('#hamburger');
  await click('#nav [href="#faq"]');
  assert.equal(await $('#hamburger').getAttribute('aria-expanded'), 'false');
  await click('#faq summary >> nth=0');
  assert.ok(await $('#faq details').first().getAttribute('open') !== null);
  assert.deepEqual(errors, []);
  console.log('English and French, 13 widths, launch demo, HUD, filters, module catalogue and navigation OK');
}

(async () => {
  const browser = await chromium.launch({ executablePath: process.env.CHROMIUM_PATH });
  try { await run(browser); } finally { await browser.close(); }
})().catch(err => { console.error(err); process.exitCode = 1; });
