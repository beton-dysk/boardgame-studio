// End-to-end check of the civ-draft client: create a room with bots, play a
// full game, reload mid-game (reconnect), and finish on the score table. Four
// full games run: with card-forge graphics and with card-forge blocked (text
// fallback), each on a desktop viewport (1440x900: full-screen table, no page
// scroll) and on a phone viewport (compact stack).
//
// Screenshots (lobby, room, table mid-game, choice sheet, score table) go to
// $OUT. Only the text-fallback runs (`civ-*.jpg`) are committed under
// web/e2e/screenshots/: card-forge draws friends' photos and Polish card
// names, which must never enter this repository. The `forge-*` runs are
// asserted but their screenshots stay local.
//
// Not part of `npm test` (it needs a running server and a browser). Run it
// with the Playwright image next to a server container, e.g.:
//   docker run --rm --name labtmp-bgs-e2e --network container:<server> \
//     -e OUT=/out -v "$PWD/web/e2e:/e2e:ro" -v "$PWD/.lab/e2e-out:/out" \
//     -w /tmp mcr.microsoft.com/playwright:v1.65.2-noble \
//     sh -c 'npm i -s playwright@1.65.2 && cp /e2e/play.mjs . && BASE=http://localhost:8080 node play.mjs'
// (The script is copied next to node_modules because ESM resolves packages
// from the script's own directory.) Without Docker: build `web/` and the
// server, run `STATIC_DIR=web/dist boardgame-server`, install `playwright`
// in an empty directory and run this file from there with BASE and OUT set.
// Screenshots go to $OUT (default /e2e/out).

import { chromium, devices } from 'playwright';
import { mkdirSync } from 'node:fs';

const BASE = process.env.BASE ?? 'http://localhost:8080';
const OUT = process.env.OUT ?? '/e2e/out';
mkdirSync(OUT, { recursive: true });

function check(cond, msg) {
  if (!cond) throw new Error(`check failed: ${msg}`);
  console.log(`ok - ${msg}`);
}

const VIEWPORTS = {
  desktop: { viewport: { width: 1440, height: 900 } },
  phone: { ...devices['iPhone 13'] },
};

async function shot(page, name, opts = {}) {
  await page.screenshot({ path: `${OUT}/${name}.jpg`, type: 'jpeg', quality: 82, ...opts });
}

/** Rectangles of the first element matching each selector (null when missing). */
async function boxes(page, selectors) {
  const out = {};
  for (const s of selectors) out[s] = await page.locator(s).first().boundingBox();
  return out;
}

async function checkLayout(page, kind, over = false) {
  const m = await page.evaluate(() => ({
    sw: document.documentElement.scrollWidth,
    sh: document.documentElement.scrollHeight,
    w: window.innerWidth,
    h: window.innerHeight,
  }));
  check(m.sw <= m.w, `${kind}: no horizontal page scroll (${m.sw} <= ${m.w})`);
  if (kind === 'desktop' && !over) {
    check(m.sh <= m.h, `desktop: the table fits the viewport, no page scroll (${m.sh} <= ${m.h})`);
    const b = await boxes(page, ['.nb-left', '.nb-right', '.hand', 'section.own', 'section.status']);
    check(b['.nb-left'].x + b['.nb-left'].width <= b['.hand'].x + 1, 'desktop: left neighbour sits left of the hand');
    check(b['.nb-right'].x >= b['.hand'].x + b['.hand'].width - 1, 'desktop: right neighbour sits right of the hand');
    check(b['section.own'].y >= b['.hand'].y + b['.hand'].height - 1, 'desktop: own city is below the hand');
    check(b['.hand'].width > 600, `desktop: the hand strip uses the width (${Math.round(b['.hand'].width)}px)`);
    const cards = await page.locator('.hand-card').count();
    const sc = await page.locator('.hand').evaluate((el) => el.scrollWidth <= el.clientWidth + 1);
    check(sc || cards === 0, 'desktop: the whole hand fits without scrolling');
  }
}

