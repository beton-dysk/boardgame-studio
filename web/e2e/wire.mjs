// End-to-end check of the game tabs and the wire-coop ("Kable") table on a
// phone viewport: switch tabs (and keep the tab over a reload), create a
// wire-coop room with bots, play whole games in the browser until the end
// screen, and save screenshots of the lobby, the table mid-game and the end.
//
// Not part of `npm test` (it needs a running server and a browser). Start the
// server with a short bot pause, then run it with the Playwright image next to
// the server container (same recipe as play.mjs):
//   docker run -d --rm --name labtmp-bgs-server -e BOT_DELAY_MS=100 <image>
//   docker run --rm --name labtmp-bgs-e2e --network container:labtmp-bgs-server \
//     -e OUT=/out -v "$PWD/web/e2e:/e2e:ro" -v "$PWD/.lab/e2e-out:/out" \
//     -w /tmp mcr.microsoft.com/playwright:v1.65.2-noble \
//     sh -c 'npm i -s playwright@1.65.2 && cp /e2e/wire.mjs . && BASE=http://localhost:8080 node wire.mjs'
// Without Docker: build the web client and the server, run
// `STATIC_DIR=web/dist BOT_DELAY_MS=100 target/debug/boardgame-server`, install
// playwright@1.65.2 in an empty directory and run a copy of this file there.
// (The script is copied next to node_modules because ESM resolves packages
// from the script's own directory.)
// Screenshots go to $OUT (default /e2e/out), as JPEG to keep them small.

import { chromium, devices } from 'playwright';
import { mkdirSync } from 'node:fs';

const BASE = process.env.BASE ?? 'http://localhost:8080';
const OUT = process.env.OUT ?? '/e2e/out';
mkdirSync(OUT, { recursive: true });

function check(cond, msg) {
  if (!cond) throw new Error(`check failed: ${msg}`);
  console.log(`ok - ${msg}`);
}

const shot = (page, name, opts = {}) =>
  page.screenshot({ path: `${OUT}/${name}.jpg`, type: 'jpeg', quality: 65, ...opts });

async function newPage(browser) {
  const context = await browser.newContext({ ...devices['iPhone 13'], deviceScaleFactor: 2 });
  const page = await context.newPage();
  const errors = [];
  page.on('pageerror', (e) => errors.push(String(e)));
  page.on('console', (m) => m.type() === 'error' && !/card-forge|Failed to load resource/.test(m.text()) && errors.push(m.text()));
  // The Kable table has no external graphics; keep civ-draft's card-forge out of the way.
  await page.route(/card-forge/, (r) => r.abort());
  return { context, page, errors };
}

/** Creates a room from the Kable lobby and starts the game. Returns the room code. */
async function createRoom(page, { equipment = [], seats = null, shotName = null } = {}) {
  await page.fill('input[placeholder="Twoje imię"]', 'Tester');
  if (seats) await page.selectOption('select[name=seats]', String(seats));
  for (const id of equipment) await page.check(`input[name=equipment][value=${id}]`);
  if (shotName) await shot(page, shotName, { fullPage: true });
  await page.click('button:has-text("Utwórz pokój")');
  await page.waitForURL(/\/r\/[A-Z0-9]{5}$/);
  const start = page.locator('button:has-text("Rozpocznij grę")');
  await start.waitFor();
  await page.waitForFunction(() => !document.querySelector('button.primary')?.disabled);
  const code = page.url().split('/').pop();
  await start.click();
  await page.locator('.w-rows').waitFor();
  return code;
}

/**
 * Plays until the end screen. On my turn: solo cut when offered, else tap a
 * face-down wire, name the most plausible value and confirm. `onTurn(n)` runs
 * at the start of my n-th turn (e.g. for screenshots or equipment).
 */
