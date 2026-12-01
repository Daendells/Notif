// Manual check of the real chain: kabar.exe -> the browser's push service (FCM) -> Chrome.
// Opens a headed Chrome window (parked off-screen) and contacts the real push service.
// Run: cargo build --release, then node e2e/real-push.mjs. Prints PASS or FAIL: <reason>.
import { spawnSync } from 'node:child_process';
import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { chromium } from 'playwright-core';
import { serve } from './serve.mjs';

const KABAR = process.env.KABAR_BIN ?? resolve(fileURLToPath(new URL('../target/release/kabar.exe', import.meta.url)));
const BROWSERS = [
  ['Chrome', process.env.CHROME_PATH ?? 'C:/Program Files/Google/Chrome/Application/chrome.exe'],
  ['Edge', 'C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe'],
];
const WAIT = 30_000;

class SubscribeError extends Error {}

function kabar(home, args, input) {
  const r = spawnSync(KABAR, args, { env: { ...process.env, KABAR_HOME: home }, input, encoding: 'utf8' });
  if (r.error) throw new Error(`cannot run ${KABAR}: ${r.error.message}`);
  return r;
}

async function attempt(executablePath) {
  const home = mkdtempSync(join(tmpdir(), 'kabar-home-'));
  const profile = mkdtempSync(join(tmpdir(), 'kabar-profile-'));
  let server;
  let context;
  try {
    const init = kabar(home, ['init']);
    if (init.status !== 0) throw new Error(`kabar init failed: ${init.stderr}`);
    server = await serve({ vapidKey: init.stdout.trim() });

    context = await chromium.launchPersistentContext(profile, {
      executablePath,
      headless: false,
      args: ['--window-position=-2400,0', '--disable-features=NativeNotifications'],
      // Without these two, the browser never registers with the push service.
      ignoreDefaultArgs: ['--disable-background-networking', '--disable-component-update'],
    });
    const origin = new URL(server.url).origin;
    await context.grantPermissions(['notifications'], { origin });
    const page = context.pages()[0] ?? (await context.newPage());
    await page.goto(server.url);

    await page.getByRole('button', { name: 'Aktifkan notifikasi' }).click();
    try {
      await page.locator('#pair-code').waitFor({ timeout: WAIT });
    } catch {
      throw new SubscribeError('the page could not subscribe to the push service');
    }
    const code = await page.locator('#pair-code').innerText();
    const endpoint = JSON.parse(code.slice(code.indexOf('{'), code.lastIndexOf('}') + 1)).endpoint;

    const pair = kabar(home, ['pair'], code);
    if (pair.status !== 0) throw new Error(`kabar pair failed: ${pair.stderr.trim()}`);
    await expectCard(page, ['Tes berhasil'], 'the test notification did not arrive');

    const hook = kabar(home, ['hook'], JSON.stringify({ hook_event_name: 'Stop', cwd: 'C:\\tmp\\RealPushCheck' }));
    if (hook.status !== 0) throw new Error(`kabar hook exited with ${hook.status}`);
    await expectCard(page, ['Claude selesai', 'RealPushCheck'], 'the hook notification did not arrive');

    return new URL(endpoint).host;
  } finally {
    await context?.close().catch(() => {});
    await server?.close().catch(() => {});
    for (const dir of [home, profile]) cleanUp(dir);
  }
}

// Chrome can still hold profile files on Windows, so a failed cleanup only warns.
function cleanUp(dir) {
  try {
    rmSync(dir, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 });
  } catch (err) {
    console.warn(`Warning: could not remove ${dir}: ${err.message}`);
  }
}

async function expectCard(page, texts, failure) {
  try {
    await page.waitForFunction(
      (want) => {
        const text = document.querySelector('#status-card')?.textContent ?? '';
        return want.every((t) => text.includes(t));
      },
      texts,
      { timeout: WAIT },
    );
  } catch {
    throw new Error(`${failure} within ${WAIT / 1000} s`);
  }
}

let failure = 'no browser found';
for (const [name, path] of BROWSERS) {
  try {
    const host = await attempt(path);
    console.log(`Browser: ${name}`);
    console.log(`Push service: ${host}`);
    console.log('PASS');
    process.exit(0);
  } catch (err) {
    failure = `${name}: ${err.message}`;
    if (!(err instanceof SubscribeError)) break;
  }
}
console.log(`FAIL: ${failure}`);
process.exit(1);