async function play(browser, { blockForge, tag, fullGame, device }) {
  const context = await browser.newContext({ ...VIEWPORTS[device], deviceScaleFactor: device === 'desktop' ? 1 : 2 });
  const page = await context.newPage();
  const errors = [];
  page.on('pageerror', (e) => errors.push(String(e)));
  if (blockForge) await page.route(/card-forge/, (r) => r.abort());

  await page.goto(BASE);
  await page.fill('input[placeholder="Twoje imię"]', 'Tester');
  if (!blockForge) await page.waitForSelector('.style-switch', { timeout: 30_000 }).catch(() => {});
  await shot(page, `${tag}-1-lobby`);
  await page.click('button:has-text("Utwórz pokój")');
  await page.waitForURL(/\/r\/[A-Z0-9]{5}$/);
  const start = page.locator('button:has-text("Rozpocznij grę")');
  await start.waitFor();
  await page.waitForFunction(() => !document.querySelector('button.primary')?.disabled);
  await shot(page, `${tag}-2-room`);
  await start.click();
  await page.locator('.hand-card').first().waitFor();

  if (!blockForge) {
    // card-forge renders asynchronously; wait for the first <cf-card>.
    await page.waitForSelector('cf-card', { timeout: 30_000 });
    await page.waitForTimeout(2500);
    check((await page.locator('.hand cf-card').count()) > 0, `${tag}: hand cards render via card-forge`);
    check((await page.locator('.board cf-card').count()) === 1, `${tag}: wonder board renders via card-forge`);
    check((await page.locator('.token cf-card').count()) > 0, `${tag}: tokens render via card-forge`);
    const styles = await page.locator('.style-switch option').count();
    check(styles >= 2, `${tag}: style switch offers ${styles} styles`);
  } else {
    await page.waitForTimeout(1500);
    check((await page.locator('.hand .fallback').count()) > 0, `${tag}: text fallback without card-forge`);
  }
  if (fullGame) await checkLayout(page, device);

  let moves = 0;
  let reloaded = false;
  let shotMid = false;
  for (let i = 0; i < 400; i++) {
    if (await page.locator('section.scores').count()) break;
    const yourTurn = await page.locator('section.status.your-turn').count();
    if (!yourTurn) {
      await page.waitForTimeout(150);
      continue;
    }
    if (fullGame && moves === 8 && !shotMid) {
      // Mid-game: the own city has buildings, the neighbours too.
      shotMid = true;
      await page.waitForTimeout(2000);
      await shot(page, `${tag}-3-table`, { fullPage: device === 'phone' });
      await checkLayout(page, device);
      if (device === 'desktop') {
        await page.click('.side-toggle');
        await page.waitForTimeout(600);
        await shot(page, `${tag}-3-table-panel`);
        check((await page.locator('table.players tbody tr').count()) >= 3, 'desktop: the side panel lists the players');
        await page.click('.side-toggle');
        await page.waitForTimeout(300);
      } else {
        await page.click('.side-toggle');
        check((await page.locator('table.players').isVisible()), 'phone: the side panel opens');
        await page.click('.side-toggle');
      }
    }
    const cards = page.locator('.hand-card');
    const n = await cards.count();
    // Prefer a card that can be built for free or paid; otherwise the first.
    let pick = 0;
    for (let c = 0; c < n; c++) {
      const badge = await cards.nth(c).locator('.badge').first().getAttribute('class');
      if (badge && /b-(chain|free|paid)|ok/.test(badge)) {
        pick = c;
        break;
      }
    }
    await cards.nth(pick).click();
    await page.locator('.sheet').waitFor();
    if (moves === 0) {
      await page.waitForTimeout(800);
      await shot(page, `${tag}-4-sheet`);
    }
    await page.locator('.sheet .move').first().click();
    moves++;
    await page.waitForTimeout(200);

    if (fullGame && moves === 10 && !reloaded) {
      reloaded = true;
      await page.reload();
      await page.locator('section.status').waitFor();
      check(true, `${tag}: reload reconnects to the running game`);
    }
    if (!fullGame && moves >= 3) break;
  }

  if (fullGame) {
    await page.locator('section.scores').waitFor({ timeout: 30_000 });
    const rows = await page.locator('section.scores tbody tr').count();
    check(rows === 8, `${tag}: score table lists 8 rows (7 categories + total)`);
    check(moves >= 18, `${tag}: played ${moves} moves`);
    await page.waitForTimeout(1500);
    await shot(page, `${tag}-5-scores`, { fullPage: device === 'phone' });
    await checkLayout(page, device, true);
  } else {
    check(moves >= 3, `${tag}: played ${moves} moves without card-forge`);
  }
  check(errors.length === 0, `${tag}: no page errors (${errors.join('; ')})`);
  await context.close();
}

const browser = await chromium.launch();
try {
  await play(browser, { blockForge: false, tag: 'forge-desktop', fullGame: true, device: 'desktop' });
  await play(browser, { blockForge: false, tag: 'forge-phone', fullGame: true, device: 'phone' });
  await play(browser, { blockForge: true, tag: 'civ-desktop', fullGame: true, device: 'desktop' });
  await play(browser, { blockForge: true, tag: 'civ-phone', fullGame: true, device: 'phone' });
} finally {
  await browser.close();
}
