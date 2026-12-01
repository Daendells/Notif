import { test } from 'node:test';
import assert from 'node:assert/strict';
import { mkdir } from 'node:fs/promises';
import { fileURLToPath } from 'node:url';
import { serve } from './serve.mjs';
import { launch, deliverPush } from './helpers.mjs';

const KEY = 'BFakeKeyForTestsOnly';
const AXE = fileURLToPath(new URL('./node_modules/axe-core/axe.min.js', import.meta.url));
const SCREENS = fileURLToPath(new URL('./screens/', import.meta.url));
const T = { timeout: 30000 };

const PAIR_START = "Pasang kode Kabar ini dengan menjalankan perintah berikut di laptop:\n~/.kabar/kabar.exe pair '{";
const ENDPOINT = 'https://fcm.googleapis.com/fcm/send/test';

// Starts a server and a browser with the given options, runs fn, and always cleans both up.
async function withApp({ vapidKey = KEY, missing, fake, init, colorScheme, clock, userAgent } = {}, fn) {
  const server = await serve({ vapidKey, missing });
  const app = await launch({ fakeSubscription: fake, userAgent });
  if (init) await app.context.addInitScript(init);
  if (colorScheme) await app.page.emulateMedia({ colorScheme });
  if (clock) await app.page.clock.install({ time: clock });
  try {
    await app.page.goto(server.url);
    await fn({ ...app, server });
  } finally {
    await app.close();
    await server.close();
  }
}

const unsubscribed = { subscribed: false };
const subscribed = { subscribed: true };
const role = (page, name, text, exact = true) => page.getByRole(name, { name: text, exact });

async function seed(page, events) {
  await page.evaluate(async (list) => {
    for (const e of list) await KabarDB.add(e);
  }, events);
  await page.reload();
}

const at = (daysBack, hour = 12) => {
  const d = new Date();
  return new Date(d.getFullYear(), d.getMonth(), d.getDate() - daysBack, hour).getTime();
};

async function enable(page) {
  await role(page, 'button', 'Aktifkan notifikasi').click();
  await role(page, 'heading', 'Satu langkah lagi').waitFor();
}

test('unconfigured key says the laptop is not set up', T, async () => {
  await withApp({ vapidKey: 'REPLACE_ME' }, async ({ page }) => {
    await page.getByText('Kabar belum disiapkan di laptop.').waitFor();
  });
});

test('no service worker says to open Chrome', T, async () => {
  const init = () => Object.defineProperty(navigator, 'serviceWorker', { value: undefined });
  await withApp({ init }, async ({ page }) => {
    await page
      .getByText('Browser ini belum bisa menerima notifikasi Kabar. Buka halaman ini di Chrome.')
      .waitFor();
  });
});

test('inactive shows the onboarding', T, async () => {
  await withApp({ fake: unsubscribed }, async ({ page }) => {
    await role(page, 'heading', 'Tahu saat Claude selesai').waitFor();
    await role(page, 'button', 'Aktifkan notifikasi').waitFor();
    await page.getByText('Chrome akan meminta izin. Pilih Izinkan.').waitFor();
    assert.equal(await page.locator('#history li.event').count(), 0);
  });
});

test('denied permission shows the blocked state', T, async () => {
  const init = () => Object.defineProperty(Notification, 'permission', { get: () => 'denied' });
  await withApp({ fake: unsubscribed, init }, async ({ page }) => {
    await role(page, 'heading', 'Notifikasi diblokir').waitFor();
    await page.getByText('Chrome sedang memblokir notifikasi dari Kabar.').waitFor();
  });
});

test('subscription made with an old key falls back to onboarding', T, async () => {
  await withApp({ fake: { subscribed: true, oldKey: true } }, async ({ page }) => {
    // The first visit has no worker registration yet, so the old subscription shows on the reload.
    await page.evaluate(() => navigator.serviceWorker.ready);
    await page.reload();
    await role(page, 'heading', 'Tahu saat Claude selesai').waitFor();
    await page.waitForFunction(() => sessionStorage.getItem('fake.unsubscribed') === '1');
    await enable(page);
    await page.reload();
    await role(page, 'heading', 'Satu langkah lagi').waitFor();
  });
});

