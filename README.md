# Video Wallpaper (Beta)

Wallpaper video untuk desktop Windows, ditulis dalam Rust murni dengan Win32 API — tanpa Electron, tanpa WebView, tanpa framework berat. Video diputar di lapisan `WorkerW` di belakang ikon desktop, jadi ikon dan aplikasi lain tetap tampil di atasnya.

**Versi:** `0.1.0-beta.1` (beta)

## Fitur

- Putar video (mp4, mkv, webm, mov, gif, avi) sebagai wallpaper desktop
- GUI sederhana: **Pilih Video...** → **Jalankan** → **Stop**
- Setelah dijalankan, GUI sembunyi ke **system tray** (klik kiri buka, klik kanan → Buka / Stop / Keluar)
- Klik **X** hanya menyembunyikan GUI ke tray; wallpaper tetap jalan
- Wallpaper otomatis pasang ulang kalau `explorer.exe` restart
- Decode pakai `ffmpeg` + hardware acceleration `d3d11va` (GPU), buffer frame resolusi layar
- Auto-update: cek release terbaru di GitHub saat aplikasi dibuka, unduh `.exe` baru, ganti, lalu restart otomatis
- Single instance — buka exe dua kali hanya memunculkan jendela yang sudah ada
- Icon aplikasi tertanam di `.exe`

## Kekurangan (Beta)

- Butuh `ffmpeg` terpasang dan ada di `PATH`
- Hanya monitor utama (belum multi-monitor)
- Belum ada kontrol audio, playlist, pause/play, atau pilih fps di GUI (fps output tetap 30)
- Belum ada opsi kualitas/scale di GUI
- `d3d11va` butuh GPU/driver yang mendukung; kalau tidak ada, decode bisa gagal (belum ada fallback otomatis ke software)
- Kalau wallpaper dipasang di folder yang butuh admin (mis. `Program Files`), auto-update gagal diam-diam
- Auto-update pakai `curl.exe` bawaan Windows 10 1803+ dan GitHub API tanpa token (rate limit 60 request/jam per IP)
- Belum ada code signing — Windows SmartScreen bisa muncul peringatan saat pertama dijalankan
- Belum ada installer/uninstaller

## Kelebihan

- Sangat ringan: proses wallpaper ±13 MB RAM, ffmpeg ±90–135 MB (tergantung video), CPU rendah berkat decode GPU
- Binary kecil (±325 KB) dan tanpa runtime tambahan
- Native Win32: tidak ada jendela console/cmd, tidak ada dependency Node/Chromium
- Auto-update langsung dari GitHub Releases
- Gratis dan open source

## Cara Pakai

1. Pastikan `ffmpeg` ada di `PATH` (`ffmpeg -version` jalan di cmd).
2. Jalankan `video-wallpaper.exe`.
3. Klik **Pilih Video...**, pilih file video.
4. Klik **Jalankan** — GUI pindah ke tray, video jadi wallpaper.
5. Untuk berhenti: klik kanan ikon tray → **Stop** atau **Keluar**.

Mode CLI (dipakai internal oleh GUI):

```
video-wallpaper.exe --wallpaper "D:\video\file.mp4"
```

## Build

```bash
cargo build --release
```

Output: `target/release/video-wallpaper.exe`.

Butuh toolchain Rust (target `x86_64-pc-windows-gnu` atau `msvc`). Icon dan version info ditanam lewat `build.rs` memakai crate `embedinator` (tanpa `rc.exe`/`windres`).

## Auto Update

Saat GUI dibuka, aplikasi mengambil `https://api.github.com/repos/famgua-gif/video-wallpaper/releases`, membandingkan `tag_name` dengan versi aplikasi, lalu kalau lebih baru:

1. unduh asset `.exe` ke `video-wallpaper.new.exe` di folder yang sama,
2. rename exe lama ke `video-wallpaper.old.exe`, pindahkan exe baru ke tempatnya,
3. restart aplikasi; file `.old.exe` dihapus saat start berikutnya.

Untuk merilis versi baru: naikkan `version` di `Cargo.toml`, build, lalu buat GitHub Release dengan tag `v<versi>` dan upload `video-wallpaper.exe` sebagai asset.
