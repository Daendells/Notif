// The Kabar status page: onboarding, pairing code, latest status and history by day.
(() => {
  const T = KabarCopy.page;
  const view = document.getElementById('view');
  const live = document.getElementById('live');

  // ---- Time -------------------------------------------------------------------------------
  const clock = new Intl.DateTimeFormat('id-ID', { hour: '2-digit', minute: '2-digit' });
  const shortDate = new Intl.DateTimeFormat('id-ID', { day: 'numeric', month: 'short' });
  const longDate = new Intl.DateTimeFormat('id-ID', { weekday: 'long', day: 'numeric', month: 'long' });
  const dayStart = (t) => {
    const d = new Date(t);
    return new Date(d.getFullYear(), d.getMonth(), d.getDate());
  };
  const daysAgo = (at, now) => Math.round((dayStart(now) - dayStart(at)) / 864e5);

  function relativeTime(at, now = Date.now()) {
    const minutes = Math.floor((new Date(now) - at) / 6e4);
    if (minutes < 1) return T.justNow;
    if (minutes < 60) return T.minutesAgo(minutes);
    const days = daysAgo(at, now);
    if (days <= 0) return T.hoursAgo(Math.floor(minutes / 60));
    if (days === 1) return T.yesterdayAt(clock.format(at));
    return T.dateAt(shortDate.format(at), clock.format(at));
  }

  function dayLabel(at, now = Date.now()) {
    const days = daysAgo(at, now);
    return days <= 0 ? T.today : days === 1 ? T.yesterday : longDate.format(at);
  }

  // ---- State ------------------------------------------------------------------------------
  function computeState(s) {
    if (!s.supported) return 'unsupported';
    if (!s.configured) return 'unconfigured';
    if (s.permission === 'denied') return 'blocked';
    if (!s.hasSubscription) return 'inactive';
    return s.eventCount ? 'main' : 'pairing';
  }

  const pairingText = (json) => `${T.pairIntro}\n~/.kabar/kabar.exe pair '${json}'`;

  const store = {
    get: () => {
      try {
        return localStorage.getItem('kabar.shownCode');
      } catch {
        return null;
      }
    },
    set: (code) => {
      try {
        localStorage.setItem('kabar.shownCode', code);
      } catch {
        // Private mode: the banner just never shows.
      }
    },
  };

  // Only subscribing needs an active worker. If the worker cannot install (for example a stale
  // deploy is missing a shell file), `ready` never settles, so the wait is bounded.
  const READY_MS = 5000;
  const activeWorker = () =>
    Promise.race([
      navigator.serviceWorker.register('sw.js', { scope: './' }).then(() => navigator.serviceWorker.ready),
      new Promise((_, reject) => setTimeout(() => reject(new Error('service worker not ready')), READY_MS)),
    ]);

  let data = null;
  let lastKey = null;
  let knownMax = null;
  let fresh = new Set();
  let panelOpen = false;
  let confirming = false;
  let busy = false;
  let failed = false;
  let focusId = null;
  let installEvent = null;

  // What the browser knows right away, without any await.
  function snapshot() {
    const supported = !!navigator.serviceWorker && 'PushManager' in window && 'Notification' in window;
    return {
      supported,
      configured: KABAR_CONFIG.vapidPublicKey !== 'REPLACE_ME',
      permission: supported ? Notification.permission : 'default',
      sub: null,
      events: [],
    };
  }

  // A subscription made with another VAPID key (after `kabar init` made a new one) can never be
  // sent to. Without the key to compare, the subscription is kept.
  const madeWithOtherKey = (sub) => {
    const have = sub.options?.applicationServerKey;
    if (!have) return false;
    const got = new Uint8Array(have);
    const want = keyBytes(KABAR_CONFIG.vapidPublicKey);
    return got.length !== want.length || got.some((b, i) => b !== want[i]);
  };

  // The subscription and history do not need an active worker: getRegistration() answers at once.
  async function addStored(d) {
    try {
      const reg = await navigator.serviceWorker.getRegistration();
      d.sub = (await reg?.pushManager.getSubscription()) ?? null;
      if (d.sub && madeWithOtherKey(d.sub)) {
        await d.sub.unsubscribe().catch(() => {});
        d.sub = null;
      }
    } catch {
      d.supported = false;
      return d;
    }
    d.events = await KabarDB.list().catch(() => []);
    return d;
  }

  let seq = 0;
  async function refresh() {
    const mine = ++seq;
    let d = snapshot();
    // Unsupported, unconfigured and blocked are drawn at once, with no await before the draw.
    if (d.supported && d.configured && d.permission !== 'denied') d = await addStored(d);
    if (mine !== seq) return; // a newer refresh started meanwhile and draws the newer data
    const code = d.sub && JSON.stringify(d.sub.toJSON());
    const key = JSON.stringify([d.supported, d.configured, d.permission, code, d.events.map((e) => e.id)]);
    if (key === lastKey) return;
    lastKey = key;
    const newest = d.events[0];
    const max = newest ? Math.max(...d.events.map((e) => e.id)) : 0;
    fresh = new Set(knownMax === null ? [] : d.events.filter((e) => e.id > knownMax).map((e) => e.id));
    if (fresh.size) live.textContent = `${KabarCopy.statusTitle(newest)}. ${KabarCopy.detail(newest)}`;
    knownMax = Math.max(max, knownMax ?? 0);
    data = d;
    draw();
  }

  // ---- Building blocks --------------------------------------------------------------------
  const h = (tag, attrs, ...kids) => {
    const el = document.createElement(tag);
    for (const [k, v] of Object.entries(attrs ?? {})) {
      if (k.startsWith('on')) el.addEventListener(k.slice(2), v);
      else if (v !== false && v != null) el.setAttribute(k, v === true ? '' : v);
    }
    el.append(...kids.flat().filter((k) => k != null && k !== false));
    return el;
  };

  // Line icons, 24px grid, drawn with currentColor.
  const ICONS = {
    done: '<path d="M20 6 9 17l-5-5"/>',
    shield: '<path d="M12 3 5 6v5c0 4.5 3 8 7 10 4-2 7-5.5 7-10V6z"/>',
    message:
      '<path d="M21 12a8 8 0 0 1-11.6 7.1L4 20l1-4.6A8 8 0 1 1 21 12z"/><path d="M9.6 9.6a2.5 2.5 0 1 1 3.5 2.3c-.6.3-1.1.8-1.1 1.4"/><path d="M12 16.5h.01"/>',
    alert:
      '<path d="M10.3 3.9 2.4 18a2 2 0 0 0 1.7 3h15.8a2 2 0 0 0 1.7-3L13.7 3.9a2 2 0 0 0-3.4 0z"/><path d="M12 9v4"/><path d="M12 17h.01"/>',
    bell: '<path d="M6 8a6 6 0 0 1 12 0c0 7 3 9 3 9H3s3-2 3-9"/><path d="M10.3 21a1.94 1.94 0 0 0 3.4 0"/>',
    bellOff:
      '<path d="M8.7 3A6 6 0 0 1 18 8c0 2.7.4 4.6 1 6"/><path d="M17 17H3s3-2 3-9c0-.7.1-1.3.3-1.9"/><path d="M10.3 21a1.94 1.94 0 0 0 3.4 0"/><path d="m2 2 20 20"/>',
    link: '<path d="M10 13a5 5 0 0 0 7.5.5l3-3a5 5 0 0 0-7-7l-1.7 1.7"/><path d="M14 11a5 5 0 0 0-7.5-.5l-3 3a5 5 0 0 0 7 7l1.7-1.7"/>',
  };

  function icon(name) {
    const svg = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
    const attrs = {
      viewBox: '0 0 24 24',
      fill: 'none',
      stroke: 'currentColor',
      'stroke-width': '1.75',
      'stroke-linecap': 'round',
      'stroke-linejoin': 'round',
      'aria-hidden': 'true',
    };
    for (const [k, v] of Object.entries(attrs)) svg.setAttribute(k, v);
    svg.innerHTML = ICONS[name];
    return svg;
  }

  const badge = (name, tone) => h('div', { class: `badge t-${tone}` }, icon(name));

  // Icon and colour per event kind. Colour is never the only signal: the label always shows too.
  const LOOK = {
    done: ['done', 'done'],
    'wait:permission': ['shield', 'wait'],
    'wait:question': ['message', 'wait'],
    error: ['alert', 'error'],
    test: ['bell', 'test'],
  };

  const button = (id, kind, text, onclick, attrs) =>
    h('button', { id, type: 'button', class: `btn ${kind}`, onclick, ...attrs }, text);

  function codeBlock(code) {
    const pre = h('pre', { id: 'pair-code', class: 'code', tabindex: '0', role: 'region', 'aria-label': T.codeLabel }, code);
    const msg = h('p', { class: 'copy-msg', role: 'status' });
    const copy = async () => {
      try {
        await navigator.clipboard.writeText(code);
        msg.textContent = T.copied;
      } catch {
        msg.textContent = T.copyFailed;
        getSelection().selectAllChildren(pre);
      }
    };
    return h('div', null, pre, button('copy', 'primary', T.copy, copy), msg);
  }

  // ---- Views ------------------------------------------------------------------------------
  const intro = (iconName, tone, ...kids) => h('div', { class: 'intro' }, badge(iconName, tone), ...kids);
  const title = (text) => h('h2', { id: 'view-title', tabindex: '-1' }, text);

  const VIEWS = {
    unsupported: () => [intro('alert', 'wait', h('p', { class: 'lead' }, T.unsupported))],
    unconfigured: () => [intro('alert', 'wait', h('p', { class: 'lead' }, T.unconfigured))],
    blocked: () => [intro('bellOff', 'error', title(T.blockedTitle), h('p', { class: 'lead' }, T.blockedText))],

    inactive: () => [
      intro(
        'bell',
        'test',
        title(T.inactiveTitle),
        h('p', { class: 'lead' }, T.inactiveText),
        failed && h('p', { class: 'alert', role: 'alert' }, T.enableFailed),
        button('enable', 'primary', busy ? T.enabling : failed ? T.retry : T.enable, enable, { disabled: busy, 'aria-busy': busy }),
        h('p', { class: 'note' }, T.enableNote),
      ),
    ],

    pairing: (d, code) => [
      h(
        'section',
        { class: 'pair' },
        badge('link', 'test'),
        title(T.pairTitle),
        h('ol', { class: 'steps' }, T.steps.map((s) => h('li', null, s))),
        codeBlock(code),
        h('p', { class: 'waiting' }, T.waiting),
      ),
    ],

    main: (d, code) => {
      const newest = d.events[0];
      const [iconName, tone] = LOOK[KabarCopy.kindKey(newest)];
      const stored = store.get();
      return [
        stored && stored !== code && !panelOpen && h(
          'div',
          { class: 'banner' },
          h('p', null, T.changedCode),
          button('show-new-code', 'ghost', T.showNewCode, () => {
            panelOpen = true;
            focusId = 'toggle-code';
            draw();
          }),
        ),
        h(
          'section',
          { id: 'status-card', class: `card hero t-${tone}`, 'aria-labelledby': 'status-title' },
          badge(iconName, tone),
          h('h2', { id: 'status-title' }, KabarCopy.statusTitle(newest)),
          h('p', { class: 'proj' }, KabarCopy.detail(newest)),
          h('time', { class: 'when', datetime: new Date(newest.at).toISOString(), 'data-at': newest.at }, relativeTime(newest.at)),
        ),
        h('section', { id: 'history-wrap' }, h('h2', null, T.history), historyList(d.events)),
        h(
          'div',
          { class: 'actions' },
          button('toggle-code', 'ghost', T.showCode, () => {
            panelOpen = !panelOpen;
            draw();
          }, { 'aria-expanded': String(panelOpen), 'aria-controls': panelOpen ? 'code-panel' : null }),
          panelOpen && h('div', { id: 'code-panel', class: 'panel' }, codeBlock(code), h('p', { class: 'note' }, T.panelNote)),
          confirming
            ? h(
                'div',
                { class: 'confirm', role: 'group', 'aria-labelledby': 'confirm-ask' },
                h('p', { id: 'confirm-ask' }, T.clearAsk),
                h(
                  'div',
                  { class: 'row' },
                  button('confirm-clear', 'danger', T.confirmClear, clearHistory),
                  button('cancel-clear', 'ghost', T.cancel, () => {
                    confirming = false;
                    focusId = 'clear';
                    draw();
                  }),
                ),
              )
            : button('clear', 'ghost', T.clear, () => {
                confirming = true;
                focusId = 'cancel-clear';
                draw();
              }),
          installEvent && !matchMedia('(display-mode: standalone)').matches && button('install', 'ghost', T.install, install),
        ),
      ];
    },
  };

  function historyList(events) {
    const root = h('div', { id: 'history' });
    let section;
    let heading;
    for (const e of events) {
      const label = dayLabel(e.at);
      if (label !== heading) {
        heading = label;
        section = h('section', { class: 'day' }, h('h3', { 'data-at': e.at }, label), h('ol'));
        root.append(section);
      }
      const [iconName, tone] = LOOK[KabarCopy.kindKey(e)];
      section.lastChild.append(
        h(
          'li',
          { class: `event${fresh.has(e.id) ? ' fresh' : ''}` },
          h('span', { class: `mark t-${tone}` }, icon(iconName)),
          h('div', null, h('strong', null, KabarCopy.rowLabel(e)), h('span', { class: 'proj' }, KabarCopy.detail(e))),
          h('time', { datetime: new Date(e.at).toISOString() }, clock.format(e.at)),
        ),
      );
    }
    return root;
  }

  function draw() {
    if (!data) return;
    const d = data;
    const code = d.sub && pairingText(JSON.stringify(d.sub.toJSON()));
    const state = computeState({
      supported: d.supported,
      configured: d.configured,
      permission: d.permission,
      hasSubscription: !!d.sub,
      eventCount: d.events.length,
    });
    const refocus = focusId ?? document.activeElement?.id;
    focusId = null;
    view.replaceChildren(...VIEWS[state](d, code).filter(Boolean));
    if (state === 'pairing' || (state === 'main' && panelOpen)) store.set(code);
    if (refocus) document.getElementById(refocus)?.focus({ preventScroll: true });
  }

  // ---- Actions ----------------------------------------------------------------------------
  const keyBytes = (b64url) => {
    const padded = b64url.replace(/-/g, '+').replace(/_/g, '/').padEnd(Math.ceil(b64url.length / 4) * 4, '=');
    return Uint8Array.from(atob(padded), (c) => c.charCodeAt(0));
  };

  async function subscribe(reg) {
    const options = { userVisibleOnly: true, applicationServerKey: keyBytes(KABAR_CONFIG.vapidPublicKey) };
    try {
      return await reg.pushManager.subscribe(options);
    } catch (err) {
      if (err.name !== 'InvalidStateError') throw err;
      // A subscription made with an older key is still around: drop it and try once more.
      await (await reg.pushManager.getSubscription())?.unsubscribe();
      return reg.pushManager.subscribe(options);
    }
  }

  async function enable() {
    busy = true;
    failed = false;
    focusId = 'enable';
    draw();
    try {
      if ((await Notification.requestPermission()) === 'granted') await subscribe(await activeWorker());
    } catch {
      failed = true;
    }
    busy = false;
    lastKey = null;
    focusId = failed ? 'enable' : 'view-title';
    await refresh();
  }

  async function clearHistory() {
    confirming = false;
    await KabarDB.clear().catch(() => {});
    lastKey = null;
    focusId = 'view-title';
    await refresh();
  }

  async function install() {
    const event = installEvent;
    installEvent = null;
    await event.prompt();
    draw();
  }

  // ---- Start ------------------------------------------------------------------------------
  window.addEventListener('beforeinstallprompt', (e) => {
    e.preventDefault();
    installEvent = e;
    draw();
  });
  // Relative times and day headings change with the clock, not with the data.
  function updateTimes() {
    const now = Date.now();
    document.querySelectorAll('time[data-at]').forEach((t) => (t.textContent = relativeTime(+t.dataset.at, now)));
    document.querySelectorAll('.day > h3[data-at]').forEach((el) => (el.textContent = dayLabel(+el.dataset.at, now)));
  }
  document.addEventListener('visibilitychange', () => {
    if (document.hidden) return;
    updateTimes();
    refresh();
  });
  setInterval(() => {
    if (!document.hidden) updateTimes();
  }, 60000);
  navigator.serviceWorker?.addEventListener('message', (e) => {
    if (e.data?.type === 'kabar:event') refresh();
  });

  self.KabarApp = { computeState, relativeTime, pairingText };
  // Registering early lets the worker install while the page is already showing.
  navigator.serviceWorker?.register('sw.js', { scope: './' }).catch(() => {});
  refresh();
})();
