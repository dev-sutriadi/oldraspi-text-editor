# Ruztpi Text Editor (`rpad`)

Editor teks GUI ala Mousepad/SciTE, ditulis dalam Rust. X11 murni (x11rb), render CPU, font dibaca saat
jalan (ab_glyph, glif diurai hanya saat dipakai): area teks memakai DejaVu Sans Mono, sedangkan menu, tab,
bilah status, kotak cari, dan dialog berkas memakai huruf proporsional DejaVu Sans. Tanpa GTK, tanpa GPU, biner statis ±0,8 MB.

Fitur:
- Satu jendela: berkas yang dibuka lagi (mis. klik ganda di pengelola berkas) masuk sebagai tab baru dan jendelanya
  diangkat ke depan; `rpad -n` memaksa jendela baru
- Bilah menu ala SciTE (Berkas, Sunting, Cari, Tampilan, Dokumen, Bahasa, Bantuan), bisa dengan mouse, F10, atau Alt+huruf
- Dialog buka/simpan berkas di dalam jendela: daftar folder dan berkas, naik ke folder induk, klik ganda,
  cari-sambil-ketik, konfirmasi sebelum menimpa; daftar berkas terakhir di menu Berkas
- Buka/simpan (simpan aman lewat berkas sementara + rename, izin berkas dipertahankan), banyak tab
- Buffer gap (gap buffer) + indeks baris: memori ≈ ukuran berkas + 4 byte per baris
- Undo/redo (ketikan dikelompokkan per kata), cari bertahap dengan smart-case, cari berikut/sebelumnya, ganti satu-satu atau semua\n- Navigasi langsung ke baris atau posisi baris:kolom melalui Ctrl+G; bilah status menampilkan jumlah byte dan baris pada seleksi
- Bungkus baris (menu Tampilan), penanda baris (Ctrl+F2, F2, Shift+F2), simpan semua dan tutup semua
- Opsi pencarian: peka huruf besar, kata utuh, ekspresi reguler (pengganti mendukung `$1`, `\n`, `\t`)
- Menu Dokumen: indentasi tab atau spasi, lebar 2/4/8, konversi indentasi, akhir baris LF/CRLF
- Nomor baris, sorot baris aktif, penyorotan sintaks sederhana: C/C++, Rust, Python, Shell, JavaScript/TypeScript/JSON,
  Go, Java/Kotlin, PHP, Lua, SQL, HTML/XML, CSS, berkas konfigurasi (juga deteksi shebang `#!`)
- Pilih/salin/potong/tempel lewat papan klip X11 **CLIPBOARD** (kompatibel xterm, Mousepad, browser) dan **PRIMARY**
  (pilih dengan mouse, tempel dengan klik tengah); transfer besar (INCR) didukung dua arah
- UTF-8 penuh (kursor bergerak per karakter, bukan per byte), berkas CRLF dipertahankan saat disimpan
- Indentasi otomatis, Tab/Shift+Tab untuk indentasi blok, komentari baris (Ctrl+/), huruf besar/kecil,
  sorot dan lompat ke pasangan kurung (Ctrl+E), tampilkan spasi/tab, gulir dengan roda/bilah gulir, zoom font
- Pengaturan tampilan, ukuran font, dan berkas terakhir tersimpan di `~/.config/rpad/rpad.conf`
- Layar 16 bpp (bawaan Pi 1) dan 24/32 bpp; hanya baris layar yang berubah yang dikirim ke server X

## Instalasi (Alpine atau Raspberry Pi OS di Pi 1)

Biner statis ARMv6, tanpa dependensi pustaka. Butuh font DejaVu Sans dan DejaVu Sans Mono.

```sh
# Alpine:          apk add font-dejavu
# Raspberry Pi OS: sudo apt install fonts-dejavu-core
V=v0.8.0   # atau nightly untuk build pengembangan
B=https://github.com/dev-sutriadi/oldraspi-text-editor/releases/download/$V
curl -fLO $B/rpad-armv6-musl\ncurl -fLO $B/SHA256SUMS\ncurl -fLO $B/rpad.desktop
sha256sum -c SHA256SUMS
sudo install -m755 rpad-armv6-musl /usr/local/bin/rpad
sudo install -m644 rpad.desktop /usr/share/applications/rpad.desktop
rpad catatan.txt     # atau: rpad a.c b.h (tiap berkas satu tab)
```

Menu IceWM (`~/.icewm/menu`): `prog "Editor teks (rpad)" accessories-text-editor rpad`

Pengaturan lewat variabel lingkungan: `RPAD_FONT_SIZE` (bawaan 13), `RPAD_TAB` (lebar tab, bawaan 4),
`RPAD_SPACES=1` (Tab menyisipkan spasi), `RPAD_FONT=/jalur/font.ttf`, `RPAD_TIMING=1` (cetak waktu tiap bingkai).

## Pintasan

Daftar lengkap ada di menu **Bantuan → Pintasan keyboard** (F1). Yang utama:

