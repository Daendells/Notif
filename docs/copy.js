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

  // The same page runs on a phone and on the Windows laptop where kabar.exe plays its own chime.
  // The operating system decides, not the user agent: a phone in Chrome's "desktop site" mode
  // reports a desktop user agent but never Windows, so it keeps its sound.
  const nav = self.navigator;
  const onLaptop = /^win/i.test((nav.userAgentData && nav.userAgentData.platform) || nav.platform || '');
  const device = onLaptop ? 'laptop' : 'HP';

  // Strings of the status page (app.js).
  const page = {
    unsupported: 'Browser ini belum bisa menerima notifikasi Kabar. Buka halaman ini di Chrome.',
    unconfigured: 'Kabar belum disiapkan di laptop.',
    inactiveTitle: 'Tahu saat Claude selesai',
    inactiveText: !onLaptop
      ? 'HP Anda akan berbunyi saat Claude selesai bekerja, menunggu izin, atau butuh jawaban Anda.'
      : 'Laptop Anda akan menampilkan notifikasi saat Claude selesai bekerja, menunggu izin, atau butuh jawaban Anda.',
    enable: 'Aktifkan notifikasi',
    enabling: 'Mengaktifkan…',
    enableNote: 'Chrome akan meminta izin. Pilih Izinkan.',
    enableFailed: 'Notifikasi belum bisa diaktifkan. Periksa koneksi internet, lalu coba lagi.',
    retry: 'Coba lagi',
    blockedTitle: 'Notifikasi diblokir',
    blockedText:
      'Chrome sedang memblokir notifikasi dari Kabar. Izinkan notifikasi lewat pengaturan situs di Chrome, lalu buka Kabar lagi.',
    pairTitle: 'Satu langkah lagi',
    steps: [
      'Salin kode pasangan di bawah.',
      'Kirim kode itu ke Claude Code lewat aplikasi Claude.',
      `Claude akan menjalankan perintah di dalamnya dan mengirim notifikasi tes ke ${device} ini.`,
    ],
    codeLabel: 'Kode pasangan',
    pairIntro: 'Pasang kode Kabar ini dengan menjalankan perintah berikut di laptop:',
    copy: 'Salin kode',
    copied: 'Kode sudah disalin.',
    copyFailed: 'Tekan lama kode di atas untuk menyalin.',
    waiting: 'Menunggu notifikasi tes dari laptop',
    history: 'Riwayat',
    today: 'Hari ini',
    yesterday: 'Kemarin',
    justNow: 'baru saja',
    minutesAgo: (n) => `${n} menit lalu`,
    hoursAgo: (n) => `${n} jam lalu`,
    yesterdayAt: (clock) => `kemarin, ${clock}`,
    dateAt: (date, clock) => `${date}, ${clock}`,
    showCode: 'Tampilkan kode pasangan',
    panelNote: 'Kirim kode ini ke Claude Code kalau notifikasi berhenti datang.',
    clear: 'Hapus riwayat',
    clearAsk: `Hapus semua riwayat di ${device} ini?`,
    confirmClear: 'Hapus',
    cancel: 'Batal',
    install: onLaptop ? 'Pasang sebagai aplikasi' : 'Pasang di layar utama',
    changedCode: `Kode di ${device} ini berubah. Kirim kode baru ke Claude Code supaya notifikasi tetap sampai.`,
    showNewCode: 'Tampilkan kode',
  };

  self.KabarCopy = {
    page,
    onLaptop,
    kindKey: key,
    projectName,
    reasonText,
    detail,
    statusTitle: (e) => (e.kind === 'test' ? 'Tes berhasil' : TITLES[key(e)]),
    rowLabel: (e) => LABELS[key(e)],
    // `payload` is a valid event, or null when the push could not be read.
    notification: (payload) =>
      payload
        ? { title: TITLES[key(payload)], body: payload.kind === 'test' ? `Notifikasi tes sampai di ${device} ini.` : detail(payload) }
        : { title: 'Kabar dari Claude Code', body: 'Buka Kabar untuk melihat detailnya.' },
  };
})();
