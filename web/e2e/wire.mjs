// End-to-end check of the game tabs and the wire-coop ("Kable") table, on a
// desktop (1440x900) and on a phone viewport. It reads the mission card, creates
// wire-coop rooms with bots and plays whole games in the browser until the end
// screen:
//   - 2 players (phone): I hold two stands, the other player's two lie side by
//     side on the arc,
//   - 3 players (desktop and phone): the setup mark, the cards (mission front and
//     back, my helper unused and used, equipment locked and unlocked), the token
//     pool tab, the spyglass, the twin guess when it is unlocked and the helper's
//     double detector,
//   - 4 players (desktop and phone): three stands on the arc, one of mine.
// While playing it checks the layout (opponents on an arc of at most 60 degrees at
// the top, me at the bottom, the full width on a desktop and no page scroll), the
// mark slots in front of every wire, the progress track with its green tokens, the
// fuse, the collapsed pool tab and the collapsed side panel (log and rules).
// Screenshots go to $OUT as wire-<desktop|phone>-<name>.jpg.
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
// `STATIC_DIR=web/dist BOT_DELAY_MS=100 PORT=8099 target/debug/boardgame-server`,
// install playwright@1.65.2 in an empty directory and run a copy of this file
// there with BASE=http://localhost:8099 (set CHROME=<path to a chromium binary>
// when the browser is installed elsewhere). The script is copied next to
// node_modules because ESM resolves packages from the script's own directory.
// Set ONLY=desktop or ONLY=phone to run one device (the lobby test always runs).
// Screenshots go to $OUT (default /e2e/out), as JPEG to keep them small.

import { chromium, devices } from 'playwright';
import { mkdirSync } from 'node:fs';

const BASE = process.env.BASE ?? 'http://localhost:8080';
const OUT = process.env.OUT ?? '/e2e/out';
const ONLY = process.env.ONLY ?? '';
mkdirSync(OUT, { recursive: true });

function check(cond, msg) {
  if (!cond) throw new Error(`check failed: ${msg}`);
  console.log(`ok - ${msg}`);
}

const DEVICES = {
  desktop: { viewport: { width: 1440, height: 900 }, deviceScaleFactor: 1 },
  phone: { ...devices['iPhone 13'], deviceScaleFactor: 2 },
};

/** Screenshot of a page (the viewport) or of an element, as JPEG. */
async function shot(target, device, name, opts = {}) {
  const isPage = typeof target.goto === 'function';
  await target.screenshot({
    path: `${OUT}/wire-${device}-${name}.jpg`,
    type: 'jpeg',
    quality: 70,
    // The sticky page header and action bar would cover parts of an element screenshot.
    ...(isPage ? {} : { style: 'header.top, section.w-action { visibility: hidden !important; }' }),
    ...opts,
  });
  console.log(`shot - wire-${device}-${name}.jpg`);
}

async function newPage(browser, device) {
  const context = await browser.newContext(DEVICES[device]);
  const page = await context.newPage();
  const errors = [];
  page.on('pageerror', (e) => errors.push(String(e)));
  page.on('console', (m) => m.type() === 'error' && !/card-forge|Failed to load resource/.test(m.text()) && errors.push(m.text()));
  // The Kable table has no external graphics; keep civ-draft's card-forge out of the way.
  await page.route(/card-forge/, (r) => r.abort());
  return { context, page, errors };
}

/**
 * A click that survives the table being redrawn under it (a bot moved: the
 * element is replaced while Playwright waits for it to settle), a sticky bar or a
 * neighbour's rotated corner on top of a small target.
 */
async function tap(loc, timeout = 3000) {
  for (let i = 0; i < 4; i++) {
    try {
      await loc.click({ timeout: i === 0 ? timeout : 1200 });
      return;
    } catch {
      await loc.page().waitForTimeout(150);
    }
  }
  await loc.click({ timeout: 1500, force: true });
}

/** Creates a room from the Kable lobby and starts the game; returns once the table is up. */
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
  await page.locator('.w-stage').waitFor();
}

const text = async (loc) => (await loc.allTextContents()).join('\n');

/** Does the page show my turn (not the setup marks)? */
const myTurn = (page) => page.locator('section.w-status.your-turn').count();

// ---- Checks of the table ----

