import { chromium } from 'playwright-core';

const CHROME = process.env.CHROME_PATH ?? 'C:/Program Files/Google/Chrome/Application/chrome.exe';

// Starts Chrome with notifications allowed for its origin.
// Set HEADED=1 to run with a window parked off-screen instead of headless.
export async function launch({ headless = !process.env.HEADED } = {}) {
  const browser = await chromium.launch({
    executablePath: CHROME,
    headless,
    // Native Windows toasts hide notifications from getNotifications(), so use Chrome's own.
    args: ['--disable-features=NativeNotifications', ...(headless ? [] : ['--window-position=-2400,0'])],
  });
  const context = await browser.newContext({ permissions: ['notifications'] });
  const page = await context.newPage();
  return { browser, context, page, close: () => browser.close() };
}

// Delivers a push message to the page's service worker, like DevTools' Push button.
export async function deliverPush(context, page, data) {
  const scope = new URL('./', page.url()).href;
  await page.evaluate(async () => {
    const reg = await navigator.serviceWorker.ready;
    if (!reg.active) throw new Error('service worker is not active');
  });
  const cdp = await context.newCDPSession(page);
  const registrationId = new Promise((done) => {
    cdp.on('ServiceWorker.workerRegistrationUpdated', ({ registrations }) => {
      const found = registrations.find((r) => r.scopeURL === scope);
      if (found) done(found.registrationId);
    });
  });
  await cdp.send('ServiceWorker.enable');
  await cdp.send('ServiceWorker.deliverPushMessage', {
    origin: new URL(page.url()).origin,
    registrationId: await registrationId,
    data,
  });
  await cdp.detach();
}

export function getNotifications(page) {
  return page.evaluate(async () => {
    const reg = await navigator.serviceWorker.ready;
    return (await reg.getNotifications()).map(({ title, body, tag }) => ({ title, body, tag }));
  });
}
