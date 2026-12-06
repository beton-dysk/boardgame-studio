// End-to-end check of the game tabs and the wire-coop ("Kable") table on a
// phone viewport: switch tabs (and keep the tab over a reload), read the
// mission card (front and back), create wire-coop rooms with bots and play
// whole games in the browser until the end screen:
//   - a 2-player game, where I hold two stands,
//   - a 3-player game with the setup mark, own-wire choice, the twin-guess
//     card, the spyglass and the helper's double detector.
// The table is a top-down view: stands at their owners' seats (mine at the
// bottom), the token pool, the failure counter and the equipment in the middle.
// Screenshots of the lobby with the mission card (front and back), the setup
// mark step with the pool in the middle, the table mid-game with 2 and 3
// players, a zoomed stand and the end screen are saved to $OUT.
//
// Not part of `npm test` (it needs a running server and a browser). Start the
// server with a short bot pause, then run it with the Playwright image next to
// the server container (same recipe as play.mjs):
//   docker run -d --rm --name labtmp-bgs-server -e BOT_DELAY_MS=100 <image>
//   docker run --rm --name labtmp-bgs-e2e --network container:labtmp-bgs-server \
//     -e OUT=/out -v "$PWD/web/e2e:/e2e:ro" -v "$PWD/web/e2e/screenshots:/out" \
//     -w /tmp mcr.microsoft.com/playwright:v1.65.2-noble \
//     sh -c 'npm i -s playwright@1.65.2 && cp /e2e/wire.mjs . && BASE=http://localhost:8080 node wire.mjs'
// Without Docker: build the web client and the server, run
// `STATIC_DIR=web/dist BOT_DELAY_MS=100 target/debug/boardgame-server`, install
// playwright@1.65.2 in an empty directory and run a copy of this file there
// (set CHROME=<path to a chromium binary> when the browser is installed
// elsewhere). The script is copied next to node_modules because ESM resolves
// packages from the script's own directory.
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

// The sticky page header and action bar would cover parts of an element in element screenshots.
const shot = (target, name, opts = {}) =>
  target.screenshot({
    path: `${OUT}/${name}.jpg`,
    type: 'jpeg',
    quality: 62,
    ...(typeof target.goto === 'function' ? {} : { style: 'header.top, section.w-action { visibility: hidden !important; }' }),
    ...opts,
  });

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

/**
 * Creates a room from the Kable lobby and starts the game. Returns once the
 * table is up (the setup marks may still be going on).
 */
async function createRoom(page, { mission = null, equipment = [], seats = null } = {}) {
  await page.fill('input[placeholder="Twoje imię"]', 'Tester');
  if (mission) await page.selectOption('select[name=mission]', mission);
  if (seats) await page.selectOption('select[name=seats]', String(seats));
  for (const id of equipment) await page.check(`input[name=equipment][value=${id}]`);
  await page.click('button:has-text("Utwórz pokój")');
  await page.waitForURL(/\/r\/[A-Z0-9]{5}$/);
  const start = page.locator('button:has-text("Rozpocznij grę")');
  await start.waitFor();
  await page.waitForFunction(() => !document.querySelector('button.primary')?.disabled);
  await start.click();
  await page.locator('.w-table').waitFor();
}

const text = async (loc) => (await loc.allTextContents()).join('\n');

/** Does the page show my turn (not the setup marks)? */
const myTurn = (page) => page.locator('section.w-status.your-turn').count();

/**
 * The setup step: "Oznacz jeden swój kabel", the token pool, then one tap on an
 * own wire and the confirm button. `onStep` runs while the step is up.
 */
async function setupMark(page, onStep) {
  await page.locator('section.w-marks').waitFor({ timeout: 10_000 });
  check((await page.locator('section.w-marks h3').textContent()) === 'Oznacz jeden swój kabel', 'the setup step asks me to mark one own wire');
  const pool = page.locator('.w-table .w-centre.marking .w-pool-item');
  check((await pool.count()) === 12, 'the pool lies in the middle of the table and shows 12 values');
  const left = await pool.evaluateAll((els) => els.map((e) => Number(e.dataset.left)));
  check(left.every((n) => n === 2), 'every value has 2 tokens at the start');
  check((await page.locator('.w-wire.pick').count()) === 0, 'no other seat\'s wire can be tapped while marking');
  check((await page.locator('.w-wire.pick-own').count()) > 0, 'my own wires can be tapped');
  check((await page.locator('button.w-confirm').isDisabled()), 'confirm waits for a wire');
  if (onStep) await onStep();
  await page.locator('button.w-wire.pick-own').first().click();
  const label = await page.locator('button.w-confirm').textContent();
  check(/oznacz swój \d+\. kabel/.test(label ?? ''), `confirm names my wire (${label})`);
  await page.locator('button.w-confirm:not([disabled])').click();
  await page.locator('section.w-marks').waitFor({ state: 'detached', timeout: 15_000 });
  check(true, 'the setup step ends once everybody has marked');
}

