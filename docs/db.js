// IndexedDB history shared by the page and the service worker (classic script).
(() => {
  const KEEP = 100;

  const open = () =>
    new Promise((resolve, reject) => {
      const req = indexedDB.open('kabar', 1);
      req.onupgradeneeded = () => req.result.createObjectStore('events', { keyPath: 'id', autoIncrement: true });
      req.onsuccess = () => resolve(req.result);
      req.onerror = () => reject(req.error);
    });

  const done = (tx) =>
    new Promise((resolve, reject) => {
      tx.oncomplete = () => resolve();
      tx.onerror = tx.onabort = () => reject(tx.error);
    });

  const request = (req) =>
    new Promise((resolve, reject) => {
      req.onsuccess = () => resolve(req.result);
      req.onerror = () => reject(req.error);
    });

  const newestFirst = (a, b) => b.at - a.at || b.id - a.id;

  async function withStore(fn) {
    const db = await open();
    try {
      const tx = db.transaction('events', 'readwrite');
      const result = fn(tx.objectStore('events'));
      await done(tx);
      return await result;
    } finally {
      db.close();
    }
  }

  self.KabarDB = {
    add: ({ kind, reason, project, at }) =>
      withStore(async (store) => {
        store.add({ kind, reason, project, at });
        const all = await request(store.getAll());
        all
          .sort(newestFirst)
          .slice(KEEP)
          .forEach((e) => store.delete(e.id));
      }),
    list: () => withStore((store) => request(store.getAll()).then((all) => all.sort(newestFirst))),
    clear: () => withStore((store) => void store.clear()),
  };
})();
