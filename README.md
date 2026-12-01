# Kabar

Kabar membunyikan HP Android Anda saat Claude Code berhenti: selesai bekerja, menunggu izin, atau menunggu jawaban. Notifikasinya berisi keadaan dan nama proyek, misalnya "Claude selesai" dan "Portfolio". Notifikasi dikirim langsung dari laptop tanpa server sendiri. Pesan diantar oleh layanan push Google, yang tidak bisa membaca isinya. Laptop juga berbunyi pada saat yang sama, jadi Anda tetap tahu walaupun sedang main game.

Kode ada di https://github.com/Daendells/Notif dan halaman HP-nya di https://daendells.github.io/Notif/. Bahasa Indonesia ada di bawah ini, [English version below](#english).

## Cara kerja

```
Claude Code --hook--> kabar.exe --Web Push terenkripsi--> Google (FCM) --> Chrome di HP
```

1. Claude Code menjalankan `kabar.exe` lewat hook setiap kali agent berhenti. Programnya jalan sebentar lalu keluar. Tidak ada program yang berjalan terus di laptop.

   Untuk "selesai", Kabar menunggu sekitar 8 detik lalu membaca transkrip sesi. Kadang Claude langsung lanjut, misalnya karena ada pesan Anda yang mengantre atau tugas latar yang baru selesai. Dalam kasus itu notifikasinya dibatalkan, dan Anda baru diberi tahu saat Claude benar-benar berhenti. Selama tugas latar seperti build masih berjalan, Kabar menunggu sampai Claude lanjut, paling lama 10 menit. "Menunggu izin", "menunggu jawaban", dan "terhenti" dikirim langsung.
2. `kabar.exe` mengenkripsi pesan dan mengirimnya ke alamat push milik Chrome di setiap perangkat yang dipasangkan, misalnya HP dan laptop. Cara ini disebut Web Push, standar browser untuk mengirim notifikasi tanpa server milik pengirim. Kunci pengirimnya memakai VAPID, yaitu tanda tangan yang membuktikan pesan datang dari laptop Anda.
3. Chrome di perangkat itu bangun, lalu service worker di halaman Kabar menampilkan notifikasi dan menyimpan riwayatnya. Chrome tidak perlu terbuka terus. Di laptop, notifikasinya tampil tanpa bunyi Windows, karena `kabar.exe` sudah memutar bunyi sendiri.
4. Bersamaan dengan itu, `kabar.exe` memutar bunyi pendek di laptop. Ada dua bunyi: dua nada naik saat Claude selesai, dan empat nada bergantian saat Claude butuh Anda (minta izin, mengajukan pertanyaan, atau terhenti). Bunyi diputar langsung lewat Windows, bukan sebagai popup notifikasi. Dengan begitu bunyinya tetap terdengar saat Windows menyembunyikan popup ketika Anda main game.

Google mengantarkan pesan dan tahu kapan ada pesan masuk serta ukurannya. Google tidak bisa membaca isinya, karena pesan terenkripsi dari laptop sampai ke HP. Kabar tidak punya server sendiri. Selain Google dan GitHub Pages, tidak ada pihak lain yang terlibat. GitHub Pages hanya menyajikan halaman, dan halaman itu tidak memuat font, CDN, atau analitik.

## Pemasangan

Yang dibutuhkan: Windows, Rust, Chrome di HP Android, dan akun GitHub.

1. Bangun programnya:

   ```
   cargo build --release
   ```