async function playToEnd(page, { onTurn } = {}) {
  let turns = 0;
  const deadline = Date.now() + 150_000;
  while (Date.now() < deadline) {
    if (await page.locator('section.w-end').count()) return turns;
    if (!(await page.locator('section.w-status.your-turn').count())) {
      await page.waitForTimeout(100);
      continue;
    }
    turns++;
    if (onTurn) await onTurn(turns);
    try {
      const solo = page.locator('button.w-solo-cut');
      if (await solo.count()) {
        await solo.first().click({ timeout: 3000 });
      } else {
        await page.locator('button.w-tile.pick').first().click({ timeout: 3000 });
        const values = page.locator('.w-values button.w-val');
        await values.first().waitFor({ timeout: 3000 });
        const plausible = page.locator('.w-values button.w-val[data-plausible="1"]');
        await ((await plausible.count()) ? plausible.first() : values.first()).click({ timeout: 3000 });
        await page.locator('button.w-confirm:not([disabled])').click({ timeout: 3000 });
      }
    } catch (e) {
      // The table redrew under the click (a bot moved or the state changed): look again.
      console.log(`retry after: ${String(e).split('\n')[0]}`);
    }
    // My turn ends with the next state; wait until it is no longer mine.
    await page.waitForFunction(
      () => !document.querySelector('section.w-status.your-turn') || document.querySelector('section.w-end'),
      null,
      { timeout: 10_000 },
    ).catch(() => {});
  }
  throw new Error('the game did not reach the end screen in time');
}

async function tabs(browser) {
  const { context, page, errors } = await newPage(browser);
  await page.goto(BASE);
  const labels = await page.locator('nav.tabs a.tab').allTextContents();
  check(labels.join('|') === 'Cywilizacje|Kable', `tabs: ${labels.join(', ')}`);

  await page.click('a.tab:has-text("Cywilizacje")');
  await page.waitForURL(/\/g\/civ-draft$/);
  check((await page.locator('a.tab.active').textContent()) === 'Cywilizacje', 'Cywilizacje tab is active');
  check((await page.locator('text=Strona planszy cudu').count()) === 1, 'civ-draft lobby shows its create form');

  await page.click('a.tab:has-text("Kable")');
  await page.waitForURL(/\/g\/wire-coop$/);
  check((await page.locator('a.tab.active').textContent()) === 'Kable', 'Kable tab is active');
  await page.locator('select[name=mission]').waitFor();
  check((await page.locator('text=Strona planszy cudu').count()) === 0, 'Kable lobby does not show civ-draft options');
  check((await page.locator('input[name=equipment]').count()) >= 2, 'equipment checkboxes are listed');
  check((await page.locator('select[name=mission] option').count()) >= 2, 'mission picker lists missions');

  await page.reload();
  await page.locator('select[name=mission]').waitFor();
  check((await page.locator('a.tab.active').textContent()) === 'Kable', 'the tab survives a reload');

  // `/` falls back to the tab used last.
  await page.goto(BASE);
  await page.locator('select[name=mission]').waitFor();
  check((await page.locator('a.tab.active').textContent()) === 'Kable', '`/` opens the last used tab');

  // A mission with a narrower player range limits the seat picker.
  await page.selectOption('select[name=mission]', 'example-hazard');
  const seatOptions = await page.locator('select[name=seats] option').allTextContents();
  check(seatOptions.join(',') === '3,4,5', `seat range follows the mission (${seatOptions.join(',')})`);
  await page.selectOption('select[name=mission]', 'example-basic');
  check((await page.locator('.mission-desc').count()) === 1, 'the mission description is shown');
  check(errors.length === 0, `no page errors (${errors.join('; ')})`);
  await context.close();
}