test('a failed subscribe offers to try again', T, async () => {
  const init = () => {
    PushManager.prototype.subscribe = async () => {
      throw new Error('offline');
    };
  };
  await withApp({ fake: unsubscribed }, async ({ context, page, server }) => {
    await context.addInitScript(init);
    await page.goto(server.url);
    await role(page, 'button', 'Aktifkan notifikasi').click();
    await page
      .getByText('Notifikasi belum bisa diaktifkan. Periksa koneksi internet, lalu coba lagi.')
      .waitFor();
    await role(page, 'button', 'Coba lagi').waitFor();
  });
});

test('pairing shows the code and copies it', T, async () => {
  await withApp({ fake: unsubscribed }, async ({ context, page }) => {
    await context.grantPermissions(['notifications', 'clipboard-read', 'clipboard-write']);
    await enable(page);
    const code = await page.locator('#pair-code').textContent();
    assert.ok(code.startsWith(PAIR_START), code);
    assert.ok(code.includes(ENDPOINT));
    assert.ok(code.endsWith("'"));
    assert.equal(await page.evaluate(() => localStorage.getItem('kabar.shownCode')), code);
    await page.getByText('Menunggu notifikasi tes dari laptop').waitFor();
    await role(page, 'button', 'Salin kode').click();
    await page.getByText('Kode sudah disalin.').waitFor();
    // Windows turns line breaks into CRLF on the clipboard.
    const copied = await page.evaluate(() => navigator.clipboard.readText());
    assert.equal(copied.replace(/\r\n/g, '\n'), code);
  });
});

test('a failing clipboard shows the long-press hint', T, async () => {
  await withApp({ fake: unsubscribed }, async ({ page }) => {
    await page.evaluate(() => {
      Object.defineProperty(navigator, 'clipboard', {
        value: { writeText: () => Promise.reject(new Error('no')) },
      });
    });
    await enable(page);
    await role(page, 'button', 'Salin kode').click();
    await page.getByText('Tekan lama kode di atas untuk menyalin.').waitFor();
  });
});

test('pairing switches to main on the test push', T, async () => {
  await withApp({ fake: unsubscribed }, async ({ context, page }) => {
    await enable(page);
    await deliverPush(context, page, JSON.stringify({ v: 1, at: Date.now(), kind: 'test', project: '' }));
    await role(page, 'heading', 'Tes berhasil').waitFor();
    await page.locator('#status-card').getByText('Claude Code').waitFor();
  });
});

test('main groups history by day', T, async () => {
  await withApp({ fake: subscribed }, async ({ page }) => {
    await seed(page, [
      { kind: 'done', project: 'Portfolio', at: Date.now() },
      { kind: 'wait', reason: 'question', project: 'Kabar', at: at(1) },
      { kind: 'wait', reason: 'permission', project: 'Encore', at: at(5, 9) },
      { kind: 'error', reason: 'rate_limit', project: 'Tirai', at: at(5, 8) },
    ]);
    await page.locator('#history li.event').first().waitFor();
    assert.match(await page.locator('#status-card').innerText(), /Claude selesai[\s\S]*Portfolio[\s\S]*baru saja/);
    const days = await page.locator('#history section.day > h3').allInnerTexts();
    assert.equal(days[0], 'Hari ini');
    assert.equal(days[1], 'Kemarin');
    assert.match(days[2], /^[A-Z][a-z]+, \d{1,2} [A-Z][a-z]+$/);
    const rows = await page.locator('#history section.day > ol > li.event').allInnerTexts();
    assert.equal(rows.length, 4);
    assert.match(rows[0], /Selesai\s+Portfolio/);
    assert.match(rows[1], /Menunggu jawaban\s+Kabar/);
    assert.match(rows[2], /Menunggu izin\s+Encore/);
    assert.match(rows[3], /Terhenti\s+Tirai · batas pemakaian tercapai/);
    assert.match(rows[1], /12\.00/);
  });
});

