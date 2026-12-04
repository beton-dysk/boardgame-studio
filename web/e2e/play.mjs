// End-to-end check on a phone viewport: create a room with bots, play a full
// game, reload mid-game (reconnect), and finish on the score table. A second
// run blocks card-forge to check the text fallback.
//
// Not part of `npm test` (it needs a running server and a browser). Run it
// with the Playwright image next to a server container, e.g.:
//   docker run --rm --name labtmp-bgs-e2e --network container:<server> \
//     -e OUT=/out -v "$PWD/web/e2e:/e2e:ro" -v "$PWD/.lab/e2e-out:/out" \
//     -w /tmp mcr.microsoft.com/playwright:v1.65.2-noble \
//     sh -c 'npm i -s playwright@1.65.2 && cp /e2e/play.mjs . && BASE=http://localhost:8080 node play.mjs'
// (The script is copied next to node_modules because ESM resolves packages
// from the script's own directory.)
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

async function play(browser, { blockForge, tag, fullGame }) {
  const context = await browser.newContext({ ...devices['iPhone 13'] });
  const page = await context.newPage();
  const errors = [];
  page.on('pageerror', (e) => errors.push(String(e)));
  if (blockForge) await page.route(/card-forge/, (r) => r.abort());

  await page.goto(BASE);
  await page.fill('input[placeholder="Twoje imię"]', 'Tester');
  await page.click('button:has-text("Utwórz pokój")');
  await page.waitForURL(/\/r\/[A-Z0-9]{5}$/);
  const start = page.locator('button:has-text("Rozpocznij grę")');
  await start.waitFor();
  await page.waitForFunction(() => !document.querySelector('button.primary')?.disabled);
  await page.screenshot({ path: `${OUT}/${tag}-1-lobby.png` });
  await start.click();
  await page.locator('.hand-card').first().waitFor();

  if (!blockForge) {
    // card-forge renders asynchronously; wait for the first <cf-card>.
    await page.waitForSelector('cf-card', { timeout: 30_000 });
    await page.waitForTimeout(2500);
    check((await page.locator('.hand cf-card').count()) > 0, 'hand cards render via card-forge');
    check((await page.locator('.board cf-card').count()) === 1, 'wonder board renders via card-forge');
    check((await page.locator('.token cf-card').count()) > 0, 'tokens render via card-forge');
    const styles = await page.locator('.style-switch option').count();
    check(styles >= 2, `style switch offers ${styles} styles`);
  } else {
    await page.waitForTimeout(1500);
    check((await page.locator('.hand .fallback').count()) > 0, 'text fallback without card-forge');
  }
  await page.screenshot({ path: `${OUT}/${tag}-2-table.png`, fullPage: true });

  let moves = 0;
  let reloaded = false;
  for (let i = 0; i < 400; i++) {
    if (await page.locator('section.scores').count()) break;
    const yourTurn = await page.locator('section.status.your-turn').count();
    if (!yourTurn) {
      await page.waitForTimeout(150);
      continue;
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
    if (moves === 0) await page.screenshot({ path: `${OUT}/${tag}-3-sheet.png` });
    await page.locator('.sheet .move').first().click();
    moves++;
    await page.waitForTimeout(200);

    if (fullGame && moves === 8 && !reloaded) {
      reloaded = true;
      await page.reload();
      await page.locator('section.status').waitFor();
      check(true, 'reload reconnects to the running game');
      await page.screenshot({ path: `${OUT}/${tag}-4-after-reload.png`, fullPage: true });
    }
    if (!fullGame && moves >= 3) break;
  }

  if (fullGame) {
    await page.locator('section.scores').waitFor({ timeout: 30_000 });
    const rows = await page.locator('section.scores tbody tr').count();
    check(rows === 8, 'score table lists 8 rows (7 categories + total)');
    check(moves >= 18, `played ${moves} moves`);
    await page.waitForTimeout(1500);
    await page.screenshot({ path: `${OUT}/${tag}-5-scores.png`, fullPage: true });
  } else {
    check(moves >= 3, `played ${moves} moves without card-forge`);
  }
  check(errors.length === 0, `no page errors (${errors.join('; ')})`);
  await context.close();
}

const browser = await chromium.launch();
try {
  await play(browser, { blockForge: false, tag: 'forge', fullGame: true });
  await play(browser, { blockForge: true, tag: 'fallback', fullGame: false });
} finally {
  await browser.close();
}