/** Opponents on an arc at the top, me at the bottom, mark slots in front of every wire. */
async function checkLayout(page, device, players) {
  const mineExpected = players === 4 ? 1 : 2;
  check((await page.locator('.w-zone.z-bottom .w-stand.mine').count()) === mineExpected, `${mineExpected} stand(s) of mine sit at the bottom`);
  check((await page.locator('.w-stage .w-stand').count()) === (players === 5 ? 5 : 4), 'the table has four stands');
  const arcStands = 4 - mineExpected;
  check((await page.locator('.w-arc .w-stand').count()) === arcStands, `${arcStands} stand(s) of the others sit on the arc`);
  const angles = await page.locator('.w-arc .w-stand').evaluateAll((els) => els.map((e) => Number(e.dataset.angle)));
  const span = angles.length > 1 ? angles[angles.length - 1] - angles[0] : 0;
  check(span <= 60 && angles.every((a, i) => i === 0 || a > angles[i - 1]), `the arc spans ${span} degrees, at most 60 (${angles.join(', ')})`);
  const rot = await page.locator('.w-arc .w-stand').evaluateAll((els) => els.map((e) => e.style.getPropertyValue('--rot')));
  check(rot.every((r, i) => r === `${angles[i]}deg`), 'every stand is turned by its angle towards me');
  if (players === 2) {
    check((await page.locator('.w-arc .w-zone').count()) === 1, 'the other player holds both stands, next to each other');
  } else {
    check((await page.locator('.w-arc .w-zone').count()) === players - 1, 'every other player has a place on the arc');
  }
  const mine = await page.locator('.w-zone.z-bottom .w-stand.mine').first().boundingBox();
  const arc = await page.locator('.w-arc .w-stand').first().boundingBox();
  check(mine.y > arc.y + arc.height / 2, 'I sit below the arc');
  const stage = await page.locator('.w-stage').boundingBox();
  const vw = page.viewportSize().width;
  if (device === 'desktop') {
    check(stage.width >= vw - 40, `the table uses the full width (${Math.round(stage.width)} of ${vw}px)`);
    const scroll = await page.evaluate(() => document.documentElement.scrollHeight - innerHeight);
    check(scroll <= 1, `the desktop table does not scroll the page (${scroll}px over)`);
  } else {
    check(stage.width >= vw - 16, `the table fits the phone width (${Math.round(stage.width)} of ${vw}px)`);
    const over = await page.evaluate(() => document.documentElement.scrollWidth - innerWidth);
    check(over <= 1, `the phone page does not scroll sideways (${over}px)`);
  }
  const wires = await page.locator('.w-stage .w-wire').count();
  check((await page.locator('.w-stage .w-mark').count()) === wires && wires > 0, `every wire has a mark slot in front of it (${wires})`);
  // On my stand the slot is below the wire, across the table above it.
  const below = await page.evaluate(() => {
    const c = document.querySelector('.w-stand.mine .w-cell');
    return c.querySelector('.w-wire').getBoundingClientRect().top < c.querySelector('.w-mark').getBoundingClientRect().top;
  });
  const above = await page.evaluate(() => {
    const c = document.querySelector('.w-arc .w-cell');
    return c.querySelector('.w-mark').getBoundingClientRect().height > 0;
  });
  check(below && above, 'my mark slots are below my wires');
}

/** The track: numbers 1-12 (plus the special wires), tokens by the two-then-all rule; the fuse. */
async function checkTrack(page) {
  const items = await page.locator('#w-track .trk-item').evaluateAll((els) =>
    els.map((e) => ({ key: e.dataset.wire, cut: Number(e.dataset.cut), total: Number(e.dataset.total), token: e.dataset.token, special: e.classList.contains('special') })),
  );
  const nums = items.filter((i) => !i.special);
  check(nums.length >= 12, `the track shows the numbers 1-12 (${nums.length})`);
  const bad = items.filter((i) => i.token !== (i.total > 0 && i.cut >= i.total ? 'on' : i.cut >= 2 ? 'under' : 'none'));
  check(bad.length === 0, 'green tokens lie under a number after two cuts and on it when all are cut');
  const order = await page.locator('#w-track .trk-item').evaluateAll((els) => els.map((e) => e.dataset.wire.split(':')[1]).map(Number));
  check(order.every((p, i) => i === 0 || p >= order[i - 1]), 'special wires sit between the numbers at their positions');
  const tokens = await page.locator('#w-track .trk-token').count();
  const fuse = await page.locator('#w-failures').evaluate((e) => ({ failures: Number(e.dataset.failures), limit: Number(e.dataset.limit), burnt: e.querySelectorAll('.fz-seg.burnt').length, live: e.querySelectorAll('.fz-seg.live').length, text: e.textContent.trim() }));
  check(fuse.burnt === Math.min(fuse.failures, fuse.limit) && fuse.burnt + fuse.live === fuse.limit, `the fuse shows ${fuse.failures} of ${fuse.limit} failures`);
  check(!(await page.locator('.w-fail-count, .w-pips').count()), 'there is no plain text counter for the failures');
  return tokens;
}