test('relative time strings', T, async () => {
  await withApp({}, async ({ page }) => {
    const now = new Date(2026, 11, 2, 10, 0).getTime();
    const cases = [
      [now - 30e3, 'baru saja'],
      [now - 5 * 60e3, '5 menit lalu'],
      [now - 2 * 3600e3, '2 jam lalu'],
      [new Date(2026, 11, 1, 19, 42).getTime(), 'kemarin, 19.42'],
      [new Date(2026, 10, 30, 19, 42).getTime(), '30 Nov, 19.42'],
    ];
    const got = await page.evaluate(
      ([cases, now]) => cases.map(([at]) => KabarApp.relativeTime(at, now)),
      [cases, now],
    );
    assert.deepEqual(got, cases.map(([, want]) => want));
  });
});

test('state order', T, async () => {
  await withApp({}, async ({ page }) => {
    const base = { supported: true, configured: true, permission: 'granted', hasSubscription: true, eventCount: 1 };
    const states = await page.evaluate(
      (base) =>
        [
          { supported: false, configured: false },
          { configured: false, permission: 'denied' },
          { permission: 'denied', hasSubscription: false },
          { hasSubscription: false },
          { eventCount: 0 },
          {},
        ].map((o) => KabarApp.computeState({ ...base, ...o })),
      base,
    );
    assert.deepEqual(states, ['unsupported', 'unconfigured', 'blocked', 'inactive', 'pairing', 'main']);
  });
});

test('clear history asks first', T, async () => {
  await withApp({ fake: subscribed }, async ({ page }) => {
    await seed(page, [
      { kind: 'done', project: 'A', at: Date.now() },
      { kind: 'done', project: 'B', at: Date.now() - 1000 },
    ]);
    const rows = page.locator('#history li.event');
    await rows.first().waitFor();
    await role(page, 'button', 'Hapus riwayat').click();
    await page.getByText('Hapus semua riwayat di laptop ini?').waitFor();
    await role(page, 'button', 'Batal').click();
    assert.equal(await rows.count(), 2);
    await role(page, 'button', 'Hapus riwayat').click();
    await role(page, 'button', 'Hapus').click();
    await role(page, 'heading', 'Satu langkah lagi').waitFor();
    assert.equal(await rows.count(), 0);
    assert.equal(await page.evaluate(async () => (await KabarDB.list()).length), 0);
  });
});

test('changed code banner', T, async () => {
  const banner = 'Kode di laptop ini berubah. Kirim kode baru ke Claude Code supaya notifikasi tetap sampai.';
  await withApp({ fake: subscribed }, async ({ page }) => {
    await seed(page, [{ kind: 'done', project: 'A', at: Date.now() }]);
    await page.locator('#history li.event').first().waitFor();
    assert.equal(await page.getByText(banner).count(), 0, 'no banner without a stored code');
    await page.evaluate(() => localStorage.setItem('kabar.shownCode', 'an older code'));
    await page.reload();
    await page.getByText(banner).waitFor();
    await role(page, 'button', 'Tampilkan kode', true).click();
    await page.locator('#pair-code').waitFor();
    assert.equal(await page.getByText(banner).count(), 0);
    assert.ok((await page.locator('#pair-code').textContent()).startsWith(PAIR_START));
    await page.getByText('Kirim kode ini ke Claude Code kalau notifikasi berhenti datang.').waitFor();
    await page.reload();
    await page.locator('#history li.event').first().waitFor();
    assert.equal(await page.getByText(banner).count(), 0, 'no banner when the code is unchanged');
  });
});

