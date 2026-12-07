// End-to-end check of the game tabs and the wire-coop ("Kable") table, on a
// desktop (1440x900) and on a phone viewport. It reads the mission card, creates
// wire-coop rooms with bots and plays whole games in the browser until the end
// screen:
//   - 2 players (phone): I hold two stands, the other player's two lie side by
//     side on the arc,
//   - 3 players (desktop and phone): the setup mark, the cards (mission front and
//     back, my helper unused and used, equipment locked and unlocked), the token
//     pool tab, the helper drawer (all helpers enlarged, above the progress track;
//     a tap opens the single-card zoom with the "Użyj" button, which starts the
//     double detector; on the phone it is a tap on my own helper card), the
//     compact confirm pill (there is no bottom hint bar), the spyglass, the twin guess when it is unlocked and the helper's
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
// Set ONLY=desktop, ONLY=phone or ONLY=sizes to run one part (the lobby test always runs).
// `sizes` plays a 4-player game at 1920x1080, 1745x982, 1536x864 (a 1080p screen
// at Windows scaling 100/110/125%), 1366x768 and on a phone, checks that no sectors
// overlap and that a zoomed stand is really bigger.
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

/**
 * CSS viewports of a 1080p screen at Windows display scaling 100%, 110% and 125%
 * (1920x1080, 1745x982, 1536x864) and a small laptop (1366x768).
 */
const SIZES = ['1920x1080', '1745x982', '1536x864', '1366x768'];

const DEVICES = {
  desktop: { viewport: { width: 1440, height: 900 }, deviceScaleFactor: 1 },
  phone: { ...devices['iPhone 13'], deviceScaleFactor: 2 },
  ...Object.fromEntries(
    SIZES.map((s) => {
      const [width, height] = s.split('x').map(Number);
      return [`desktop-${s}`, { viewport: { width, height }, deviceScaleFactor: 1 }];
    }),
  ),
};

