// Every phone-side Indonesian string lives here (classic script, window and worker).
(() => {
  const TITLES = {
    done: 'Claude selesai',
    'wait:permission': 'Claude menunggu izin',
    'wait:question': 'Claude menunggu jawaban',
    error: 'Claude terhenti',
    test: 'Tes Kabar',
  };

  const LABELS = {
    done: 'Selesai',
    'wait:permission': 'Menunggu izin',
    'wait:question': 'Menunggu jawaban',
    error: 'Terhenti',
    test: 'Tes',
  };

  const REASONS = {
    rate_limit: 'batas pemakaian tercapai',
    server_error: 'server Claude sedang bermasalah',
    authentication_failed: 'perlu login ulang',
    oauth_org_not_allowed: 'perlu login ulang',
    billing_error: 'ada masalah pada akun',
    account_on_hold: 'ada masalah pada akun',
    max_output_tokens: 'jawaban Claude terpotong',
  };

  const key = (e) => (e.kind === 'wait' ? (e.reason === 'question' ? 'wait:question' : 'wait:permission') : e.kind);
  const projectName = (p) => p || 'Claude Code';
  const reasonText = (code) => REASONS[code] ?? 'ada kendala, cek di laptop';
  const detail = (e) =>
    e.kind === 'error' ? `${projectName(e.project)} · ${reasonText(e.reason)}` : projectName(e.project);

  self.KabarCopy = {
    projectName,
    reasonText,
    detail,
    statusTitle: (e) => (e.kind === 'test' ? 'Tes berhasil' : TITLES[key(e)]),
    rowLabel: (e) => LABELS[key(e)],
    // `payload` is a valid event, or null when the push could not be read.
    notification: (payload) =>
      payload
        ? { title: TITLES[key(payload)], body: payload.kind === 'test' ? 'Notifikasi dari laptop sudah sampai.' : detail(payload) }
        : { title: 'Kabar dari Claude Code', body: 'Buka Kabar untuk melihat detailnya.' },
  };
})();
