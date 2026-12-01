import { chromium } from 'playwright-core';

const CHROME = process.env.CHROME_PATH ?? 'C:/Program Files/Google/Chrome/Application/chrome.exe';

// Replaces the page's push subscription calls with a fake, since tests have no push service.
// `subscribed` starts the page with a subscription, otherwise subscribe() creates one,
// and it stays across reloads of the tab like a real subscription.
// `oldKey` makes the starting subscription look like it was made with a different VAPID key.
// Dropping the subscription is recorded as sessionStorage 'fake.unsubscribed'.
function stubPush({ subscribed, oldKey }) {
  if (typeof PushManager === 'undefined') return;
  const pageKey = () => {
    const b64 = KABAR_CONFIG.vapidPublicKey.replace(/-/g, '+').replace(/_/g, '/');
    return Uint8Array.from(atob(b64.padEnd(Math.ceil(b64.length / 4) * 4, '=')), (c) => c.charCodeAt(0)).buffer;
  };
  const make = (old) => ({
    endpoint: 'https://fcm.googleapis.com/fcm/send/test',
    get options() {
      return { applicationServerKey: old ? new Uint8Array([4, 1, 2, 3]).buffer : pageKey() };
    },
    unsubscribe: async () => {
      sub = null;
      sessionStorage.removeItem('fake.subscribed');
      sessionStorage.setItem('fake.unsubscribed', '1');
      return true;
    },
    toJSON() {
      return {
        endpoint: this.endpoint,
        expirationTime: null,
        keys: { p256dh: 'B' + 'A'.repeat(86), auth: 'A'.repeat(22) },
      };
    },
  });
  let sub = sessionStorage.getItem('fake.subscribed')
    ? make(false)
    : subscribed && !sessionStorage.getItem('fake.unsubscribed')
      ? make(oldKey)
      : null;
  PushManager.prototype.getSubscription = async () => sub;
  PushManager.prototype.subscribe = async () => {
    sessionStorage.setItem('fake.subscribed', '1');
    return (sub = make(false));
  };
}

// Starts Chrome with notifications allowed for its origin.
// Set HEADED=1 to run with a window parked off-screen instead of headless.
// Pass `fakeSubscription: { subscribed }` to stub the push subscription, `userAgent` to pose as a phone.
export async function launch({ headless = !process.env.HEADED, fakeSubscription, userAgent } = {}) {
  const browser = await chromium.launch({
    executablePath: CHROME,
    headless,
    // Native Windows toasts hide notifications from getNotifications(), so use Chrome's own.
    args: ['--disable-features=NativeNotifications', ...(headless ? [] : ['--window-position=-2400,0'])],
  });
  const context = await browser.newContext({ permissions: ['notifications'], ...(userAgent ? { userAgent } : {}) });
  if (fakeSubscription) await context.addInitScript(stubPush, fakeSubscription);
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