/** Screenshot of a page (the viewport) or of an element, as JPEG. */
async function shot(target, device, name, opts = {}) {
  const isPage = typeof target.goto === 'function';
  await target.screenshot({
    path: `${OUT}/wire-${device}-${name}.jpg`,
    type: 'jpeg',
    quality: 70,
    // The sticky page header and the confirm pill would cover parts of an element screenshot.
    ...(isPage ? {} : { style: 'header.top, .w-act { visibility: hidden !important; }' }),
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

/**
 * Opens the zoom of the first stand on the arc. A tap toggles the zoom, so a
 * retried click (the table redrew under the first one) could close it again:
 * click once, look, and only then try again.
 */
async function openZoom(page) {
  for (let i = 0; i < 6; i++) {
    if (await page.locator('section.w-zoom').count()) return;
    await page.locator('.w-arc .w-stand-head b').first().click({ timeout: 2000, force: true }).catch(() => {});
    await page.waitForTimeout(250);
  }
  await page.locator('section.w-zoom').waitFor({ timeout: 3000 });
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
async function cardsTour(page, device, equipment, players) {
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
    check((await page.locator('.w-overlay button.w-helper-use').count()) === 0, 'no use button while it is not my turn to act (setup)');
    await shot(page, device, 'helper-unused');
  });
  await helperDrawerTour(page, device, players, 'helper-drawer');
  check((await page.locator('.w-overlay button.w-helper-use').count()) === 0, 'the zoom from the drawer has no use button during the setup');
  await tap(page.locator('.w-overlay.card .w-close'));
  await page.locator('.w-overlay.card').waitFor({ state: 'detached' });
  await tap(page.locator('.w-hd-tab'));
  await page.waitForTimeout(300);
  check((await page.locator('.w-hd-wrap.open').count()) === 0, 'the drawer slides back in');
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

/** The confirm pill floats above my stand: it must not overlap any of my stands. */
async function checkPillClear(page, shotName = null) {
  const pill = await page.locator('.w-zone.z-bottom > .w-act').boundingBox();
  if (!pill) return; // shown in the zoom panel instead
  if (shotName) await shot(page, page.viewportSize().width < 900 ? 'phone' : 'desktop', shotName);
  const stands = await page.locator('.w-mine-stands .w-stand').evaluateAll((els) => els.map((e) => e.getBoundingClientRect().top));
  check(pill.y + pill.height <= Math.min(...stands) + 1, `the confirm pill sits above my stand, not on it (${Math.round(pill.y + pill.height)} <= ${Math.round(Math.min(...stands))})`);
  check(pill.height <= 90, `the confirm pill is compact (${Math.round(pill.height)}px)`);
}

/**
 * The helper drawer: a tab at the edge that slides out above the progress track and
 * shows every helper card enlarged, with whose it is and whether it is used. A tap on
 * a card enlarges it alone. `players` helper cards are expected.
 */
async function helperDrawerTour(page, device, players, shotName) {
  check((await page.locator('.w-hd-wrap.open').count()) === 0, 'the helper drawer is collapsed by default');
  check(!(await page.locator('#w-helpers').isVisible()), 'the collapsed drawer shows no cards');
  await tap(page.locator('.w-hd-tab'));
  await page.locator('.w-hd-wrap.open #w-helpers').waitFor({ state: 'visible' });
  await page.waitForTimeout(350);
  const items = page.locator('#w-helpers .w-hd-item');
  check((await items.count()) === players, `the drawer shows every helper (${players})`);
  check((await page.locator('#w-helpers .w-hd-item:first-child.mine').count()) === 1, 'my helper comes first');
  const first = await items.first().locator('.w-card').boundingBox();
  const small = await page.locator('.w-arc .w-helper.mini').first().boundingBox();
  check(first.width >= small.width * 2.5, `the drawer cards are enlarged (${Math.round(small.width)} -> ${Math.round(first.width)}px)`);
  check(((await items.first().locator('.w-used-badge').textContent()) ?? '').length > 0, 'every card says whether its helper is used');
  const geo = await page.evaluate(() => {
    const d = document.querySelector('#w-helpers').getBoundingClientRect();
    const c = document.querySelector('.w-centre').getBoundingClientRect();
    const tr = document.querySelector('#w-track').getBoundingClientRect();
    return { dBottom: d.bottom, dTop: d.top, cTop: c.top, trTop: tr.top, dRight: d.right, vw: innerWidth, stageTop: document.querySelector('.w-stage').getBoundingClientRect().top };
  });
  check(geo.dBottom <= geo.cTop + 1 && geo.dBottom <= geo.trTop + 1, `the drawer opens above the progress track (${Math.round(geo.dBottom)} <= ${Math.round(geo.trTop)})`);
  check(geo.dRight <= geo.vw, 'the drawer stays on the screen');
  if (shotName) await shot(page, device, shotName);
  // Tap my card: the single-card zoom, with the use button only when I can use it now.
  await tap(page.locator('#w-helpers .w-hd-item').first());
  await page.locator('.w-overlay.card').waitFor();
  check((await page.locator('.w-overlay.card .w-big-cap').count()) === 1, 'the single-card zoom names the helper and its state');
  return true;
}

/** One ordinary turn: solo cut when offered, else point at a wire, pick my own wire, confirm. */
async function plainTurn(page) {
  const solo = page.locator('.w-tray-acts button.w-solo-cut');
  if (await solo.count()) {
    // The solo cut starts from my tray and asks for a confirmation first.
    await solo.first().click({ timeout: 3000 });
    const label = (await page.locator('button.w-confirm:not([disabled])').textContent({ timeout: 3000 })) ?? '';
    check(/przetnij wszystkie kable/.test(label), `the solo cut asks for a confirmation (${label})`);
    await checkPillClear(page);
    await page.locator('button.w-confirm').click({ timeout: 3000 });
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
async function playToEnd(page, { onTurn, stop } = {}) {
  let turns = 0;
  const deadline = Date.now() + 170_000;
  while (Date.now() < deadline) {
    if (await page.locator('section.w-end').count()) return turns;
    if (!(await myTurn(page)) || (await page.locator('section.w-marks').count())) {
      await page.waitForTimeout(100);
      continue;
    }
    if (stop && (await stop())) return turns;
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
    if (full) await cardsTour(page, device, equipment, players);
  });
  await sideTour(page);
  check((await page.locator('section.w-action, .w-hint').count()) === 0, 'there is no bottom hint bar');
  const log = await text(page.locator('.w-log-list li.ev-mark'));
  check((log.match(/oznaczył/g) ?? []).length === players, `every player marked one wire (${(log.match(/oznaczył/g) ?? []).length})`);
  const marksLeft = await page.locator('#w-pool .w-pool-item').evaluateAll((els) => els.reduce((s, e) => s + Number(e.dataset.left), 0));
  check(marksLeft === 24 - players, `${players} tokens left the pool (${marksLeft} of 24 left)`);

  // Tapping another player's stand zooms it; the button closes the zoom.
  await openZoom(page);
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
      if (!done.detector && (await page.locator('.w-hd-item.mine.usable').count())) {
        // A retried turn may have left picks behind: start from an idle turn.
        await page.locator('button.w-cancel').click({ timeout: 500 }).catch(() => {});
        check((await page.locator('.w-helper.mine').getAttribute('data-used')) === '0', 'my helper card is unused before the detector');
        check((await page.locator('.w-act').count()) === 0 && (await page.locator('.w-hint:visible').count()) === 0, 'an idle turn shows no bar and no hint');
        // Desktop: drawer -> card -> zoom -> "Użyj". Phone: tap my own helper card -> zoom -> "Użyj".
        if (device === 'desktop') {
          await helperDrawerTour(page, device, players, null);
        } else {
          await tap(page.locator('.w-helper.mine .w-card'));
          await page.locator('.w-overlay.card').waitFor();
        }
        await page.waitForTimeout(250);
        await shot(page, device, 'helper-zoom-use');
        await tap(page.locator('.w-overlay.card button.w-helper-use'));
        await page.locator('.w-overlay.card').waitFor({ state: 'detached' });
        check((await page.locator('.w-hd-wrap.open').count()) === 0, 'using the helper closes the drawer');
        check(/Wykrywacz/.test((await page.locator('.w-act .w-hint').textContent()) ?? ''), 'the detector asks for two wires on one stand (small hint in the pill)');
        await checkPillClear(page, 'confirm-pill');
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
        done.detector = true;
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

/**
 * The sectors of the table (the rotated stands of the others, the middle, the
 * edge cards, my seat, the pool tab) must not overlap, the stands must stay inside
 * the felt and nothing inside a stand may spill over. Rotated stands are compared
 * as real quadrilaterals (a bounding box of a turned stand overlaps its neighbour
 * although the stands do not touch).
 */
async function checkNoOverlap(page, label) {
  const problems = await page.evaluate(() => {
    const quadOf = (el) => {
      const prev = el.style.transform;
      el.style.transform = 'none';
      const r = el.getBoundingClientRect();
      el.style.transform = prev;
      const cs = getComputedStyle(el);
      const m = new DOMMatrix(cs.transform === 'none' ? undefined : cs.transform);
      const [ox, oy] = cs.transformOrigin.split(' ').map(parseFloat);
      const cx = r.left + ox;
      const cy = r.top + oy;
      return [
        [r.left, r.top],
        [r.right, r.top],
        [r.right, r.bottom],
        [r.left, r.bottom],
      ].map(([x, y]) => {
        const p = m.transformPoint(new DOMPoint(x - cx, y - cy));
        return { x: p.x + cx, y: p.y + cy };
      });
    };
    const axes = (q) =>
      q.map((p, i) => {
        const n = q[(i + 1) % q.length];
        const len = Math.hypot(n.x - p.x, n.y - p.y) || 1;
        return { x: -(n.y - p.y) / len, y: (n.x - p.x) / len };
      });
    const hit = (a, b) => {
      for (const ax of [...axes(a), ...axes(b)]) {
        const proj = (q) => {
          const d = q.map((p) => p.x * ax.x + p.y * ax.y);
          return [Math.min(...d), Math.max(...d)];
        };
        const [a0, a1] = proj(a);
        const [b0, b1] = proj(b);
        if (a1 <= b0 + 1 || b1 <= a0 + 1) return false;
      }
      return true;
    };
    const items = [];
    const add = (name, el) => el && el.getClientRects().length && items.push({ name, el, q: quadOf(el) });
    document.querySelectorAll('.w-arc .w-stand').forEach((el) => add(`arc stand ${el.dataset.stand}`, el));
    document.querySelectorAll('.w-mine-stands .w-stand').forEach((el) => add(`my stand ${el.dataset.stand}`, el));
    add('middle', document.querySelector('.w-centre'));
    add('edge', document.querySelector('.w-edge'));
    add('my helper', document.querySelector('.w-helper.mine'));
    add('pool tab', document.querySelector('.w-pool-tab'));
    add('helper tab', document.querySelector('.w-hd-tab'));
    const out = [];
    for (let i = 0; i < items.length; i++) {
      for (let j = i + 1; j < items.length; j++) {
        if (hit(items[i].q, items[j].q)) {
          const box = (q) => `[${Math.round(Math.min(...q.map((p) => p.x)))},${Math.round(Math.min(...q.map((p) => p.y)))} - ${Math.round(Math.max(...q.map((p) => p.x)))},${Math.round(Math.max(...q.map((p) => p.y)))}]`;
          out.push(`${items[i].name} ${box(items[i].q)} overlaps ${items[j].name} ${box(items[j].q)}`);
        }
      }
    }
    const stage = document.querySelector('.w-stage').getBoundingClientRect();
    for (const it of items.filter((x) => x.name.includes('stand'))) {
      const out2 = it.q.some((p) => p.x < stage.left - 1 || p.x > stage.right + 1 || p.y < stage.top - 1 || p.y > stage.bottom + 1);
      if (out2) out.push(`${it.name} leaves the table`);
    }
    for (const s of document.querySelectorAll('.w-stand')) {
      const w = s.querySelector('.w-wires');
      if (w && w.scrollWidth > w.clientWidth + 1) out.push(`wires of stand ${s.dataset.stand} spill over (${w.scrollWidth} > ${w.clientWidth})`);
    }
    return out;
  });
  check(problems.length === 0, `no sector overlaps at ${label}${problems.length ? `: ${problems.join('; ')}` : ''}`);
}

/**
 * The table at several screen sizes: the sectors must not overlap and the page
 * must fit (no scroll on a desktop, no sideways scroll on a phone); then a
 * zoomed stand is really bigger than on the arc. Screenshots go to
 * wire-<size>-table.jpg and wire-<size>-zoomed-stand.jpg.
 */
async function sizesGame(browser, device) {
  console.log(`\n== sizes: ${device} ==`);
  const { context, page, errors } = await newPage(browser, device);
  await page.goto(`${BASE}/g/wire-coop`);
  await page.locator('select[name=mission]').waitFor();
  await createRoom(page, { seats: 4 });
  await checkNoOverlap(page, `${device} (start)`);
  await setupMark(page);
  const cuts = () => page.locator('.w-stage .w-wire.cut').count();
  await playToEnd(page, { stop: async () => (await cuts()) >= 3 });
  await page.waitForTimeout(600);
  const phone = device === 'phone';
  await checkNoOverlap(page, `${device} (mid-game)`);
  if (!phone) {
    const scroll = await page.evaluate(() => document.documentElement.scrollHeight - innerHeight);
    check(scroll <= 1, `the desktop table does not scroll the page at ${device} (${scroll}px over)`);
  } else {
    const over = await page.evaluate(() => document.documentElement.scrollWidth - innerWidth);
    check(over <= 1, `the phone page does not scroll sideways (${over}px)`);
  }
  // Cut wires lie in front of the tray: the tray keeps a gap (a stub), the cut piece is below it on my stand.
  const nCut = await cuts();
  if (nCut) {
    check((await page.locator('.w-cut.has').count()) === nCut, `every cut wire lies in front of its tray (${nCut})`);
    const geo = await page.evaluate(() => {
      const c = document.querySelector('.w-stand.mine .w-cell .w-cut.has');
      if (!c) return null;
      const cell = c.closest('.w-cell');
      return { wire: cell.querySelector('.w-wire').getBoundingClientRect(), cut: c.getBoundingClientRect(), stub: cell.querySelector('.w-wire svg text') === null };
    });
    if (geo) check(geo.cut.top >= geo.wire.bottom - 1 && geo.stub, 'my cut wire lies below its tray, the tray has a gap (no value left in it)');
  }
  check((await page.locator('.w-no').count()) === 0, 'the wires carry no position numbers');
  const look = await page.evaluate(() => {
    const empty = [...document.querySelectorAll('.w-mark.empty')];
    // The turn highlight must sit on the (turned) stand, not on the straight zone around it: try both classes on.
    const zone = document.querySelector('.w-arc .w-zone.z-top');
    const stand = zone.querySelector('.w-stand');
    const had = [zone.classList.contains('active'), stand.classList.contains('active')];
    zone.classList.add('active');
    stand.classList.add('active');
    const out = { zone: getComputedStyle(zone).boxShadow, stand: getComputedStyle(stand).boxShadow, standTilted: getComputedStyle(stand).transform !== 'none' };
    if (!had[0]) zone.classList.remove('active');
    if (!had[1]) stand.classList.remove('active');
    return { emptyHidden: empty.length > 0 && empty.every((e) => getComputedStyle(e).visibility === 'hidden'), ...out };
  });
  check(look.emptyHidden, 'empty mark slots draw nothing');
  check(look.zone === 'none' && look.stand !== 'none', 'the turn highlight is on the stand (it turns with it), not on the straight zone');
  await shot(page, device, '4p-table');
  if (phone) {
    await page.locator('.w-stage').scrollIntoViewIfNeeded();
    await shot(page.locator('.w-stage'), device, '4p-table-full');
  }
  // Zoom: the cells of the zoomed stand are clearly bigger than on the arc, helper and state are readable.
  const small = await page.locator('.w-arc .w-stand').first().locator('.w-wire').first().boundingBox();
  await openZoom(page);
  await page.locator('section.w-zoom').waitFor();
  const big = await page.locator('section.w-zoom .w-wire').first().boundingBox();
  check(big.width >= small.width * 1.5, `the zoomed stand is bigger (${Math.round(small.width)} -> ${Math.round(big.width)}px per wire)`);
  check((await page.locator('section.w-zoom .w-zoom-helper .w-used-badge').count()) === 1, 'the zoom shows the helper card and whether it is used');
  const fits = await page.evaluate(() => {
    const z = document.querySelector('section.w-zoom').getBoundingClientRect();
    return z.bottom <= innerHeight && z.right <= innerWidth + 1 && document.querySelector('section.w-zoom').scrollWidth <= document.querySelector('section.w-zoom').clientWidth + 1;
  });
  check(fits, 'the zoom panel fits the screen');
  await shot(page, device, '4p-zoomed-stand');
  await tap(page.locator('section.w-zoom button:has-text("Zamknij")'));
  await page.locator('section.w-zoom').waitFor({ state: 'detached', timeout: 5000 });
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
  if (want('sizes')) {
    for (const s of SIZES) await sizesGame(browser, `desktop-${s}`);
    await sizesGame(browser, 'phone');
  }
} finally {
  await browser.close();
}
