// Skeleton: registers the service worker and shows the history. Task 6 builds the full page.
const time = new Intl.DateTimeFormat('id-ID', { hour: '2-digit', minute: '2-digit' });

async function render() {
  const events = await KabarDB.list();
  const list = document.createElement('ol');
  for (const e of events) {
    const row = document.createElement('li');
    row.className = 'event';
    const label = document.createElement('strong');
    label.textContent = KabarCopy.rowLabel(e);
    const detail = document.createElement('span');
    detail.textContent = KabarCopy.detail(e);
    const when = document.createElement('time');
    when.dateTime = new Date(e.at).toISOString();
    when.textContent = time.format(e.at);
    row.append(label, detail, when);
    list.append(row);
  }
  document.getElementById('history').replaceChildren(list);
}

if ('serviceWorker' in navigator) {
  navigator.serviceWorker.register('sw.js', { scope: './' });
  navigator.serviceWorker.addEventListener('message', (e) => {
    if (e.data?.type === 'kabar:event') render();
  });
}
render();