/** The pool is a collapsed tab; a click opens it and shows the tokens left per value. */
async function poolTour(page, device, shotName, { atStart = false } = {}) {
  check((await page.locator('.w-pool-wrap.open').count()) === 0, 'the token pool is collapsed by default');
  check(!(await page.locator('#w-pool').isVisible()), 'the collapsed pool shows no values');
  await tap(page.locator('.w-pool-tab'));
  await page.locator('.w-pool-wrap.open #w-pool').waitFor({ state: 'visible' });
  await page.waitForTimeout(350);
  const items = page.locator('#w-pool .w-pool-item');
  const left = await items.evaluateAll((els) => els.map((e) => Number(e.dataset.left)));
  check(left.length >= 12, `the pool lists the values (${left.length})`);
  if (atStart) check(left.every((n) => n === 2), 'every value has 2 tokens at the start');
  const empty = await page.locator('#w-pool .w-pool-item.empty').count();
  check(empty === left.filter((n) => n === 0).length, `a value without tokens is obvious (${empty} empty)`);
  if (shotName) await shot(page, device, shotName);
  await tap(page.locator('.w-pool-tab'));
  await page.waitForTimeout(300);
  check((await page.locator('.w-pool-wrap.open').count()) === 0, 'the pool collapses again');
}

/** The log and the rules live in a side panel that is closed by default. */
async function sideTour(page) {
  check((await page.locator('.w-side.open').count()) === 0, 'the side panel is closed by default');
  check(!(await page.locator('.w-side').isVisible()), 'the closed panel shows no log');
  await tap(page.locator('button.w-side-btn[data-panel=log]'));
  await page.locator('.w-side.open .w-log-list').waitFor({ state: 'visible' });
  check((await page.locator('.w-side.open .w-log-list li').count()) > 0, 'the log opens in the side panel');
  await tap(page.locator('.w-side-close'));
  await page.waitForFunction(() => !document.querySelector('.w-side.open'));
  check(true, 'the side panel closes');
}

/** Opens a card enlarged, runs `then`, closes it again. */
async function enlarge(page, selector, then) {
  await tap(page.locator(selector));
  await page.locator('.w-overlay.card').waitFor();
  await page.waitForTimeout(250);
  if (then) await then();
  await tap(page.locator('.w-overlay.card .w-close'));
  await page.locator('.w-overlay.card').waitFor({ state: 'detached' });
}

/** The mission card (front, back), my helper (unused) and the equipment (locked, unlocked). */
async function cardsTour(page, device, equipment) {
  check((await page.locator('#w-mission svg.wc-card.mission').count()) === 2, 'the mission card has a front and a back');
  await enlarge(page, '#w-mission', async () => {
    check((await page.locator('.w-card.w-mission.big').getAttribute('data-side')) === 'front', 'the mission card starts on its front (setup)');
    check((await page.locator('.w-overlay .w-face.front').textContent()).includes('PRZYGOTOWANIE'), 'the front shows the setup');
    await shot(page, device, 'mission-front');
    await tap(page.locator('.w-card.w-mission.big'));
    await page.waitForTimeout(800);
    check((await page.locator('.w-card.w-mission.big').getAttribute('data-side')) === 'back', 'a tap flips the mission card to its back');
    check((await page.locator('.w-overlay .w-face.back').textContent()).includes('ZASADY'), 'the back shows the rules');
    await shot(page, device, 'mission-back');
    await tap(page.locator('.w-card.w-mission.big'));
    await page.waitForTimeout(800);
  });
  check((await page.locator('.w-helper.mine').getAttribute('data-used')) === '0', 'my helper card is unused');
  await enlarge(page, '.w-helper.mine .w-card', async () => {
    check((await page.locator('.w-overlay .w-flip.flipped').count()) === 0, 'an unused helper shows its front');
    await shot(page, device, 'helper-unused');
  });
  if (equipment.includes('example-parity-probe')) {
    const probe = page.locator('.w-eq[data-equipment=example-parity-probe]');
    check((await probe.getAttribute('data-locked')) === '1', 'the parity probe starts locked');
    await enlarge(page, '.w-eq[data-equipment=example-parity-probe] .w-card', async () => {
      const t = (await page.locator('.w-overlay.card svg.wc-card').textContent()) ?? '';
      check(/Potnij 2× numer 1/.test(t) && /0\/2/.test(t), 'a locked card shows its unlock condition and progress');
      await shot(page, device, 'equipment-locked');
    });
  }
  if (equipment.includes('example-spyglass')) {
    check((await page.locator('.w-eq[data-equipment=example-spyglass]').getAttribute('data-locked')) === '0', 'the spyglass is unlocked from the start');
    await enlarge(page, '.w-eq[data-equipment=example-spyglass] .w-card', async () => {
      await shot(page, device, 'equipment-unlocked');
    });
  }
}

