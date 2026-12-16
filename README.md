# Pongo Control Center 0.2.0

Aplikasi Linux x86_64 independen untuk Axioo Pongo 725. GUI, CLI, pemantauan dan logika kontrol ditulis dalam Rust. Aplikasi menggunakan driver Linux yang tersedia. Tidak ada DLL, driver Windows atau program pemasangan Axioo di dalam paket.

**Status percobaan.** Dibangun dan dirender di Ubuntu WSL2. Pengujian otomatis memakai perangkat simulasi. Belum ada uji fisik pada Arch, verifikasi bahwa firmware menerima mode Clevo, atau pengukuran RPM di unit asli. Jangan langsung menggunakan mode kipas manual. Baca bagian pengujian di bawah.

![Dasbor dalam mode simulasi](docs/dashboard.png)

**Baru di 0.2.0** · [Performa CPU](docs/cpu.png) · [NVIDIA Power Off dan PRIME](docs/nvidia.png) · [GPU Overclock](docs/overclock.png)

## Mulai di Arch Linux

Buka terminal di folder berisi paket lokal. Paket belum ditandatangani dan membutuhkan glibc 2.43 atau lebih baru. Jika tersedia, jalankan `sha256sum -c SHA256SUMS-0.2.0` dari folder dengan paket dan arsip sumber untuk memeriksa keutuhan file. Jika membangun sendiri, gunakan langkah kompilasi di bawah.

```bash
sudo pacman -U ./pongo-cc-0.2.0-1-x86_64.pkg.tar.zst
pongo-cc --demo
```

Tutup demo. Jalankan ini dari sesi desktop biasa dengan agen autentikasi Polkit aktif.

```bash
pongo-cc probe | tee pongo-probe.json
pongo-cc
```

Aplikasi juga muncul sebagai Pongo Control Center di menu desktop. GUI berjalan tanpa sudo. Menu Sistem dapat menyalin laporan JSON. Tinjau sebelum berbagi. Isinya meliputi model, BIOS, kernel, sensor, pilihan profil, LED dan baterai. Aplikasi tidak mengumpulkan nomor seri atau mengirim data.

Untuk menjalankan demo dan membaca sensor tanpa instalasi, ekstrak paket ke direktori kosong dengan `bsdtar -xf /lokasi/pongo-cc-0.2.0-1-x86_64.pkg.tar.zst` lalu gunakan `./usr/bin/pongo-cc --demo` atau `./usr/bin/pongo-cc probe`. Helper Polkit hanya dipanggil dari instalasi di /usr/bin. Pada WSL, perangkat Clevo fisik umumnya tidak terlihat.

## Performa dan grafis di 0.2.0

Jalankan perintah sebagai pengguna biasa. Perubahan sistem memerlukan autentikasi Polkit dan identitas DMI Axioo Pongo 725. Kontrol NVIDIA menargetkan satu RTX 2050 dengan ID PCI `10de:25ad` dan driver `nvidia`. Pasang driver Linux yang sesuai dengan kernel beserta `nvidia-utils`. PRIME menjalankan proses pengguna tanpa Polkit. Aplikasi tidak memodifikasi BIOS, MUX, voltase atau batas daya GPU.

### NVIDIA Power Off

`pongo-cc nvidia status` menampilkan alamat PCI, konektor DRM aktif yang terdeteksi, kebijakan daya, status runtime dan status daya PCI. Pemeriksaan ini tidak memanggil NVML atau nvidia-smi.

- **Tidur saat idle** atau `pongo-cc nvidia off` memilih `power/control=auto` untuk GPU dan fungsi NVIDIA lain di slot yang sama, termasuk audio HDMI jika tersedia. Jika DRM melaporkan monitor aktif pada RTX, aplikasi menolak perintah ini. Lepaskan monitor tersebut dan tutup aplikasi 3D serta pemantau GPU sebelum menguji.
- Tunggu sebentar dan ulangi `pongo-cc nvidia status`. Periksa `runtime` dan `state`. Nilai `suspended` menunjukkan runtime suspend. `D3cold` menunjukkan kondisi hemat daya PCI terdalam. Kebijakan `auto` saja tidak membuktikan GPU mati. Keberhasilannya bergantung pada firmware, dukungan Runtime D3 di driver, semua fungsi PCI terkait dan klien yang masih berjalan.
- **Selalu aktif** atau `pongo-cc nvidia on` memilih `on` untuk fungsi grafis. Fungsi lain tetap mengikuti kebijakannya masing-masing. Aplikasi tidak melepas driver atau menghapus perangkat PCI.
- Saat `auto` aktif, panel menjeda pemantauan berkala nvidia-smi dan pembacaan suhu hwmon NVIDIA. `pongo-cc oc info` dan `pongo-cc probe --nvidia` masih bisa membangunkan GPU.

