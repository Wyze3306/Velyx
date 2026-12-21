// Draws every icon of the project from assets/logo/*.svg. Run it from the repository
// root, with Playwright and its Chromium browser available, after editing the logo.
const { readFileSync, writeFileSync } = require('node:fs');
const { chromium } = require('playwright');

const url = name => 'data:image/svg+xml;base64,' + readFileSync(`assets/logo/${name}.svg`).toString('base64');

// `fill` is the share of the picture taken by the mark, `plate` its dark rounded square.
async function draw(page, name, size, fill, plate) {
  const { png, pixels } = await page.evaluate(async ({ source, size, fill, plate }) => {
    const image = new Image(size * 4, size * 4);
    image.src = source;
    await image.decode();
    const canvas = new OffscreenCanvas(size, size);
    const c = canvas.getContext('2d');
    if (plate) {
      const light = c.createRadialGradient(size / 2, size * .3, 0, size / 2, size * .3, size * .72);
      light.addColorStop(0, '#3a2f68');
      light.addColorStop(1, '#17152b');
      c.fillStyle = light;
      c.beginPath();
      c.roundRect(0, 0, size, size, size * .22);
      c.fill();
    }
    const side = size * fill;
    c.drawImage(image, (size - side) / 2, (size - side) / 2, side, side);
    const bytes = new Uint8Array(await (await canvas.convertToBlob()).arrayBuffer());
    return { png: [...bytes], pixels: [...c.getImageData(0, 0, size, size).data] };
  }, { source: url(name), size, fill, plate });
  return { size, png: Buffer.from(png), pixels };
}

// Older readers want bitmaps for the small sizes and accept PNG for 256 only.
function bitmap({ size, pixels }) {
  const stride = Math.ceil(size / 32) * 4;
  const out = Buffer.alloc(40 + size * size * 4 + stride * size);
  [40, size, size * 2, 1 | 32 << 16, 0, size * size * 4].forEach((v, i) => out.writeUInt32LE(v, i * 4));
  for (let y = 0; y < size; y++) for (let x = 0; x < size; x++) {
    const from = ((size - 1 - y) * size + x) * 4, to = 40 + (y * size + x) * 4;
    const [r, g, b, a] = pixels.slice(from, from + 4);
    out.set([b, g, r, a], to);
    if (!a) out[40 + size * size * 4 + y * stride + (x >> 3)] |= 128 >> (x & 7);
  }
  return out;
}

function ico(images) {
  const head = Buffer.alloc(6 + images.length * 16);
  head.writeUInt16LE(1, 2);
  head.writeUInt16LE(images.length, 4);
  const data = images.map(i => i.size === 256 ? i.png : bitmap(i));
  let offset = head.length;
  images.forEach(({ size }, i) => {
    const at = 6 + i * 16;
    head.set([size % 256, size % 256, 0, 0, 1, 0, 32, 0], at);
    head.writeUInt32LE(data[i].length, at + 8);
    head.writeUInt32LE(offset, at + 12);
    offset += data[i].length;
  });
  return Buffer.concat([head, ...data]);
}

(async () => {
  const browser = await chromium.launch({ executablePath: process.env.CHROMIUM_PATH });
  try {
    const page = await browser.newPage();
    const save = async (file, ...how) => writeFileSync(file, (await draw(page, ...how)).png);
    await save('assets/icon.png', 'tone', 256, 1);
    await save('assets/icon_window.png', 'mark', 256, 1.06);
    await save('assets/icon_with_background.png', 'mark', 256, .74, true);
    await save('site/assets/velyx-icon.png', 'mark', 256, .74, true);
    await save('site/assets/velyx-mark.png', 'mark', 128, 1.06);
    const sizes = [];
    // The dark square would leave too few pixels to the mark in the small sizes.
    for (const size of [256, 128, 64]) sizes.push(await draw(page, 'mark', size, .74, true));
    for (const size of [48, 32, 24, 16]) sizes.push(await draw(page, 'mark', size, 1.06));
    writeFileSync('assets/velyx.ico', ico(sizes));
  } finally {
    await browser.close();
  }
})();