/**
 * The setup step: "Oznacz jeden swój kabel", then one tap on an own wire and the
 * confirm button. `onStep` runs while the step is up (the bots wait for me).
 */
async function setupMark(page, onStep) {
  await page.locator('section.w-marks').waitFor({ timeout: 10_000 });
  check((await page.locator('section.w-marks h3').textContent()) === 'Oznacz jeden swój kabel', 'the setup step asks me to mark one own wire');
  check((await page.locator('.w-wire.pick').count()) === 0, "no other seat's wire can be tapped while marking");
  check((await page.locator('.w-wire.pick-own').count()) > 0, 'my own wires can be tapped');
  check(await page.locator('button.w-confirm').isDisabled(), 'confirm waits for a wire');
  check((await page.locator('.w-stage .w-mark.has').count()) === 0, 'the mark slots are empty before the first mark');
  if (onStep) await onStep();
  await tap(page.locator('button.w-wire.pick-own').first());
  const label = await page.locator('button.w-confirm').textContent();
  check(/oznacz swój \d+\. kabel/.test(label ?? ''), `confirm names my wire (${label})`);
  await page.locator('button.w-confirm:not([disabled])').click();
  await page.locator('section.w-marks').waitFor({ state: 'detached', timeout: 15_000 });
  check(true, 'the setup step ends once everybody has marked');
  const marks = await page.locator('.w-stage .w-mark.has').count();
  check(marks >= 1, `the marks lie in the mark slots in front of the wires (${marks})`);
  const mine = await page.locator('.w-stand.mine .w-mark.has').evaluateAll((els) => els.map((e) => e.dataset.mark));
  check(mine.length === 1 && /^\d+$/.test(mine[0]), `I see the value on my own mark (${mine.join(',')})`);
}

/** One ordinary turn: solo cut when offered, else point at a wire, pick my own wire, confirm. */
async function plainTurn(page) {
  const solo = page.locator('button.w-solo-cut');
  if (await solo.count()) {
    await solo.first().click({ timeout: 3000 });
    return 'solo';
  }
  await tap(page.locator('button.w-wire.pick').first());
  await tap(page.locator('button.w-wire.pick-own').first());
  await page.locator('button.w-confirm:not([disabled])').click({ timeout: 3000 });
  return 'guess';
}

/**
 * Plays until the end screen. `onTurn(n)` runs at the start of my n-th turn
 * and may take the turn itself (return true). Otherwise a plain turn is played.
 */
async function playToEnd(page, { onTurn } = {}) {
  let turns = 0;
  const deadline = Date.now() + 170_000;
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
    await page
      .waitForFunction(() => !document.querySelector('section.w-status.your-turn') || document.querySelector('section.w-end'), null, { timeout: 10_000 })
      .catch(() => {});
  }
  throw new Error('the game did not reach the end screen in time');
}

// ---- Tests ----