### PRIME Render Offload

Di **NVIDIA & PRIME**, masukkan program beserta argumennya. Gunakan tanda kutip untuk spasi. Peluncur tidak menafsirkan operator shell. Untuk game Steam, isi Launch Options dengan `pongo-cc gpu %command%`. Untuk menguji OpenGL dengan `glxinfo` dari mesa-utils, bandingkan nama renderer dari dua perintah berikut.

```bash
glxinfo -B
pongo-cc gpu glxinfo -B
```

Peluncur mengatur `__NV_PRIME_RENDER_OFFLOAD=1`, `__GLX_VENDOR_LIBRARY_NAME=nvidia` dan `__VK_LAYER_NV_optimus=NVIDIA_only` untuk proses tersebut. Hasil aktual bergantung pada driver, sesi grafis dan cara aplikasi memilih GPU. Setelah aplikasi selesai, GPU dapat kembali tidur dalam mode `auto`.

### Performa CPU

Simpan keluaran `pongo-cc cpu status` sebelum mengubah pengaturan. Pilihan mengikuti antarmuka kernel. Nilai `beragam` berarti kebijakan CPU memiliki nilai berbeda. Catat nilai per kebijakan di `/sys/devices/system/cpu/cpufreq/policy*/` jika ingin mempertahankan perbedaan itu.

| Perintah | Efek |
| --- | --- |
| `pongo-cc cpu turbo on` atau `off` | Mengubah izin Turbo Boost melalui `intel_pstate/no_turbo` atau `cpufreq/boost`. |
| `pongo-cc cpu limits MIN MAX` | Mengatur rentang performa global intel_pstate dalam persen. Minimum 0–100, maksimum 1–100 dan minimum tidak melebihi maksimum. Driver dapat membatasi nilai yang tersedia. |
| `pongo-cc cpu governor NAMA` | Mengatur governor untuk seluruh kebijakan CPU yang tersedia. |
| `pongo-cc cpu epp NAMA` | Mengatur preferensi energi dan performa untuk seluruh kebijakan. |

Pilih governor dan EPP dari daftar hasil pemeriksaan. Aplikasi hanya menawarkan nilai yang tersedia untuk semua kebijakan. Kernel dapat menolak kombinasi tertentu. Profil daya desktop atau layanan lain dapat mengubah kembali nilai tersebut. Aplikasi tidak memaksakan pengaturan saat boot.

### GPU Overclock eksperimental

**Overclock berisiko menyebabkan hang dan kehilangan data.** Simpan pekerjaan sebelum pengujian. Jangan memakai beberapa pengatur clock bersamaan. Hindari suspend dan jangan tinggalkan sesi tanpa pengawasan. Batas aplikasi tidak menjamin stabilitas.

1. Jalankan `pongo-cc oc info` atau **Baca NVML**. Periksa suhu, offset awal dan rentang driver. Pembacaan yang berhasil belum membuktikan driver mengizinkan penulisan.
2. Jika memilih menguji, gunakan halaman **GPU Overclock** atau sintaks `pongo-cc oc run CORE_MHZ VRAM_MHZ DETIK`. Kedua angka adalah offset absolut untuk P0. Aplikasi membatasi core 0–100 MHz, memori 0–300 MHz dan durasi 5–600 detik. Rentang yang dilaporkan driver tetap berlaku. Tidak ada overclock saat startup.
3. Helper memerlukan adaptor daya, sensor valid dan suhu GPU di bawah 82 °C. Selama sesi, helper memeriksa adaptor, suhu dan hasil baca ulang offset sekitar dua kali per detik. **Akhiri sesi** atau Ctrl+C meminta penghentian. Jika sesi selesai, suhu mencapai batas, sensor gagal, adaptor dilepas atau proses induk keluar, helper mencoba mengembalikan dan memeriksa kedua offset awal.
4. Periksa ulang `pongo-cc oc info`. Jika ingin mengembalikan kedua offset P0 ke nol, gunakan `pongo-cc oc reset`. Nilai nol dapat berbeda dari offset awal. Jika pemulihan gagal, hentikan beban GPU. Driver yang hang atau penghentian paksa helper dapat menghalangi pemulihan.

