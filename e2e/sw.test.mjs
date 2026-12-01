import { test } from 'node:test';
import assert from 'node:assert/strict';
import { serve } from './serve.mjs';
import { launch, deliverPush, getNotifications } from './helpers.mjs';

const KEY = 'BFakeKeyForTestsOnly';

// Starts a server and a browser, runs fn, and always cleans both up.
async function withPage(fn) {
  const server = await serve({ vapidKey: KEY });
  const app = await launch({ fakeSubscription: { subscribed: true } });
  try {
    await app.page.goto(server.url);
    await fn({ ...app, server });
  } finally {
    await app.close();
    await server.close();
  }
}

const payload = (o) => JSON.stringify({ v: 1, at: Date.now(), project: '', ...o });
const rows = (page) => page.locator('#history li.event');
const rowCount = (page, n) =>
  page.waitForFunction((n) => document.querySelectorAll('#history li.event').length === n, n);

test('push done shows notification and history row', { timeout: 30000 }, async () => {
  await withPage(async ({ context, page }) => {
    await deliverPush(context, page, payload({ kind: 'done', project: 'Portfolio' }));
    await rowCount(page, 1);
    assert.match(await rows(page).first().innerText(), /Portfolio/);
    assert.deepEqual(await getNotifications(page), [
      { title: 'Claude selesai', body: 'Portfolio', tag: 'kabar:Portfolio' },
    ]);
  });
});

test('same project replaces the notification', { timeout: 30000 }, async () => {
  await withPage(async ({ context, page }) => {
    await deliverPush(context, page, payload({ kind: 'done', project: 'Portfolio' }));
    await rowCount(page, 1);
    await deliverPush(context, page, payload({ kind: 'error', reason: 'rate_limit', project: 'Portfolio' }));
    await rowCount(page, 2);
    assert.deepEqual(await getNotifications(page), [
      { title: 'Claude terhenti', body: 'Portfolio · batas pemakaian tercapai', tag: 'kabar:Portfolio' },
    ]);
  });
});

test('empty project reads Claude Code', { timeout: 30000 }, async () => {
  await withPage(async ({ context, page }) => {
    await deliverPush(context, page, payload({ kind: 'wait', reason: 'permission', project: '' }));
    await rowCount(page, 1);
    assert.deepEqual(await getNotifications(page), [
      { title: 'Claude menunggu izin', body: 'Claude Code', tag: 'kabar:' },
    ]);
    assert.match(await rows(page).first().innerText(), /Claude Code/);
  });
});

test('question wait and test payloads', { timeout: 30000 }, async () => {
  await withPage(async ({ context, page }) => {
    await deliverPush(context, page, payload({ kind: 'wait', reason: 'question', project: 'A' }));
    await rowCount(page, 1);
    assert.deepEqual(await getNotifications(page), [
      { title: 'Claude menunggu jawaban', body: 'A', tag: 'kabar:A' },
    ]);
    await deliverPush(context, page, payload({ kind: 'test' }));
    await rowCount(page, 2);
    assert.ok(
      (await getNotifications(page)).some(
        (n) =>
          n.title === 'Tes Kabar' &&
          n.body === 'Notifikasi tes sampai di laptop ini.' &&
          n.tag === 'kabar:test',
      ),
    );
  });
});

test('broken payload shows the fallback and stores nothing', { timeout: 30000 }, async () => {
  await withPage(async ({ context, page }) => {
    await deliverPush(context, page, 'not json');
    await page.waitForFunction(
      async () => (await (await navigator.serviceWorker.ready).getNotifications()).length === 1,
    );
    assert.deepEqual(await getNotifications(page), [
      { title: 'Kabar dari Claude Code', body: 'Buka Kabar untuk melihat detailnya.', tag: 'kabar:unknown' },
    ]);
    assert.equal(await rows(page).count(), 0);
    assert.equal(await page.evaluate(async () => (await KabarDB.list()).length), 0);
  });
});

test('history keeps the newest 100', { timeout: 30000 }, async () => {
  await withPage(async ({ page }) => {
    const times = await page.evaluate(async () => {
      for (let i = 1; i <= 105; i++) await KabarDB.add({ kind: 'done', project: 'p' + i, at: i });
      return (await KabarDB.list()).map((e) => e.at);
    });
    assert.equal(times.length, 100);
    assert.equal(times[0], 105);
    assert.equal(times[99], 6);
  });
});

test('history shows offline', { timeout: 30000 }, async () => {
  await withPage(async ({ context, page, server }) => {
    await deliverPush(context, page, payload({ kind: 'done', project: 'Offline' }));
    await rowCount(page, 1);
    // Reload once online so the shell is cached, then cut the network.
    await page.reload();
    await rowCount(page, 1);
    await context.setOffline(true);
    await server.close();
    await page.reload();
    await rowCount(page, 1);
    assert.match(await rows(page).first().innerText(), /Offline/);
  });
});

test('notifications on the laptop are silent because kabar.exe plays the chime', { timeout: 30000 }, async () => {
  await withPage(async ({ context, page }) => {
    await deliverPush(context, page, payload({ kind: 'done', project: 'Portfolio' }));
    await rowCount(page, 1);
    const silent = await page.evaluate(async () =>
      (await (await navigator.serviceWorker.ready).getNotifications()).map((n) => n.silent),
    );
    assert.deepEqual(silent, [true]);
  });
});
