#!/bin/bash
# Uji rterm sungguhan dengan xterm dan IceWM di Xvfb: tests/e2e.sh [PATH_RTERM]
# Perlu: xvfb xterm icewm xdotool xclip x11-utils fonts-dejavu-core. SHOTS=dir menyimpan gambar (imagemagick).
set -u
bin=$(realpath "${1:-target/debug/rterm}")
T=$(mktemp -d)
export HOME=$T/home DISPLAY=:${XNUM:-77} LANG=C.UTF-8 SHELL=/bin/sh PS1='$ ' ICEWM_PRIVCFG=$T/home/.icewm
unset ENV
mkdir -p "$HOME/.icewm" "$T/dir satu"
Xvfb "$DISPLAY" -screen 0 "800x600x${DEPTH:-16}" >/dev/null 2>&1 & xs=$!
trap 'kill $rt $wm $xs 2>/dev/null; wait 2>/dev/null; rm -rf "$T"' EXIT
rt= wm=
for _ in $(seq 50); do xdpyinfo >/dev/null 2>&1 && break; sleep .1; done
icewm >/dev/null 2>&1 & wm=$!
for _ in $(seq 100); do xprop -root _NET_SUPPORTING_WM_CHECK 2>/dev/null | grep -q '#' && break; sleep .1; done

fail=0
ok() { # NAMA PERINTAH...: tunggu sampai perintah berhasil, paling lama 5 detik
	local n=$1; shift
	for _ in $(seq 50); do "$@" >/dev/null 2>&1 && { echo "ok    $n"; return; }; sleep .1; done
	echo "GAGAL $n: $*"; tail -n +1 "$T"/s? "$T"/geo? 2>/dev/null; fail=1; shot "gagal-$n"
}
shot() { [ -z "${SHOTS:-}" ] || import -window root "$SHOTS/$1.png"; }
key() { xdotool key --clearmodifiers "$@"; sleep .4; }
run() { xdotool type --delay 8 "$1"; xdotool key Return; sleep .3; }
is() { [ "$(cat "$T/$1" 2>/dev/null)" = "$2" ]; }
terms() { [ "$(pgrep -c -P "$rt" -x xterm)" = "$1" ]; }
dialog() { [ "$(xdotool search --onlyvisible --class '^Rterm$' | wc -l)" = 2 ]; }
gone() { ! kill -0 "$1" 2>/dev/null; }
start() { "$bin" "$@" & rt=$!; ok "jendela muncul" visible; sleep .5; }
visible() { win=$(xdotool search --onlyvisible --class '^Rterm$' | head -1); [ -n "$win" ]; }
at() { xdotool mousemove --window "$win" "$1" "$2"; sleep .1; }
export T

start -d "$T/dir satu"
run 'pwd >$T/pwd; tty >$T/tty1'
ok "folder awal" is pwd "$T/dir satu"
key ctrl+shift+t
ok "Ctrl+Shift+T membuka tab" terms 2
sleep .7
run 'pwd >$T/pwd2; tty >$T/tty2'
ok "tab baru di folder yang sama" is pwd2 "$T/dir satu"
ok "tab punya tty sendiri" test "$(cat "$T/tty1")" != "$(cat "$T/tty2")"
shot dua-tab

key ctrl+Prior; run 'tty >$T/x1'
ok "Ctrl+PageUp memindahkan fokus" is x1 "$(cat "$T/tty1")"
at 240 12; xdotool click 1; sleep .4; run 'tty >$T/x2'
ok "klik tab memindahkan fokus" is x2 "$(cat "$T/tty2")"
key alt+1; run 'tty >$T/x3'
ok "Alt+1" is x3 "$(cat "$T/tty1")"
key ctrl+Tab; run 'tty >$T/x4'
ok "Ctrl+Tab" is x4 "$(cat "$T/tty2")"
xdotool key Num_Lock; xdotool key ctrl+Prior; xdotool key Num_Lock; sleep .4; run 'tty >$T/x5'
ok "pintasan saat Num Lock menyala" is x5 "$(cat "$T/tty1")"

