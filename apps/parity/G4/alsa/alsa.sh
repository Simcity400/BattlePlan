#!/bin/sh
# The part of the sound that only Linux has, against a made libasound: alsa.sh FOLDER. Nothing is heard.
set -e
here=$(cd "$(dirname "$0")" && pwd); mkdir -p "$1"; cd "$1"
gcc -std=c17 -Wall -Wextra -Werror -shared -fPIC "$here/fake.c" -o libasound.so.2
gcc -std=c17 -Wall -Wextra -Werror "$here/plays.c" "$here/../../../../pkg/window/native/sound_os.c" -ldl -o plays
said() { # WORD EXIT TEXT
    code=0; text=$(FAKE_ALSA=$1 FAKE_ALSA_OUT=got LD_LIBRARY_PATH=. timeout 5 ./plays put) || code=$?
    case $text in *"$3"*) right=1;; *) right=0;; esac
    if [ "$code" != "$2" ] || [ $right = 0 ]; then echo "FAULT $1: exit $code, $text"; exit 1; fi
    echo "$1: $text" | tr '\n' ' '; echo
}
said plain 0 "F32"; cmp got put
said s16 0 "S16"; cmp got put
said busy 1 "refused: Device or resource busy"
said gone 2 "lost: No such device"
said hang 124 ""
echo "0 faults"