| Tombol | Aksi |
|---|---|
| F10, Alt+B/S/C/T/D/H/N | Buka menu Berkas/Sunting/Cari/Tampilan/Dokumen/Bahasa/Bantuan |
| Ctrl+N / Ctrl+O | Tab baru / dialog buka berkas |
| Ctrl+S / Ctrl+Shift+S | Simpan / dialog simpan sebagai |
| Ctrl+W / Ctrl+Q | Tutup tab / keluar (ditanya bila belum disimpan) |
| Ctrl+Tab, Ctrl+PgDn / Ctrl+Shift+Tab, Ctrl+PgUp, Alt+1..9 | Pindah tab (klik tengah pada tab = tutup) |
| Ctrl+Z / Ctrl+Y, Ctrl+Shift+Z | Undo / redo |
| Ctrl+X / Ctrl+C / Ctrl+V (juga Shift+Del, Ctrl+Ins, Shift+Ins) | Potong / salin / tempel. Tanpa seleksi: seluruh baris |
| Ctrl+F, F3 / Shift+F3 | Cari bertahap, cari berikut / sebelumnya (huruf kecil semua = tidak peka huruf besar) |
| Ctrl+H atau Ctrl+R | Ganti (Enter/y = ganti, n = lewati, a = ganti semua) |
| Alt+P / Alt+K / Alt+R | Opsi cari: peka huruf besar / kata utuh / ekspresi reguler |
| Ctrl+F2 / F2 / Shift+F2 | Pasang atau lepas penanda / penanda berikutnya / sebelumnya |
| Ctrl+G (atau Ctrl+L) / Ctrl+E | Ke baris atau baris:kolom / ke pasangan kurung |
| Ctrl+D / Ctrl+K / Ctrl+/ | Gandakan baris / hapus baris / komentari baris |
| Ctrl+Shift+U / Ctrl+U | Huruf besar / kecil |
| Ctrl+= / Ctrl+- / Ctrl+0 | Perbesar / perkecil / ukuran font bawaan |

Di dialog berkas: panah memilih, Enter atau klik ganda membuka, Backspace (nama kosong) atau Alt+Atas naik ke folder
induk, Tab melengkapi nama, Ctrl+H menampilkan berkas tersembunyi, Esc batal. Menimpa berkas yang sudah ada selalu ditanya dulu.
Dialog ini dari `ruztpi-dialog` (oldraspi-common), sama dengan aplikasi Ruztpi lain.

## Build dari sumber

```sh
rustup target add arm-unknown-linux-musleabihf
sudo apt install gcc-arm-linux-gnueabihf      # Debian/Ubuntu x86_64
sh armv6/build-armv6-musl.sh                  # hasil: target/arm-unknown-linux-musleabihf/release/rpad
cargo test                                    # uji unit (buffer, undo, cari/ganti, sintaks)
```

Rilis dibuat oleh GitHub Actions: setiap push ke `main` memperbarui rilis `nightly`; push tag `v*`
(mis. `git tag v0.1.0 && git push origin v0.1.0`) membuat rilis bernomor. Actions tidak menyimpan artefak.

## Ukuran dan RAM (diukur 20 Desember 2026, BUKAN di Pi asli)

**1. Sama-sama x86_64, native, Xvfb 16 bpp** (perbandingan paling adil yang bisa dilakukan di sini):

| | rpad 0.3.3 | Mousepad 0.6.1 (GTK3, Ubuntu 24.04) |
|---|---|---|
| RSS, berkas kecil (11 baris) | 4,7 MB | 92,7 MB |
| Memori privat (Private_Dirty), berkas kecil | 1,9 MB | 25,2 MB |
| RSS, berkas 4 MB / 102.680 baris | 9,4 MB | 143,2 MB |
| Memori privat, berkas 4 MB | 6,8 MB | 76,6 MB |

Sebagian besar RSS Mousepad adalah pustaka GTK/GLib bersama (±61 MB) yang bisa terbagi dengan aplikasi GTK lain
yang sedang jalan; memori privatnya tetap ±13 kali rpad. Di ARM 32-bit angka keduanya akan lebih kecil.

**2. rpad ARMv6 di `qemu-arm -cpu arm1176`** (puncak RSS proses QEMU; lantai QEMU dengan program kosong 9,1 MB):

| | rpad |
|---|---|
| Biner | ±0,8 MB (765 KB build lokal v0.2; statis, musl, ARMv6) |
| Berkas kecil | 12,1 MB (≈3 MB di atas lantai QEMU); 14,2 MB setelah membuka dialog berkas dan menu |
| Berkas 4 MB, setelah gulir + ketik + ganti 4.400 kata | 16,4 MB (≈7 MB di atas lantai) |

RSS QEMU juga memuat cache terjemahan TCG, jadi angka ini batas atas. Mousepad ARM tidak diukur di emulator
(GTK3 Alpine butuh `bwrap` lewat glycin, gagal di qemu-user kontainer ini). Kecepatan di emulator tidak mewakili Pi asli.

## Keterbatasan

- Belum ada metode input (XIM/IBus): huruf beraksen dari tata letak keyboard (AltGr, keysym Latin-1/Unicode) bisa,
  tetapi kunci mati (dead keys) dan IME CJK belum
- Area editor memakai DejaVu Sans Mono, sedangkan menu memakai DejaVu Sans proporsional; karakter yang tidak ada di DejaVu Sans Mono (mis. CJK) tampil sebagai kotak.
  Karakter lebar ganda dianggap satu kolom
- Regex memakai `regex-lite`: tanpa kelas Unicode (`\p{..}`), dan pengabaian huruf besar hanya untuk ASCII.
  Baris beraksara kanan-ke-kiri tidak dibungkus. Penanda tidak disimpan setelah tab ditutup
- Tanpa lipat kode (folding), tanpa panel output/menjalankan perintah, tanpa cetak
- Berkas bukan UTF-8 dibuka dengan byte rusak diganti U+FFFD (ada peringatan); menyimpannya mengubah byte itu

## Project responsibilities

See [PROJECT-RESPONSIBILITIES.md](PROJECT-RESPONSIBILITIES.md) for this repository's ownership, work boundaries, release requirements, and hand-off rules within the Raspi + Alpine + Rust App ecosystem.