/** One ordinary turn: solo cut when offered, else point at a wire, pick my own wire, confirm. */
async function plainTurn(page) {
  const solo = page.locator('button.w-solo-cut');
  if (await solo.count()) {
    await solo.first().click({ timeout: 3000 });
    return 'solo';
  }
  await page.locator('button.w-wire.pick').first().click({ timeout: 3000 });
  await page.locator('button.w-wire.pick-own').first().click({ timeout: 3000 });
  await page.locator('button.w-confirm:not([disabled])').click({ timeout: 3000 });
  return 'guess';
}

/**
 * Plays until the end screen. `onTurn(n)` runs at the start of my n-th turn
 * and may take the turn itself (return true). Otherwise a plain turn is played.
 */
async function playToEnd(page, { onTurn } = {}) {
  let turns = 0;
  const deadline = Date.now() + 150_000;
  while (Date.now() < deadline) {
    if (await page.locator('section.w-end').count()) return turns;
    if (!(await myTurn(page)) || (await page.locator('section.w-marks').count())) {
      await page.waitForTimeout(100);
      continue;
    }
    turns++;
    try {
      const handled = onTurn ? await onTurn(turns) : false;
      if (!handled) await plainTurn(page);
    } catch (e) {
      // The table redrew under the click (a bot moved or the state changed): look again.
      console.log(`retry after: ${String(e).split('\n')[0]}`);
      await page.locator('button.w-cancel').click({ timeout: 500 }).catch(() => {});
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

  // Missions are listed as "Misja <number>: <title>", in the order of their numbers.
  const options = await page.locator('select[name=mission] option').allTextContents();
  check(options.length >= 2 && options.every((o) => /^Misja \d+: \S/.test(o)), `missions are listed with number and title (${options.slice(0, 2).join(' | ')}…)`);
  const numbers = options.map((o) => Number(/^Misja (\d+)/.exec(o)[1]));
  check(numbers.every((n, i) => i === 0 || n > numbers[i - 1]), `missions are sorted by number (${numbers.join(',')})`);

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

  // The mission card: a front with the setup, a back with the full rules; tap to turn.
  const card = page.locator('.mission-card');
  await card.waitFor();
  check((await card.getAttribute('data-mission')) === 'example-hazard', 'the card follows the selected mission');
  check((await card.getAttribute('data-side')) === 'front', 'the card starts on its front');
  check(await page.locator('.mc-face.front').isVisible(), 'the front is readable');
  check(!(await page.locator('.mc-face.back').isVisible()), 'the back is hidden while the front is up');
  const front = (await page.locator('.mc-face.front').textContent()) ?? '';
  check(/Gracze: 3–5/.test(front) && /Limit błędów/.test(front) && /Nowość/.test(front), 'the front lists players, failure limit and what is new');
  await card.scrollIntoViewIfNeeded();
  await shot(card, 'wire-1-mission-card-front');
  await card.click();
  await page.waitForTimeout(450);
  check((await card.getAttribute('data-side')) === 'back', 'tapping the card turns it over');
  check(await page.locator('.mc-face.back').isVisible(), 'the back is readable');
  const back = (await page.locator('.mc-face.back').textContent()) ?? '';
  check(/CEL/.test(back) && /PRZYGOTOWANIE/.test(back) && /KONIEC GRY/.test(back), 'the back holds the full rules');
  await shot(card, 'wire-2-mission-card-back');
  await page.locator('button.mc-turn').click();
  await page.waitForTimeout(450);
  check((await card.getAttribute('data-side')) === 'front', 'the button turns the card back');
  await page.selectOption('select[name=mission]', 'example-basic');
  check((await page.locator('.mission-card').getAttribute('data-mission')) === 'example-basic', 'selecting a mission shows its card');
  check(errors.length === 0, `no page errors (${errors.join('; ')})`);
  await context.close();
}

/** 2 players: the captain (me) holds stands 1 and 3; one bot holds stands 2 and 4. */
async function twoPlayers(browser) {
  const { context, page, errors } = await newPage(browser);
  await page.goto(`${BASE}/g/wire-coop`);
  await page.locator('select[name=mission]').waitFor();
  await createRoom(page, { seats: 2 });
  check((await page.locator('.w-table .w-stand').count()) === 4, 'four stands are drawn on the table');
  check((await page.locator('.w-zone.z-bottom .w-stand.mine').count()) === 2, 'both of my stands are in front of me, at the bottom');
  check((await page.locator('.w-zone.z-top .w-stand:not(.mine)').count()) === 2, 'the other player\'s two stands are across the table');
  check((await page.locator('.w-centre #w-failures').count()) === 1 && (await page.locator('.w-centre #w-pool').count()) === 1, 'the failure counter and the token pool are in the middle');
  check((await page.locator('#w-0-0, #stand-1, #seat-1, #w-failures, #tok-number-1-0, #helper-0').count()) === 6, 'wires, stands, seats, tokens and cards have stable ids');
  const mine = await page.locator('.w-stand.mine .w-stand-head b').allTextContents();
  check(mine.join('|') === 'Twój stojak 1/2|Twój stojak 2/2', `I hold two stands (${mine.join(', ')})`);
  const bot = await page.locator('.w-stand:not(.mine) .w-stand-head b').allTextContents();
  check(bot.join('|') === 'Bot 2 · stojak 1/2|Bot 2 · stojak 2/2', `the bot holds two stands (${bot.join(', ')})`);
  const standIds = await page.locator('.w-stand').evaluateAll((els) => els.map((e) => `${e.dataset.stand}:${e.dataset.seat}`));
  check(standIds.sort().join(',') === '0:0,1:1,2:0,3:1', `stands are dealt round the table (${standIds.sort().join(' ')})`);
  check((await page.locator('.w-stand.mine .w-wire svg.w-svg').count()) > 0, 'wires are drawn as SVG');
  check((await page.locator('.w-stand:not(.mine) .w-wire.down').count()) > 0, 'the bot\'s wires are face down');
  check((await page.locator('.w-stand.mine .w-wire.down').count()) === 0, 'none of my own wires is face down');

  await setupMark(page);
  check((await page.locator('.w-helper').count()) === 2, 'both helper cards are shown (mine in front of me, the bot\'s at its seat)');
  check((await page.locator('.w-zone.z-bottom .w-helper.mine').count()) === 1 && (await page.locator('.w-zone.z-top .w-helper:not(.mine)').count()) === 1, 'each helper card sits at its seat');
  check(!(await page.locator('.w-status .w-failures').count()), 'the failure counter is not in the status bar any more');
  const marks = await text(page.locator('.w-log-list li.ev-mark'));
  check(/Tester oznaczył\(a\)/.test(marks) && /Bot 2 oznaczył/.test(marks), 'the log shows my mark and the bot\'s');

  let shotTaken = false;
  const turns = await playToEnd(page, {
    onTurn: async (n) => {
      // Mid-game (a game can end after two turns, so the first one counts too; the later shot wins).
      if (n > 2) return false;
      shotTaken = true;
      await shot(page.locator('#w-table'), 'wire-4-two-players-table');
      await page.locator('#w-table').scrollIntoViewIfNeeded();
      await shot(page, 'wire-4-two-players-view');
      return false;
    },
  });
  check(turns >= 1 && shotTaken, `played ${turns} turns`);
  await page.locator('section.w-end').waitFor();
  const title = await page.locator('section.w-end h2').textContent();
  check(/Wygraliście|Przegraliście/.test(title), `end screen: ${title}`);
  check((await page.locator('button.w-wire.pick, button.w-wire.pick-own').count()) === 0, 'nothing can be tapped after the end');
  await page.evaluate(() => window.scrollTo(0, 0));
  await shot(page, 'wire-6-end');

  // Reloading the finished game shows the end screen again.
  await page.reload();
  await page.locator('section.w-end').waitFor();
  check(true, 'reload shows the end screen again');

  // Play again: a new room with the same settings.
  const before = page.url();
  await page.click('button.w-again');
  await page.waitForURL((u) => /\/r\/[A-Z0-9]{5}$/.test(u.pathname) && u.toString() !== before);
  await page.locator('button:has-text("Rozpocznij grę")').waitFor();
  check((await page.locator('.room-settings').textContent()).includes('Misja 1:'), 'play again opens a new lobby with the mission');
  check(errors.length === 0, `no page errors (${errors.join('; ')})`);
  await context.close();
}

/** 3 players: I hold stands 1 and 4 and two bots one stand each. */
async function threePlayers(browser) {
  const { context, page, errors } = await newPage(browser);
  await page.goto(`${BASE}/g/wire-coop`);
  await page.locator('select[name=mission]').waitFor();
  await createRoom(page, { seats: 3, equipment: ['example-spyglass', 'example-twin-guess'] });
  const standIds = await page.locator('.w-table .w-stand').evaluateAll((els) => els.map((e) => `${e.dataset.stand}:${e.dataset.seat}`));
  check(standIds.sort().join(',') === '0:0,1:1,2:2,3:0', `the captain holds stands 1 and 4 (${standIds.sort().join(' ')})`);
  check((await page.locator('.w-zone.z-left .w-stand').count()) === 1 && (await page.locator('.w-zone.z-right .w-stand').count()) === 1, 'the other two players sit at the left and the right edge');
  check((await page.locator('.w-zone.z-left .w-wire svg.o-right').count()) > 0, 'a side stand is turned to face the centre');
  check((await page.locator('.w-centre .w-eq').count()) === 2, 'the equipment cards lie in the middle of the table');

  await setupMark(page, async () => {
    await shot(page.locator('#w-table'), 'wire-3-setup-mark-table');
    await page.evaluate(() => window.scrollTo(0, 0));
    await shot(page, 'wire-3-setup-mark');
  });
  const marks = await text(page.locator('.w-log-list li.ev-mark'));
  const nMarks = marks.split('\n').filter((l) => /oznaczył/.test(l)).length;
  check(nMarks === 3, `every player marked one wire, bots' marks are in the log (${nMarks})`);
  const left = await page.locator('.w-pool-item').evaluateAll((els) => els.reduce((s, e) => s + Number(e.dataset.left), 0));
  check(left === 24 - 3, `three tokens left the pool (${left} of 24 left)`);
  check((await page.locator('.w-wire.marked').count()) >= 3, 'marked wires show their token');
  const empty = page.locator('.w-pool-item.empty');
  check((await empty.count()) === (await page.locator('.w-pool-item[data-left="0"]').count()), 'a value without tokens is marked as empty in the pool');

  // Tapping another player's stand zooms it; tapping again (or the button) closes the zoom.
  await page.locator('.w-zone.z-left .w-stand-head').click();
  await page.locator('section.w-zoom').waitFor();
  check((await page.locator('section.w-zoom .w-wire').count()) === (await page.locator('.w-zone.z-left .w-wire').count()), 'the zoomed stand shows all its wires');
  await page.locator('section.w-zoom').scrollIntoViewIfNeeded();
  await shot(page.locator('section.w-zoom'), 'wire-7-zoomed-stand');
  await page.locator('section.w-zoom button:has-text("Zamknij")').click();
  check((await page.locator('section.w-zoom').count()) === 0, 'the zoom closes');

  const used = { spy: false, twin: false, detector: false };
  await playToEnd(page, {
    onTurn: async () => {
      const status = page.locator('section.w-status.your-turn');
      await status.waitFor({ timeout: 2000 });
      if (!used.spy && (await page.locator('.w-eq[data-equipment=example-spyglass] button.w-use').count())) {
        used.spy = true;
        // The spyglass is a free action, so the turn goes on.
        await page.locator('.w-eq[data-equipment=example-spyglass] button.w-use').click();
        await page.locator('button.w-wire.pick').first().click();
        await page.locator('button.w-confirm:not([disabled])').click();
        await page.locator('.w-wire.peeked').first().waitFor({ timeout: 5000 });
        check(true, 'a peeked wire is shown only to me');
        const left = await page.locator('.w-eq[data-equipment=example-spyglass] .badge.uses').textContent();
        check(left === '1/2', `the card shows its uses left (${left})`);
        const log = (await page.locator('.w-log-list li').first().textContent()) ?? '';
        check(/zerknął\(a\).*Zerknięcie/.test(log), `the log shows the peek (${log})`);
        check((await page.locator('.w-wire.anim-point').count()) > 0, 'the pointed wire is highlighted by an animation class');
        check(!/\d/.test(log.replace(/\d\. kabel/g, '').replace(/Bot \d/g, '').replace(/Bota \d/g, '').replace(/stojak \d\/\d/g, '')), 'the log does not leak the peeked value');
        check((await page.locator('section.w-status.your-turn').count()) === 1, 'a free action keeps my turn');
        return false;
      }
      if (!used.twin && (await page.locator('.w-eq[data-equipment=example-twin-guess] button.w-use').count())) {
        // Twin guess: a target, then two own wires of different values.
        used.twin = true;
        await page.locator('.w-eq[data-equipment=example-twin-guess] button.w-use').click();
        await page.locator('button.w-wire.pick').first().click();
        await page.locator('button.w-wire.pick-own').first().click();
        check(await page.locator('button.w-confirm').isDisabled(), 'the twin guess needs a second own wire');
        await page.locator('button.w-wire.pick-own:not(.sel)').first().click();
        const label = (await page.locator('button.w-confirm:not([disabled])').textContent()) ?? '';
        check(/ i /.test(label) && (label.match(/=/g) ?? []).length === 2, `the confirm button names two own wires (${label})`);
        // The own-wire choice: the target and both own wires are selected, the rest of my wires are dimmed or glowing.
        await page.locator('#w-table').scrollIntoViewIfNeeded();
        await shot(page.locator('#w-table'), 'wire-5-three-players-table');
        await page.locator('.w-zone.z-bottom').evaluate((el) => el.scrollIntoView({ block: 'center' }));
        await shot(page, 'wire-5-three-players-own-wire-choice');
        await page.locator('button.w-confirm').click();
        await page.locator('.w-log-list li.ev-double_guess').first().waitFor({ timeout: 5000 });
        const line = await page.locator('.w-log-list li.ev-double_guess').first().textContent();
        check(/wskazał\(a\) podwójnie .*wybierając swój \d+\. kabel.* i swój \d+\. kabel/.test(line ?? ''), `the log shows the twin guess (${line})`);
        return true;
      }
      if (!used.detector && (await page.locator('button.w-detector').count())) {
        used.detector = true;
        const myHelper = page.locator('.w-helper.mine');
        check((await myHelper.getAttribute('data-used')) === '0', 'my helper card is unused before the detector');
        await page.locator('button.w-detector').click();
        check(/Podwójny wykrywacz/.test((await page.locator('.w-hint').textContent()) ?? ''), 'the detector asks for two wires on one stand');
        await page.locator('button.w-wire.pick').first().click();
        const first = await page.locator('button.w-wire.sel').getAttribute('data-stand');
        const partners = await page.locator('button.w-wire.pick').evaluateAll((els) => els.map((e) => e.dataset.stand));
        check(partners.every((s) => s === first), `only wires of the same stand pair with the first (${partners.join(',')})`);
        await page.locator('button.w-wire.pick:not(.sel)').first().click();
        check(!(await page.locator('button.w-confirm').count()) || (await page.locator('button.w-confirm').isDisabled()), 'the detector needs my own wire too');
        await page.locator('button.w-wire.pick-own').first().click();
        await page.locator('button.w-confirm:not([disabled])').click();
        await page.locator('.w-log-list li.ev-double_detector').first().waitFor({ timeout: 5000 });
        const line = await page.locator('.w-log-list li.ev-double_detector').first().textContent();
        check(/podwójnego wykrywacza.*wybierając swój \d+\. kabel/.test(line ?? ''), `the log shows the detector (${line})`);
        check((await page.locator('.w-helper.mine').getAttribute('data-used')) === '1', 'my helper card is marked as used');
        return true;
      }
      return false;
    },
  });
  check(used.spy && used.twin && used.detector, `used the spyglass, the twin guess and the double detector (${JSON.stringify(used)})`);
  check((await page.locator('section.w-end').count()) === 1, 'the 3-player game reaches the end screen');
  check(errors.length === 0, `no page errors (${errors.join('; ')})`);
  await context.close();
}

const browser = await chromium.launch({ executablePath: process.env.CHROME || undefined });
try {
  await tabs(browser);
  await twoPlayers(browser);
  await threePlayers(browser);
} finally {
  await browser.close();
}
