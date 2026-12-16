# Pongo Control Center 0.1.0

Aplikasi Linux x86_64 independen untuk Axioo Pongo 725. GUI, CLI, pemantauan dan logika kontrol ditulis dalam Rust. Aplikasi menggunakan driver Linux yang tersedia. Tidak ada DLL, driver Windows atau program pemasangan Axioo di dalam paket.

**Status percobaan.** Dibangun dan dirender di Ubuntu WSL2. Pengujian otomatis memakai perangkat simulasi. Belum ada uji fisik pada Arch, verifikasi bahwa firmware menerima mode Clevo, atau pengukuran RPM di unit asli. Jangan langsung menggunakan mode kipas manual. Baca bagian pengujian di bawah.

## Mulai di Arch Linux

Buka terminal di folder berisi paket lokal. Paket belum ditandatangani dan membutuhkan glibc 2.43 atau lebih baru. Jika tersedia, jalankan `sha256sum -c SHA256SUMS` dari folder dengan paket dan arsip sumber untuk memeriksa keutuhan file. Jika membangun sendiri, gunakan langkah kompilasi di bawah.

```bash
sudo pacman -U ./pongo-cc-0.1.0-1-x86_64.pkg.tar.zst
pongo-cc --demo
```

Tutup demo. Jalankan ini dari sesi desktop biasa dengan agen autentikasi Polkit aktif.

```bash
pongo-cc probe | tee pongo-probe.json
pongo-cc
```

Aplikasi juga muncul sebagai Pongo Control Center di menu desktop. GUI berjalan tanpa sudo. Menu Sistem dapat menyalin laporan JSON. Tinjau sebelum berbagi. Isinya meliputi model, BIOS, kernel, sensor, pilihan profil, LED dan baterai. Aplikasi tidak mengumpulkan nomor seri atau mengirim data.

Untuk menjalankan demo dan membaca sensor tanpa instalasi, ekstrak paket ke direktori kosong dengan `bsdtar -xf /lokasi/pongo-cc-0.1.0-1-x86_64.pkg.tar.zst` lalu gunakan `./usr/bin/pongo-cc --demo` atau `./usr/bin/pongo-cc probe`. Helper Polkit hanya dipanggil dari instalasi di /usr/bin. Pada WSL, perangkat Clevo fisik umumnya tidak terlihat.

## Urutan uji di Pongo 725