test('accessibility and screenshots, light and dark', { timeout: 120000 }, async () => {
  await mkdir(SCREENS, { recursive: true });
  for (const scheme of ['light', 'dark']) {
    await withApp({ fake: unsubscribed, colorScheme: scheme }, async ({ page }) => {
      await page.setViewportSize({ width: 412, height: 915 });
      const check = async (name) => {
        await page.screenshot({ path: `${SCREENS}${name}-${scheme}.png`, fullPage: true });
        if ((await page.evaluate(() => typeof axe)) === 'undefined') await page.addScriptTag({ path: AXE });
        const { violations } = await page.evaluate(() => axe.run());
        const bad = violations.filter((v) => ['serious', 'critical'].includes(v.impact));
        assert.deepEqual(
          bad.map((v) => ({ id: v.id, nodes: v.nodes.map((n) => n.html.slice(0, 120)) })),
          [],
          `${name} ${scheme}`,
        );
      };
      await role(page, 'heading', 'Tahu saat Claude selesai').waitFor();
      await check('inactive');
      await enable(page);
      await check('pairing');
      const base = Date.now();
      await page.evaluate(async (base) => {
        const events = [
          { kind: 'done', project: 'Portfolio', at: base },
          { kind: 'wait', reason: 'permission', project: 'Kabar', at: base - 3600e3 },
          { kind: 'wait', reason: 'question', project: 'Encore', at: base - 2 * 3600e3 },
          { kind: 'error', reason: 'rate_limit', project: 'Tirai', at: base - 86400e3 },
          { kind: 'test', project: '', at: base - 5 * 86400e3 },
        ];
        for (const e of events) await KabarDB.add(e);
      }, base);
      await page.reload();
      await page.locator('#history li.event').first().waitFor();
      await check('main');
      await role(page, 'button', 'Tampilkan kode pasangan').click();
      await role(page, 'button', 'Hapus riwayat').click();
      await check('main-panel');
    });
  }
});

const denied = () => Object.defineProperty(Notification, 'permission', { get: () => 'denied' });
// The worker cannot install when a shell file is missing, so `serviceWorker.ready` never settles.
const BROKEN_DEPLOY = ['icons/badge-96.png'];

test('onboarding shows and subscribing ends in a message when the worker cannot install', { timeout: 40000 }, async () => {
  await withApp({ fake: unsubscribed, missing: BROKEN_DEPLOY }, async ({ page }) => {
    await role(page, 'heading', 'Tahu saat Claude selesai').waitFor({ timeout: 3000 });
    await role(page, 'button', 'Aktifkan notifikasi').click();
    await page
      .getByText('Notifikasi belum bisa diaktifkan. Periksa koneksi internet, lalu coba lagi.')
      .waitFor({ timeout: 15000 });
    await role(page, 'button', 'Coba lagi').waitFor();
  });
});

test('unconfigured and blocked do not wait for the worker', T, async () => {
  await withApp({ vapidKey: 'REPLACE_ME', missing: BROKEN_DEPLOY }, async ({ page }) => {
    await page.getByText('Kabar belum disiapkan di laptop.').waitFor({ timeout: 3000 });
  });
  await withApp({ fake: unsubscribed, init: denied, missing: BROKEN_DEPLOY }, async ({ page }) => {
    await role(page, 'heading', 'Notifikasi diblokir').waitFor({ timeout: 3000 });
  });
});

const waitText = (page, selector, pattern) =>
  page.waitForFunction(
    ([selector, source]) => new RegExp(source).test(document.querySelector(selector)?.textContent ?? ''),
    [selector, pattern.source],
    { timeout: 3000 },
  );
const setHidden = (page, hidden) =>
  page.evaluate((hidden) => {
    Object.defineProperty(document, 'hidden', { value: hidden, configurable: true });
    document.dispatchEvent(new Event('visibilitychange'));
  }, hidden);
const addEvent = (page, at) =>
  page.evaluate(async (at) => {
    await navigator.serviceWorker.ready;
    await KabarDB.add({ kind: 'done', project: 'Portfolio', at });
    document.dispatchEvent(new Event('visibilitychange'));
  }, at);

