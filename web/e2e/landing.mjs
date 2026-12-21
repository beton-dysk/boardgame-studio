// Playwright check of the "Lądowanie" lab panel against a running server with LAB_PASSWORD=<PW>:
// pastes a generator link, runs crew and oracle, asserts the dashboard and saves screenshots to $OUT.
//   docker run --rm --name labtmp-landing-e2e --network host -e BASE=http://localhost:8099 -e PW=testpw \
//     -e LINK='https://skyteam.fly.dev/#…' -e OUT=/out -v "$PWD/web/e2e:/e2e:ro" -v <review dir>:/out \
//     -w /tmp mcr.microsoft.com/playwright:v1.65.2-noble \
//     sh -c 'npm i -s playwright@1.65.2 && cp /e2e/landing.mjs . && node landing.mjs'
import { chromium } from 'playwright';

const BASE = process.env.BASE ?? 'http://localhost:8080';
const PW = process.env.PW ?? '';
const LINK = process.env.LINK ?? '';
const GAMES = process.env.GAMES ?? '2000';
const OUT = process.env.OUT ?? '/tmp';

const browser = await chromium.launch(process.env.CHROME ? { executablePath: process.env.CHROME } : {});
const page = await browser.newPage({ viewport: { width: 1280, height: 1000 } });
await page.goto(`${BASE}/lab`);
await page.fill('input[type=password]', PW);
await page.click('button[type=submit]');
await page.selectOption('#lab-game', 'crew-landing');
await page.fill('#landing-link', LINK);
await page.dispatchEvent('#landing-link', 'change');
await page.waitForSelector('.landing-unsupported, .landing-builder .lab-note');
await page.fill('#landing-games', GAMES);
await page.screenshot({ path: `${OUT}/landing-builder.png`, fullPage: true });
await page.click('#landing-run');
await page.waitForSelector('.landing-wins', { timeout: 280000 });
await page.waitForSelector('.landing-replays');
const rows = await page.$$eval('.landing-wins tbody tr', (t) => t.map((r) => r.textContent));
const losses = await page.$$eval('.landing-bar-row', (t) => t.length);
const replay = await page.$$eval('.landing-round', (t) => t.length);
console.log(JSON.stringify({ rows, lossBars: losses, replayRounds: replay }));
if (rows.length < 2 || replay < 1) throw new Error('dashboard incomplete');
await page.screenshot({ path: `${OUT}/landing-results.png`, fullPage: true });
await browser.close();