async function fullGame(browser) {
  const { context, page, errors } = await newPage(browser);
  await page.goto(`${BASE}/g/wire-coop`);
  await page.locator('select[name=mission]').waitFor();
  await createRoom(page, { shotName: 'wire-1-lobby' });
  check((await page.locator('.w-row').count()) === 3, 'three rows: me and two bots');
  check((await page.locator('.w-row.mine button.w-tile, .w-row.mine .w-tile.shown').count()) > 0, 'my wires are face up');

  const turns = await playToEnd(page, {
    onTurn: async (n) => {
      if (n !== 3) return;
      // Mid-game: the rows (face-down, cut, info tokens) and the log.
      const down = await page.locator('.w-row:not(.mine) .w-tile.down').count();
      check(down > 0, `other players' wires are face down (${down})`);
      const mine = await page.locator('.w-row.mine .w-tile.down').count();
      check(mine === 0, 'none of my own wires is face down');
      const logText = (await page.locator('.w-log-list li').allTextContents()).join('\n');
      check(/Bot \d wskazał .*(trafienie|pudło)/.test(logText), 'the log describes the bots\' moves in Polish');
      // What a phone shows: my row, a bot's row and the action bar stuck to the bottom.
      await page.evaluate(() => window.scrollTo(0, 0));
      await shot(page, 'wire-2-table');
    },
  });
  check(turns >= 2, `played ${turns} turns`);

  await page.locator('section.w-end').waitFor();
  const title = await page.locator('section.w-end h2').textContent();
  check(/Wygraliście|Przegraliście/.test(title), `end screen: ${title}`);
  check((await page.locator('button.w-tile.pick').count()) === 0, 'nothing can be tapped after the end');
  await page.evaluate(() => window.scrollTo(0, 0));
  await shot(page, 'wire-3-end', { fullPage: true });

  // Reloading the finished game shows the end screen again.
  await page.reload();
  await page.locator('section.w-end').waitFor();
  check(true, 'reload shows the end screen again');

  // Play again: a new room with the same settings.
  const before = page.url();
  await page.click('button.w-again');
  await page.waitForURL((u) => /\/r\/[A-Z0-9]{5}$/.test(u.pathname) && u.toString() !== before);
  await page.locator('button:has-text("Rozpocznij grę")').waitFor();
  check((await page.locator('.room-settings').textContent()).includes('Misja:'), 'play again opens a new lobby with the mission');
  check(errors.length === 0, `no page errors (${errors.join('; ')})`);
  await context.close();
}

async function withEquipment(browser) {
  const { context, page, errors } = await newPage(browser);
  await page.goto(`${BASE}/g/wire-coop`);
  await page.locator('select[name=mission]').waitFor();
  await createRoom(page, { equipment: ['example-spyglass', 'example-parity-probe'] });
  check((await page.locator('.w-eq').count()) === 2, 'both equipment cards are on the table');

  let used = false;
  await playToEnd(page, {
    onTurn: async () => {
      if (used) return;
      used = true;
      // Use the spyglass: it is a free action, so the turn goes on.
      await page.locator('.w-eq[data-equipment=example-spyglass] button.w-use').click();
      await page.locator('button.w-tile.pick').first().click();
      await page.locator('button.w-confirm:not([disabled])').click();
      await page.locator('.w-tile.peeked').first().waitFor({ timeout: 5000 });
      check(true, 'a peeked wire is shown only to me');
      const left = await page.locator('.w-eq[data-equipment=example-spyglass] .badge.uses').textContent();
      check(left === '1/2', `the card shows its uses left (${left})`);
      const log = (await page.locator('.w-log-list li').first().textContent()) ?? '';
      check(/zerknął\(a\).*Zerknięcie/.test(log), `the log shows the peek (${log})`);
      check(!/\d/.test(log.replace(/\d\. kabel/g, '').replace(/Bot \d/g, '').replace(/Bota \d/g, '')), 'the log does not leak the peeked value');
      check((await page.locator('section.w-status.your-turn').count()) === 1, 'a free action keeps my turn');
    },
  });
  check((await page.locator('section.w-end').count()) === 1, 'the game with equipment reaches the end screen');
  check(errors.length === 0, `no page errors (${errors.join('; ')})`);
  await context.close();
}

const browser = await chromium.launch();
try {
  await tabs(browser);
  await fullGame(browser);
  await withEquipment(browser);
} finally {
  await browser.close();
}