test('times and day headings are right the moment the page becomes visible', T, async () => {
  const clock = new Date(2026, 11, 1, 23, 58, 0);
  await withApp({ fake: subscribed, clock }, async ({ page }) => {
    await addEvent(page, new Date(2026, 11, 1, 23, 55, 30).getTime());
    await waitText(page, '#status-card .when', /^2 menit lalu$/);
    await waitText(page, '#history .day > h3', /^Hari ini$/);
    await setHidden(page, true);
    await page.clock.fastForward(10 * 60 * 1000);
    assert.equal(await page.locator('#status-card .when').textContent(), '2 menit lalu', 'hidden pages do not tick');
    await setHidden(page, false);
    await waitText(page, '#status-card .when', /^12 menit lalu$/);
    await waitText(page, '#history .day > h3', /^Kemarin$/);
  });
});

test('times and day headings follow the 60 second tick', T, async () => {
  const clock = new Date(2026, 11, 1, 23, 59, 0);
  await withApp({ fake: subscribed, clock }, async ({ page }) => {
    await addEvent(page, new Date(2026, 11, 1, 23, 58, 30).getTime());
    await waitText(page, '#status-card .when', /^baru saja$/);
    await waitText(page, '#history .day > h3', /^Hari ini$/);
    await page.clock.runFor(90 * 1000);
    await waitText(page, '#status-card .when', /^\d+ menit lalu$/);
    await waitText(page, '#history .day > h3', /^Kemarin$/);
  });
});

const ANDROID_UA =
  'Mozilla/5.0 (Linux; Android 14; Pixel 8) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Mobile Safari/537.36';
const DESKTOP_SITE_UA =
  'Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36';

// The browser under test runs on Windows, so the operating system is faked as well.
function onAndroid() {
  Object.defineProperty(Navigator.prototype, 'platform', { get: () => 'Linux armv81' });
  Object.defineProperty(Navigator.prototype, 'userAgentData', { get: () => ({ platform: 'Android', mobile: true }) });
}
function onAndroidDesktopSite() {
  Object.defineProperty(Navigator.prototype, 'platform', { get: () => 'Linux armv81' });
  Object.defineProperty(Navigator.prototype, 'userAgentData', { get: () => ({ platform: 'Linux', mobile: false }) });
}

test('the wording follows the device: laptop here, HP on a phone', T, async () => {
  await withApp({ fake: unsubscribed }, async ({ page }) => {
    await page
      .getByText('Laptop Anda akan menampilkan notifikasi saat Claude selesai bekerja, menunggu izin, atau butuh jawaban Anda.')
      .waitFor();
    await enable(page);
    await page.getByText('Claude akan menjalankan perintah di dalamnya dan mengirim notifikasi tes ke laptop ini.').waitFor();
  });
  await withApp({ fake: unsubscribed, userAgent: ANDROID_UA, init: onAndroid }, async ({ page }) => {
    await page.getByText('HP Anda akan berbunyi saat Claude selesai bekerja, menunggu izin, atau butuh jawaban Anda.').waitFor();
    await enable(page);
    await page.getByText('Claude akan menjalankan perintah di dalamnya dan mengirim notifikasi tes ke HP ini.').waitFor();
  });
});

// Chrome's "desktop site" mode on a phone sends a desktop user agent. The phone must still count as
// a phone, or its notifications would lose their sound (seen on 2 Dec).
test('a phone in desktop-site mode still counts as a phone', T, async () => {
  await withApp({ fake: unsubscribed, userAgent: DESKTOP_SITE_UA, init: onAndroidDesktopSite }, async ({ page }) => {
    await page.getByText('HP Anda akan berbunyi saat Claude selesai bekerja, menunggu izin, atau butuh jawaban Anda.').waitFor();
    assert.equal(await page.evaluate(() => KabarCopy.onLaptop), false);
  });
});