2. Buat folder `C:\Users\<nama>\.kabar\`, salin `kabar.exe` ke sana, lalu buat kunci laptop. Di Git Bash:

   ```
   mkdir -p ~/.kabar
   cp target/release/kabar.exe ~/.kabar/
   ~/.kabar/kabar.exe init
   ```

   Perintah ini mencetak kunci publik. Kunci rahasianya tersimpan di `.kabar\vapid.key` dan tidak boleh masuk repo.

3. Tulis kunci publik itu di `docs/config.js`:

   ```js
   self.KABAR_CONFIG = { vapidPublicKey: '<kunci publik dari kabar init>' };
   ```

4. Buat repo publik di GitHub (GitHub Pages gratis butuh repo publik), lalu commit kunci di `docs/config.js` dan push kode ini ke branch `main` repo itu. Kalau Anda mendapatkan kode ini dengan `git clone`, repo sudah punya `origin`, jadi lewati `git remote add`.

   ```
   git add docs/config.js
   git commit -m "feat: set the VAPID public key"
   git remote add origin https://github.com/<akun-github>/<nama-repo>.git
   git push -u origin main
   ```

5. Di repo GitHub, buka Settings, Pages, lalu pilih "Deploy from a branch" dengan branch `main` dan folder `/docs`.
6. Di HP, buka halaman Pages di Chrome, ketuk **Aktifkan notifikasi**, lalu pilih Izinkan. Halaman akan menampilkan kode pasangan.
7. Ketuk **Salin kode**, lalu kirim kode itu ke Claude Code lewat aplikasi Claude. Claude menjalankan perintah di dalamnya dan HP Anda menerima notifikasi tes. Kalau notifikasi tes tidak datang, jalankan `kabar test` untuk melihat pesan kesalahannya.

   Untuk laptop, ulangi langkah 6 dan 7 di Chrome laptop. Setiap perangkat punya kode sendiri, dan semuanya menerima notifikasi yang sama. Di laptop, tombolnya bertuliskan **Pasang sebagai aplikasi**, sehingga Kabar muncul di menu Start dan taskbar.
8. Pasang hook di `~/.claude/settings.json`. Gabungkan ke isi yang sudah ada, jangan menimpanya. Bentuk exec ini tidak memakai shell, jadi path harus ditulis lengkap:

   ```json
   {
     "hooks": {
       "Stop": [
         { "hooks": [{ "type": "command", "command": "C:\\Users\\<nama>\\.kabar\\kabar.exe", "args": ["hook"], "async": true }] }
       ],
       "StopFailure": [
         { "hooks": [{ "type": "command", "command": "C:\\Users\\<nama>\\.kabar\\kabar.exe", "args": ["hook"], "async": true }] }
       ],
       "Notification": [
         {
           "matcher": "permission_prompt|elicitation_dialog|elicitation_url_dialog|agent_needs_input",
           "hooks": [{ "type": "command", "command": "C:\\Users\\<nama>\\.kabar\\kabar.exe", "args": ["hook"], "async": true }]
         }
       ],
       "PreToolUse": [
         {
           "matcher": "AskUserQuestion",
           "hooks": [{ "type": "command", "command": "C:\\Users\\<nama>\\.kabar\\kabar.exe", "args": ["hook"], "async": true }]
         }
       ]
     }
   }
   ```

Setelah itu, HP Anda berbunyi saat Claude selesai, butuh izin, mengajukan pertanyaan, atau berhenti karena ada masalah. Halaman Kabar di HP menampilkan riwayat notifikasi terakhir, dan bisa dipasang ke layar utama lewat tombol **Pasang di layar utama**.

## Perintah

| Perintah | Fungsi |
|---|---|
| `kabar init` | Membuat kunci laptop dan mencetak kunci publiknya. |
| `kabar pair [kode]` | Memasang kode dari HP (lewat argumen atau stdin), lalu mengirim tes. |
| `kabar test` | Mengirim notifikasi tes ke HP. |
| `kabar sound on` / `kabar sound off` | Menyalakan atau mematikan bunyi di laptop. Bawaannya menyala. |
| `kabar sound test` | Memutar kedua bunyi: selesai, lalu butuh Anda. |
| `kabar off` / `kabar on` | Mematikan atau menyalakan semua kabar sekaligus: notifikasi HP, notifikasi laptop, dan bunyi laptop. Perangkat tetap terpasang. |
| `kabar hook` | Dipakai hook Claude Code. Membaca JSON dari stdin, tidak pernah menulis ke stdout, dan selalu keluar dengan kode 0. |

Data ada di `%USERPROFILE%\.kabar` (atau di folder `KABAR_HOME` kalau variabel itu diatur): `vapid.key`, `subscription.json` (daftar perangkat yang dipasangkan), `kabar.log`, `sound-off` kalau bunyi dimatikan, dan `off` kalau Kabar dimatikan. Satu baris di `kabar.log` mencatat satu kejadian dan hasil pengiriman ke tiap perangkat. Perangkat yang dijawab "tidak berlaku" oleh layanan push dihapus otomatis dari daftar.

## Pengembangan

```
cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test
cd e2e && npm ci && node --test
```

Uji halaman memakai Chrome yang sudah terpasang (`C:/Program Files/Google/Chrome/Application/chrome.exe`, atau isi `CHROME_PATH`). Push disimulasikan, jadi tidak ada pesan yang dikirim ke layanan push.

Untuk mengecek rantai aslinya, bangun versi release lalu jalankan:

```
node e2e/real-push.mjs
```

Skrip ini membuka jendela Chrome sementara, berlangganan ke layanan push Google, lalu mengirim notifikasi tes dan notifikasi hook lewat `kabar.exe`. Hasilnya `PASS` atau `FAIL: <alasan>`. Ikon dibuat ulang dengan `python tools/make_icons.py` (butuh Pillow), dan kedua bunyi dengan `python tools/make_sounds.py`. Uji Rust mengisi `KABAR_NO_AUDIO=1`, jadi laptop tidak berbunyi saat uji berjalan.

## Batasan

- Diuji dengan Chrome di Android. iPhone dan browser lain belum diuji.
- Notifikasi di laptop hanya datang selama Chrome boleh berjalan di latar (pengaturan Chrome "Lanjutkan menjalankan aplikasi latar belakang saat Google Chrome ditutup", bawaannya menyala). Saat Anda main game, Windows menahan popup-nya di pusat notifikasi. Bunyi laptop tetap terdengar.
- Jangan paksa berhenti (force stop) Chrome dari pengaturan Android, karena Android lalu tidak mengantarkan notifikasi sampai Chrome dibuka lagi.
- Sebagian merek HP punya penghemat baterai yang agresif dan menunda notifikasi. Kalau notifikasi telat, longgarkan pembatasan baterai untuk Chrome.
- Kalau tugas latar berjalan lebih dari 10 menit tanpa Claude lanjut (misalnya server dev), Kabar menganggap Claude sudah selesai dan memberi tahu Anda.
- Bunyi laptop mengikuti volume Windows. Sebagian kecil game memakai perangkat audio secara eksklusif, dan selama game itu berjalan bunyi Kabar tidak terdengar.

## English

Kabar rings your Android phone when Claude Code stops: it finished, it needs a permission, or it has a question. The notification shows the state and the project name. The laptop plays a short chime at the same time (one for "finished", another for "needs you"), played directly through Windows so it is heard even while Windows hides popups during a game. `kabar sound off` and `kabar sound on` toggle it.

It works through Web Push. A hook runs `kabar.exe` on the laptop, which encrypts a small message and sends it to the push address of Chrome on your phone. Google's push service (FCM) delivers it and sees when a message arrives and how big it is, but cannot read it because the content is encrypted end to end. There is no server of our own, and apart from Google and GitHub Pages no other party is involved. A static page on GitHub Pages installs the service worker and shows the history.

Setup: `cargo build --release`, copy `kabar.exe` to `~/.kabar`, run `kabar init`, put the public key in `docs/config.js`, serve `docs/` from GitHub Pages, open the page on the phone and tap "Aktifkan notifikasi", send the pairing code to Claude Code (or run `kabar pair`), then add the hooks shown above to `~/.claude/settings.json`. Pair the laptop's Chrome the same way to get the same notifications there (shown without the Windows sound, since the chime already plays). The Indonesian section has the exact steps.

Tested with Chrome on Android only. Do not force-stop Chrome, and some phones with aggressive battery savers delay notifications.