async function tabs(browser) {
  const { context, page, errors } = await newPage(browser, 'phone');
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

  // The lobby's mission card: a front with the setup, a back with the full rules; tap to turn.
  const card = page.locator('.mission-card');
  await card.waitFor();
  check((await card.getAttribute('data-mission')) === 'example-hazard', 'the card follows the selected mission');
  check((await card.getAttribute('data-side')) === 'front', 'the card starts on its front');
  check(await page.locator('.mc-face.front').isVisible(), 'the front is readable');
  check(!(await page.locator('.mc-face.back').isVisible()), 'the back is hidden while the front is up');
  const front = (await page.locator('.mc-face.front').textContent()) ?? '';
  check(/Gracze: 3–5/.test(front) && /Limit błędów/.test(front) && /Nowość/.test(front), 'the front lists players, failure limit and what is new');
  await card.click();
  await page.waitForTimeout(450);
  check((await card.getAttribute('data-side')) === 'back', 'tapping the card turns it over');
  const back = (await page.locator('.mc-face.back').textContent()) ?? '';
  check(/CEL/.test(back) && /PRZYGOTOWANIE/.test(back) && /KONIEC GRY/.test(back), 'the back holds the full rules');
  await page.locator('button.mc-turn').click();
  await page.waitForTimeout(450);
  check((await card.getAttribute('data-side')) === 'front', 'the button turns the card back');
  await page.selectOption('select[name=mission]', 'example-basic');
  check((await page.locator('.mission-card').getAttribute('data-mission')) === 'example-basic', 'selecting a mission shows its card');
  check(errors.length === 0, `no page errors (${errors.join('; ')})`);
  await context.close();
}

/**
 * Plays one game with `players` seats on `device` and checks the table on the way.
 * With `full` it also walks through the cards, the pool and the side panel, and
 * uses the equipment and the helper.
 */
