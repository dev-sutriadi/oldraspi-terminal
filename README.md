# oldraspi-terminal (`rterm`)

Terminal bertab bergaya Windows NT klasik untuk Raspberry Pi 1 (ARMv6, Alpine Linux armhf, X11).
`rterm` hanya menggambar bilah tab dan mengatur jendela; setiap tab berisi satu `xterm` asli (`xterm -into`),
jadi emulasi terminalnya sama persis dengan xterm.

![rterm dengan dua tab](docs/rterm.png)

## Pintasan

| Tombol | Fungsi |
|---|---|
| `Ctrl+Shift+T`, tombol `+` | Tab baru, di folder yang sama dengan tab aktif |
| `Ctrl+Shift+W`, tombol `x`, klik tengah | Tutup tab |
| `Ctrl+PageUp` / `Ctrl+PageDown`, roda tetikus di bilah tab | Tab sebelumnya / berikutnya |
| `Ctrl+Shift+Tab` / `Ctrl+Tab` | Sama seperti di atas |
| `Alt+1` sampai `Alt+9` | Langsung ke tab bernomor itu |
| `Ctrl+Shift+PageUp` / `Ctrl+Shift+PageDown`, seret tab | Pindahkan tab |
| `Ctrl+Shift+C` / `Ctrl+Shift+V` | Salin / tempel |
| `Ctrl+=` / `Ctrl+-` / `Ctrl+0` | Perbesar / perkecil / kembalikan huruf tab ini |

Pintasan di atas tidak sampai ke program di dalam terminal. Bila sebuah tab masih menjalankan program, atau jendela
dengan beberapa tab ditutup, `rterm` bertanya dulu.

## Opsi

~~~
rterm [-T JUDUL] [-d FOLDER] [-e PERINTAH [ARGUMEN...]]
~~~

`-T` dan `-e` bekerja seperti pada xterm, sehingga `rterm` bisa menggantikannya di rdesk
(`~/.config/rdesk/rdesk.conf`):

~~~ini
terminal = rterm
~~~

## Huruf dan warna

Tidak ada berkas pengaturan sendiri: `rterm` memakai sumber daya xterm di `~/.Xresources`. Yang tidak diatur di sana
diisi dengan nilai bawaan berikut.

~~~
XTerm*faceName:   DejaVu Sans Mono
XTerm*faceSize:   10
XTerm*saveLines:  1000
XTerm*background: #000000
XTerm*foreground: #c0c0c0
XTerm*termName:   xterm-256color
~~~

Judul tab mengikuti judul yang dikirim shell. Untuk menampilkan folder aktif di `ash` atau `bash`, tambahkan ke
`~/.profile`: `PS1='\[\e]0;\w\a\]\w \$ '`.

## Build

~~~sh
rustup target add arm-unknown-linux-musleabihf
cargo build --locked --release --target arm-unknown-linux-musleabihf
~~~

Kebutuhan saat jalan: `xterm`, `font-dejavu`, dan server X TrueColor. Binernya statis.
Berkas pemasangan ada di `packaging/`: `rterm.desktop` serta ikon `rterm-16.png`, `rterm-32.png`, dan `rterm-48.png`
(tujuan: `/usr/share/icons/hicolor/<ukuran>/apps/rterm.png`).

## Uji

`cargo test` menjalankan uji unit. `bash tests/e2e.sh` menjalankan `rterm` sungguhan dengan xterm dan IceWM di Xvfb.
Keduanya juga berjalan di CI. **Belum diuji di Raspberry Pi 1 fisik.**

## Rilis

Versi memakai semver X.Y.Z: Y untuk fitur atau tampilan baru, Z untuk perbaikan bug. Setiap versi baru di `Cargo.toml` yang masuk ke `main` otomatis menjadi tag dan GitHub Release. Paket Alpine dibuat di
[apkrepo](https://github.com/dev-sutriadi/apkrepo). Pembagian tugas antar-repo:
[oldraspi-desktop](https://github.com/dev-sutriadi/oldraspi-desktop/blob/main/PROJECT-RESPONSIBILITIES.md).