xterm -T lain -geometry 20x5-0-40 & other=$!
ok "xterm lain muncul" xdotool search --onlyvisible --name '^lain$'
o=$(xdotool search --name '^lain$' | head -1)
xdotool windowactivate --sync "$o"; run 'echo lain >$T/f1'
ok "fokus ke program lain" is f1 lain
xdotool windowactivate --sync "$win"; sleep .3; run 'tty >$T/f2'
ok "fokus kembali ke tab" is f2 "$(cat "$T/tty1")"
kill $other

run 'stty size >$T/s0'
ok "ukuran awal 80x24" is s0 "24 80"
xdotool windowsize "$win" 500 300; sleep .6; run 'stty size >$T/s1'
xdotool getwindowgeometry --shell "$win" >"$T/geo1"
ok "ubah ukuran sampai ke shell" test "$(cat "$T/s1")" != "24 80"
key ctrl+Next; run 'stty size >$T/s2'
ok "tab tersembunyi ikut berubah ukuran" is s2 "$(cat "$T/s1")"
key ctrl+equal; sleep .3; run 'stty size >$T/s3'
ok "Ctrl+= memperbesar huruf" test "$(cat "$T/s3")" != "$(cat "$T/s2")"
xdotool getwindowgeometry --shell "$win" >"$T/geo2"
ok "ukuran jendela tetap" cmp "$T/geo1" "$T/geo2"
key ctrl+0; run 'stty size >$T/s4'
ok "Ctrl+0 mengembalikan huruf" is s4 "$(cat "$T/s1")"

run 'clear; echo salinini'
printf kosong | xclip -selection clipboard
at 30 38; xdotool click --repeat 2 --delay 60 1; sleep .3
key ctrl+shift+c
clip() { [ "$(timeout 2 xclip -selection clipboard -o)" = "$1" ]; }
ok "Ctrl+Shift+C menyalin" clip salinini
printf 'echo tempel >$T/v' | xclip -selection clipboard
key ctrl+shift+v; xdotool key Return
ok "Ctrl+Shift+V menempel" is v tempel

run 'sleep 1000'
key ctrl+shift+w
ok "program berjalan: bertanya dulu" dialog
shot dialog
xdotool key Escape; sleep .5
ok "Esc membatalkan" terms 2
key ctrl+shift+w; xdotool key Return
ok "Enter menutup tab" terms 1
run 'tty >$T/y'
ok "fokus pindah ke tab yang tersisa" is y "$(cat "$T/tty1")"

for i in 2 3 4 5 6 7; do key ctrl+shift+t; done
ok "tujuh tab" terms 7
sleep .7
shot banyak-tab
run 'tty >$T/m'
key ctrl+shift+Prior; run 'tty >$T/m1'
ok "tab dipindah tetap aktif" is m1 "$(cat "$T/m")"
at 12 12; xdotool click 2
ok "klik tengah menutup" terms 6
xdotool windowclose "$win" 2>/dev/null
ok "rterm mati saat jendelanya dibuang" gone "$rt"

start
key ctrl+shift+t
ok "dua tab" terms 2
kids=$(pgrep -P "$rt" -x xterm)
kill -9 "$rt"
for k in $kids; do ok "xterm tidak tertinggal" gone "$k"; done

start
run 'exit'
ok "exit menutup jendela" gone "$rt"
wait "$rt"; ok "kode keluar 0" test $? = 0

start -T Judul -e sh -c 'echo "$1" >$T/e; exec sleep 1000' x 'a  b'
ok "-e menjalankan perintah" is e 'a  b'
ok "-T memberi judul" xdotool search --onlyvisible --name '^Judul - Ruztpi Terminal$'
xdotool windowquit "$win" 2>/dev/null || xdotool key alt+F4
ok "tombol tutup jendela" gone "$rt"
PATH=/nonexistent "$bin" 2>"$T/err"; ok "galat jelas tanpa xterm" grep -q 'apk add xterm' "$T/err"
exit $fail