async function playGame(browser, { players, device, full = false, equipment = [] }) {
  const tag = `${players}p`;
  console.log(`\n== ${players} players on ${device}${full ? ' (full tour)' : ''} ==`);
  const { context, page, errors } = await newPage(browser, device);
  await page.goto(`${BASE}/g/wire-coop`);
  await page.locator('select[name=mission]').waitFor();
  await createRoom(page, { seats: players, equipment });
  await checkLayout(page, device, players);
  check((await page.locator('#w-0-0, #stand-1, #seat-1, #w-failures, #tok-number-1-0, #helper-0, #trk-number-1').count()) === 7, 'wires, stands, seats, tokens, the track and cards have stable ids');
  const standIds = await page.locator('.w-stage .w-stand').evaluateAll((els) => els.map((e) => `${e.dataset.stand}:${e.dataset.seat}`));
  const expected = { 2: '0:0,1:1,2:0,3:1', 3: '0:0,1:1,2:2,3:0', 4: '0:0,1:1,2:2,3:3' }[players];
  check(standIds.sort().join(',') === expected, `stands are dealt round the table (${standIds.sort().join(' ')})`);
  check((await page.locator('.w-stand.mine .w-wire.down').count()) === 0, 'none of my own wires is face down');
  check((await page.locator('.w-arc .w-wire.down').count()) > 0, "the others' wires are face down");
  check((await page.locator('.w-helper.mine').count()) === 1 && (await page.locator('.w-arc .w-helper.mini').count()) === players - 1, 'my helper card is at my seat, the others on their stands');
  check((await page.locator('.w-eq').count()) === equipment.length, 'the equipment cards lie at the table edge');

  await setupMark(page, async () => {
    await poolTour(page, device, null, { atStart: true });
    if (full) await cardsTour(page, device, equipment);
  });
  await sideTour(page);
  const log = await text(page.locator('.w-log-list li.ev-mark'));
  check((log.match(/oznaczył/g) ?? []).length === players, `every player marked one wire (${(log.match(/oznaczył/g) ?? []).length})`);
  const marksLeft = await page.locator('#w-pool .w-pool-item').evaluateAll((els) => els.reduce((s, e) => s + Number(e.dataset.left), 0));
  check(marksLeft === 24 - players, `${players} tokens left the pool (${marksLeft} of 24 left)`);

  // Tapping another player's stand zooms it; the button closes the zoom.
  await tap(page.locator('.w-arc .w-stand-head b').first());
  await page.locator('section.w-zoom').waitFor();
  check((await page.locator('section.w-zoom .w-wire').count()) === (await page.locator('.w-arc .w-stand').first().locator('.w-wire').count()), 'the zoomed stand shows all its wires');
  await shot(page, device, `${tag}-zoomed-stand`);
  await tap(page.locator('section.w-zoom button:has-text("Zamknij")'));
  await page.locator('section.w-zoom').waitFor({ state: 'detached', timeout: 5000 });
  check(true, 'the zoom closes');

  const done = { mid: false, track: false, pool: false, spy: false, twin: false, detector: false, unlocked: false };
  const turns = await playToEnd(page, {
    onTurn: async (n) => {
      const cuts = await page.locator('.w-stage .w-wire.cut').count();
      // Mid-game: after the first cuts (a game can end early, so later turns also count).
      if (!done.mid && (cuts >= 2 || n >= 3)) {
        done.mid = true;
        await shot(page, device, `${tag}-table`);
        if (device === 'phone') {
          await page.locator('.w-stage').scrollIntoViewIfNeeded();
          await shot(page.locator('.w-stage'), device, `${tag}-table-full`);
        }
        if (full && !done.pool) {
          done.pool = true;
          await poolTour(page, device, `${tag}-pool`);
        }
      }
      if (!done.track && (await page.locator('#w-track .trk-token').count()) > 0) {
        done.track = true;
        check((await checkTrack(page)) > 0, 'the track shows green tokens');
        await shot(page.locator('#w-centre, .w-centre').first(), device, `${tag}-track`);
      }
      if (!full) return false;
      if (!done.unlocked && equipment.includes('example-parity-probe') && (await page.locator('.w-eq[data-equipment=example-parity-probe][data-locked="0"]').count())) {
        done.unlocked = true;
        check(true, 'the parity probe got unlocked by the cuts');
        await enlarge(page, '.w-eq[data-equipment=example-parity-probe] .w-card', async () => {
          check(!/Potnij/.test((await page.locator('.w-overlay.card svg.wc-card').textContent()) ?? ''), 'an unlocked card no longer shows its condition');
          await shot(page, device, `${tag}-equipment-unlocked-after-cuts`);
        });
      }
      const status = page.locator('section.w-status.your-turn');
      await status.waitFor({ timeout: 2000 });
      if (!done.spy && equipment.includes('example-spyglass') && (await page.locator('.w-eq[data-equipment=example-spyglass] button.w-use').count())) {
        done.spy = true;
        // The spyglass is a free action, so the turn goes on.
        await tap(page.locator('.w-eq[data-equipment=example-spyglass] button.w-use'));
        await tap(page.locator('button.w-wire.pick').first());
        await page.locator('button.w-confirm:not([disabled])').click();
        await page.locator('.w-wire.peeked').first().waitFor({ timeout: 5000 });
        check(true, 'a peeked wire is shown only to me');
        const left = await page.locator('.w-eq[data-equipment=example-spyglass]').getAttribute('data-uses-left');
        check(left === '1', `the card shows its uses left (${left})`);
        const line = (await page.locator('.w-log-list li').first().textContent()) ?? '';
        check(/zerknął\(a\).*Zerknięcie/.test(line), `the log shows the peek (${line})`);
        check((await page.locator('.w-wire.anim-point').count()) > 0, 'the pointed wire is highlighted by an animation class');
        check(!/\d/.test(line.replace(/\d\. kabel/g, '').replace(/Bot \d/g, '').replace(/Bota \d/g, '').replace(/stojak \d\/\d/g, '')), 'the log does not leak the peeked value');
        check((await page.locator('section.w-status.your-turn').count()) === 1, 'a free action keeps my turn');
        return false;
      }
      if (!done.twin && equipment.includes('example-twin-guess') && (await page.locator('.w-eq[data-equipment=example-twin-guess][data-locked="0"] button.w-use').count())) {
        // Twin guess (unlocked by two cuts of the value 2): a target, then two own wires of different values.
        done.twin = true;
        await tap(page.locator('.w-eq[data-equipment=example-twin-guess] button.w-use'));
        await tap(page.locator('button.w-wire.pick').first());
        await tap(page.locator('button.w-wire.pick-own').first());
        check(await page.locator('button.w-confirm').isDisabled(), 'the twin guess needs a second own wire');
        await tap(page.locator('button.w-wire.pick-own:not(.sel)').first());
        const label = (await page.locator('button.w-confirm:not([disabled])').textContent()) ?? '';
        check(/ i /.test(label) && (label.match(/=/g) ?? []).length === 2, `the confirm button names two own wires (${label})`);
        await shot(page, device, `${tag}-own-wire-choice`);
        await page.locator('button.w-confirm').click();
        await page.locator('.w-log-list li.ev-double_guess').first().waitFor({ state: 'attached', timeout: 5000 });
        const line = await page.locator('.w-log-list li.ev-double_guess').first().textContent();
        check(/wskazał\(a\) podwójnie .*wybierając swój \d+\. kabel.* i swój \d+\. kabel/.test(line ?? ''), `the log shows the twin guess (${line})`);
        return true;
      }
      if (!done.detector && (await page.locator('button.w-detector').count())) {
        done.detector = true;
        check((await page.locator('.w-helper.mine').getAttribute('data-used')) === '0', 'my helper card is unused before the detector');
        await tap(page.locator('button.w-detector'));
        check(/Wykrywacz/.test((await page.locator('.w-hint').textContent()) ?? ''), 'the detector asks for two wires on one stand');
        await tap(page.locator('button.w-wire.pick').first());
        const first = await page.locator('button.w-wire.sel').getAttribute('data-stand');
        const partners = await page.locator('button.w-wire.pick').evaluateAll((els) => els.map((e) => e.dataset.stand));
        check(partners.every((s) => s === first), `only wires of the same stand pair with the first (${partners.join(',')})`);
        await tap(page.locator('button.w-wire.pick:not(.sel)').first());
        check(!(await page.locator('button.w-confirm').count()) || (await page.locator('button.w-confirm').isDisabled()), 'the detector needs my own wire too');
        await tap(page.locator('button.w-wire.pick-own').first());
        await page.locator('button.w-confirm:not([disabled])').click();
        await page.locator('.w-log-list li.ev-double_detector').first().waitFor({ state: 'attached', timeout: 5000 });
        const line = await page.locator('.w-log-list li.ev-double_detector').first().textContent();
        check(/podwójnego wykrywacza.*wybierając swój \d+\. kabel/.test(line ?? ''), `the log shows the detector (${line})`);
        check((await page.locator('.w-helper.mine').getAttribute('data-used')) === '1', 'my helper card is marked as used');
        check((await page.locator('.w-helper.mine .w-flip.flipped').count()) === 1, 'the used helper card lies on its back');
        await enlarge(page, '.w-helper.mine .w-card', async () => {
          check((await page.locator('.w-overlay .w-flip.flipped').count()) === 1, 'the enlarged helper shows its back once used');
          check(((await page.locator('.w-overlay .w-face.back').textContent()) ?? '').includes('UŻYTY'), 'the back says the helper is used');
          await shot(page, device, 'helper-used');
        });
        return true;
      }
      return false;
    },
  });
  check(turns >= 1, `played ${turns} turns`);
  if (full) {
    check(done.spy && done.detector, `used the spyglass and the double detector (${JSON.stringify(done)})`);
    if (!done.twin) console.log('note - the twin guess stayed locked in this game (no two cuts of the value 2 while it was my turn)');
  }
  check(done.mid, 'the table was checked mid-game');
  await page.locator('section.w-end').waitFor();
  const title = await page.locator('section.w-end h2').textContent();
  check(/Wygraliście|Przegraliście/.test(title), `end screen: ${title}`);
  check((await page.locator('button.w-wire.pick, button.w-wire.pick-own').count()) === 0, 'nothing can be tapped after the end');
  check((await checkTrack(page)) >= 0, 'the track and the fuse are consistent at the end');
  await shot(page.locator('.w-centre').first(), device, `${tag}-track-end`);
  // Marks stay in their slots after the cut.
  const kept = await page.locator('.w-stage .w-mark.after-cut.has').count();
  console.log(`info - ${kept} mark(s) stayed in their slot after the wire was cut`);

  if (players === 2) {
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
  }
  check(errors.length === 0, `no page errors (${errors.join('; ')})`);
  await context.close();
}

const browser = await chromium.launch({ executablePath: process.env.CHROME || undefined });
const want = (d) => !ONLY || ONLY === d;
const CARDS = ['example-spyglass', 'example-parity-probe', 'example-twin-guess'];
try {
  await tabs(browser);
  if (want('phone')) await playGame(browser, { players: 2, device: 'phone' });
  if (want('desktop')) await playGame(browser, { players: 3, device: 'desktop', full: true, equipment: CARDS });
  if (want('phone')) await playGame(browser, { players: 3, device: 'phone', full: true, equipment: CARDS });
  if (want('desktop')) await playGame(browser, { players: 4, device: 'desktop' });
  if (want('phone')) await playGame(browser, { players: 4, device: 'phone' });
} finally {
  await browser.close();
}