**Cakupan uji** · Pembacaan NVML RTX 2050 terverifikasi lewat WSL2. Uji otomatis memakai sysfs dan driver simulasi untuk penulisan, kegagalan parsial, batas suhu, pencabutan adaptor dan pemulihan. Pemilihan renderer sebenarnya, transisi D3cold serta penulisan CPU dan GPU masih memerlukan pengujian di Arch pada perangkat fisik.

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
| Performa CPU | Turbo, rentang intel_pstate, governor dan EPP sesuai ketersediaan kernel. |
| NVIDIA & PRIME | Runtime D3, status PCI, peluncur per aplikasi dan opsi Steam. |
| GPU Overclock | Sesi offset P0 dengan NVML, pembacaan ulang dan pemulihan offset awal. |
| Desktop | Ikon tray StatusNotifier bila desktop mendukung, autostart XDG opsional, tutup jendela untuk keluar. |

Tidak mencakup overclock CPU, perubahan voltase, sakelar MUX fisik, OSD Fn vendor, seluruh editor atau perekam Flexikey, efek animasi RGB vendor maupun driver kernel baru. Paket Windows berisi komponen untuk beberapa konfigurasi laptop. Keberadaan modul tersebut tidak memastikan dukungan di unit ini.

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

Perintah berikut menjalankan pemeriksaan dan demo dari akar proyek tanpa instalasi paket.

```bash
cargo fmt --check
cargo clippy --release --locked --all-targets -- -D warnings
cargo test --release --locked
cargo run --release --locked -- --demo
```

Matikan autostart dan akhiri sesi kipas dan overclock sebelum menghapus aplikasi dengan `sudo pacman -R pongo-cc`. Hapus konfigurasi autostart sendiri hanya jika pernah diaktifkan dan belum dinonaktifkan. Penghapusan paket tidak mengatur ulang ambang pengisian yang disimpan firmware.

## Referensi teknis

- Dokumentasi NVIDIA untuk [Runtime D3](https://download.nvidia.com/XFree86/Linux-x86_64/610.43.03/README/dynamicpowermanagement.html), [PRIME Render Offload](https://download.nvidia.com/XFree86/Linux-x86_64/550.135/README/primerenderoffload.html) dan [NVML](https://docs.nvidia.com/deploy/nvml-api/latest/api/group__nvmlDeviceCommands.html).
- Dokumentasi kernel Linux untuk [intel_pstate](https://docs.kernel.org/admin-guide/pm/intel_pstate.html).
- [Clevo driver komunitas](https://github.com/nick42d/clevo-drivers) dan [driver TUXEDO](https://gitlab.com/tuxedocomputers/development/packages/tuxedo-drivers) pada revisi 07a681f. ABI ioctl, LED, FlexiCharger dan Fn.
- [TUXEDO Control Center](https://github.com/tuxedocomputers/tuxedo-control-center/blob/84cdf56/src/native-lib/tuxedo_io_lib/tuxedo_io_api.hh) untuk format FANINFO, Auto dan profil.
- [Pongo Control Center](https://github.com/Permana721/Pongo-Control-Center) untuk referensi LED Pongo 725 dan [dual fan Linux](https://github.com/hajilok/clevo-axioo-dual-fan-linux) untuk estimasi RPM pasif. Kode kontrol port mentah proyek tersebut tidak dipakai.
- [keyd](https://github.com/rvaiya/keyd/blob/master/docs/keyd.scdoc) untuk sintaks makro dan izin.

Lisensi MIT untuk kode aplikasi ini. Dependensi dan driver terpisah mengikuti lisensi masing-masing.