1. Boot langsung ke Linux. Pastikan keluaran `pongo-cc probe` menunjukkan Axioo, Pongo 725 dan BIOS yang benar. Kolom null atau tanda pisah berarti tidak ada pembacaan. Tidak ada data contoh di mode normal.
2. Periksa `modules`, `chips`, `lights`, `battery`, `choices`, dan `io`. Hasil tergantung model, versi kernel dan driver. Aplikasi tidak memasang modul kernel, mengganti bootloader, mengaktifkan debugfs, atau mengubah izin perangkat.
3. Jika perlu RGB atau kontrol khusus Clevo, pertimbangkan [clevo-drivers-dkms-git di AUR](https://aur.archlinux.org/packages/clevo-drivers-dkms-git). Ini modifikasi komunitas, bukan driver resmi Axioo. Tinjau sumber dan persyaratan header kernel serta penandatanganan modul sebelum memasang. Hindari memasang driver TUXEDO yang berkonflik. Nilai `io: false` berarti /dev/tuxedo_io tidak ditemukan. Jangan memaksa driver yang menolak perangkat.
4. Coba satu perubahan yang mudah dikembalikan, misalnya lampu keyboard. Periksa respons fisik dan kembalikan nilai awal. Perubahan sysfs membaca ulang nilai driver dan mencoba memulihkan nilai semula jika terjadi kegagalan. Ini tidak membuktikan bahwa perangkat fisik merespons.
5. Untuk Clevo, gunakan **Kipas → Baca sensor** atau `pongo-cc fan watch 60` terlebih dahulu. Perintah ini hanya membaca. Pastikan kedua suhu masuk akal dan pantau kipas fisik. RPM dari EC bersifat estimasi dan hanya tersedia jika antarmuka baca ec_sys sudah dapat diakses. Tanpa itu, lihat PWM dan sensor hwmon bila ada. PWM 50% bukan jaminan kipas berputar.
6. Jangan gunakan kontrol manual jika hasil tidak konsisten, satu sensor tidak valid atau ada pengelola kipas lain seperti tccd. Tetap gunakan kontrol otomatis sampai driver dan kedua kipas dikonfirmasi. Bila menguji sesudah validasi, gunakan sesi singkat sambil memantau suhu di kondisi idle, tanpa beban berat, suspend atau tutup layar. Hentikan lewat **Akhiri sesi** atau Ctrl+C pada CLI. Periksa bahwa kipas kembali ke perilaku otomatis.

### Batas kontrol kipas

Fungsi khusus Clevo memeriksa DMI, BIOS **1.07.01TAX**, keberadaan /dev/tuxedo_io dan identitas driver Clevo. Tidak ada akses port mentah atau penulisan ke register EC. Kedua kipas menerima target yang sama berdasarkan nilai tertinggi dari dua sensor. Batas aplikasi 50–100%, minimal 75% mulai 68 °C, 90% mulai 75 °C dan 100% mulai 82 °C. Ini kebijakan percobaan aplikasi, bukan kalibrasi pabrik.

Sesi berlangsung 5–600 detik. Hilangnya sensor, penyimpangan respons berulang, putusnya pipa proses, atau penghentian normal mengakhiri sesi dan meminta Auto setelah upaya kontrol. Driver dapat mengabaikan permintaan. SIGKILL pada helper, hang kernel, suspend dan kerusakan driver bisa menghalangi pemulihan. Jangan tinggalkan sesi manual tanpa pengawasan. Jika kipas tidak merespons, hentikan beban, akhiri sesi, lalu gunakan `pongo-cc fan auto`. Jika kondisi tidak pulih, matikan laptop. Tidak ada layanan yang memulai mode manual saat boot.

## Fungsi

| Bagian | Implementasi dan ketergantungan |
| --- | --- |
| Ringkasan | CPU coretemp, GPU hwmon, kecepatan kipas bila driver hwmon Clevo/TUXEDO menyediakan fanN_input, riwayat suhu sekitar dua menit. |
| Kipas | Pembacaan Clevo sesaat atau berkala, Auto, target manual, kurva 4 titik dengan batas suhu. Sesi dipantau proses Rust selama aplikasi aktif. |
| Daya | powerprofilesctl jika tersedia atau platform_profile ACPI. Profil Clevo quiet, power_saving, performance dan entertainment tersedia terpisah. Driver tidak mengonfirmasi mode Clevo yang aktif. |
| Baterai | Kapasitas, perkiraan kesehatan relatif terhadap kapasitas desain, ambang mulai/akhir jika diekspos di power_supply. Mode Custom/Standard untuk FlexiCharger dengan daftar ambang. |
| Layar dan RGB | Backlight internal pertama, per zona LED kbd_backlight, urutan multi_index dan max_brightness sesuai kernel. Beberapa perangkat berbagi kecerahan antarzona. |
| Pintasan | Makro sementara lewat keyd bind jika layanan keyd aktif dan pengguna memiliki izin. Salin aturan untuk konfigurasi keyd. Tidak ada perekaman ketikan. Tombol Fn bergantung pada driver dan pemetaan desktop. |
| GPU | Opsi nvidia-smi pada Sistem dapat membangunkan GPU. CLI gpu menjalankan aplikasi dengan variabel NVIDIA PRIME. Ini tidak mengubah MUX. |
| Desktop | Ikon tray StatusNotifier bila desktop mendukung, autostart XDG opsional, tutup jendela untuk keluar. |

Tidak mencakup overclock CPU/GPU, perubahan voltase, sakelar MUX fisik, OSD Fn vendor, seluruh editor atau perekam Flexikey, efek animasi RGB vendor maupun driver kernel baru. Paket Windows berisi komponen untuk beberapa konfigurasi laptop. Keberadaan modul tersebut tidak memastikan dukungan di unit ini.

## CLI

Lihat `pongo-cc --help`. Contoh berikut bergantung pada hasil probe. Perintah perubahan akan meminta izin sesuai kebutuhan. Jangan jalankan seluruh daftar sekaligus.

```bash
pongo-cc probe --nvidia
pongo-cc fan probe
pongo-cc fan watch 60
pongo-cc light rgb:kbd_backlight 70 58E1BD
pongo-cc screen 60
pongo-cc profile balanced
pongo-cc charge 60 80
pongo-cc charge standard
pongo-cc gpu glxinfo -B
pongo-cc macro f9 'C-c 100ms C-v'
```

Gunakan nama zona yang persis sama dengan hasil probe. Jika baterai hanya menyediakan batas akhir, gunakan `pongo-cc charge 80`. Pintasan desktop bisa diisi dengan perintah CLI. Pengaktifan makro mengganti fungsi tombol sampai keyd dimuat ulang. Jangan memberi akses global ke socket keyd.

## Kompilasi dari kode sumber

Ekstrak arsip sumber, buka direktori pongo-cc. Rust stabil modern, Cargo, base-devel, pustaka grafis X11/Wayland dan akses registry crates.io dibutuhkan. Build lokal diuji dengan Rust 1.100.1. Perintah makepkg dijalankan dari subdirektori arch agar direktori sumber Rust tetap terpisah dari area kerja makepkg.

```bash
cd arch
makepkg -si
```

Untuk pengembangan dari akar proyek tanpa instalasi paket:

```bash
cargo fmt --check
cargo clippy --release --locked --all-targets -- -D warnings
cargo test --release --locked
cargo run --release --locked -- --demo
```

Matikan autostart dan akhiri sesi kipas sebelum menghapus aplikasi dengan `sudo pacman -R pongo-cc`. Hapus konfigurasi autostart sendiri hanya jika pernah diaktifkan dan belum dinonaktifkan. Penghapusan paket tidak mengatur ulang ambang pengisian yang disimpan firmware.

## Referensi teknis

- [Clevo driver komunitas](https://github.com/nick42d/clevo-drivers) dan [driver TUXEDO](https://gitlab.com/tuxedocomputers/development/packages/tuxedo-drivers) pada revisi 07a681f. ABI ioctl, LED, FlexiCharger dan Fn.
- [TUXEDO Control Center](https://github.com/tuxedocomputers/tuxedo-control-center/blob/84cdf56/src/native-lib/tuxedo_io_lib/tuxedo_io_api.hh) untuk format FANINFO, Auto dan profil.
- [Pongo Control Center](https://github.com/Permana721/Pongo-Control-Center) untuk referensi LED Pongo 725 dan [dual fan Linux](https://github.com/hajilok/clevo-axioo-dual-fan-linux) untuk estimasi RPM pasif. Kode kontrol port mentah proyek tersebut tidak dipakai.
- [keyd](https://github.com/rvaiya/keyd/blob/master/docs/keyd.scdoc) untuk sintaks makro dan izin.

Lisensi MIT untuk kode aplikasi ini. Dependensi dan driver terpisah mengikuti lisensi masing-masing.
