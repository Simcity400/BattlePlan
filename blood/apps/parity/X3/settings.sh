#!/usr/bin/env bash
# Linux: both sides read the same fontconfig settings, sound ones and broken ones, and list the fonts these lead to.
# usage: settings.sh RUST BLOOD WORK
set -eu
rust=$1 blood=$2 work=$3; rm -rf "$work"; mkdir -p "$work"/{home/.fonts,home/.local/share/fonts,data/fonts,config/fontconfig,etc/conf.d,more,out}
some=$(find /usr/share/fonts -name "*.ttf" | sort | head -12); set -- $some
cp "$1" "$work/home/.fonts/"; cp "$2" "$work/home/.local/share/fonts/"; cp "$3" "$work/data/fonts/"; cp "$4" "$5" "$work/more/"
ln -s "$6" "$work/more/link.ttf"; ln -s "$work/home/.fonts" "$work/more/folder"; ln -s /nowhere "$work/more/dead.ttf"; cp "$7" "$work/more/.ttf"; cp "$8" "$work/more/x.Ttf"
part() { printf '<?xml version="1.0"?>\n<!DOCTYPE fontconfig SYSTEM "urn:fontconfig:fonts.dtd">\n<fontconfig>%s</fontconfig>\n' "$1"; }
part "<dir>$work/more</dir>" > "$work/etc/conf.d/10-more.conf"
part "<reset-dirs/><dir prefix=\"xdg\">fonts</dir>" > "$work/etc/conf.d/05-reset.conf"
part "<dir>~/.fonts</dir>" > "$work/config/fontconfig/fonts.conf"
echo "<fontconfig><dir>$work/home</dir>" > "$work/etc/conf.d/07-broken.conf"
n=0; compared=0; differ=0
try() {
    n=$((n + 1)); part "$1" > "$work/etc/$n.conf"
    for side in rust blood; do (cd "$work" && env -u FONTCONFIG_FILE -u XDG_DATA_HOME -u XDG_CONFIG_HOME HOME="$work/home" "${@:2}" "${!side}" fonts system "$work/out/$n.$side" 2> "$work/out/$n.$side.err") || echo "$n: $side fails"; done
    compared=$((compared + $(wc -l < "$work/out/$n.rust")))
    cmp -s "$work/out/$n.rust" "$work/out/$n.blood" || { differ=$((differ + 1)); echo "settings $n differ: $1"; diff "$work/out/$n.rust" "$work/out/$n.blood" | head -5; }
}
file() { echo "FONTCONFIG_FILE=$work/etc/$((n + 1)).conf"; }
try "" A=1
try "" "$(file)"
try "" FONTCONFIG_FILE=/nowhere
try "<dir>$work/more</dir>" "$(file)"
try "<dir>$work/more</dir><dir>$work/more</dir><dir>/nowhere</dir>" "$(file)"
try "<dir>~/.fonts</dir><dir prefix='xdg'>fonts</dir>" "$(file)"
try "<dir prefix='xdg'>fonts</dir>" "$(file)" XDG_DATA_HOME="$work/data"
try "<dir prefix='relative'>../more</dir><dir prefix='cwd'>data</dir><dir>data/fonts</dir>" "$(file)"
try "<dir>/usr/share/fonts</dir><include>$work/etc/conf.d</include>" "$(file)" XDG_DATA_HOME="$work/data"
try "<include prefix='relative'>conf.d/10-more.conf</include><include>nowhere.conf</include><include prefix='xdg'>fontconfig/fonts.conf</include>" "$(file)" XDG_CONFIG_HOME="$work/config"
try "<dir prefix='other'>$work/more</dir><dir>$work/data</dir>" "$(file)"
try "<dir>$work/data</dir><dir></dir><dir>$work/more</dir>" "$(file)"
try "<dir><!-- a -->$work/more</dir>" "$(file)"
try "<dir>$work/<![CDATA[more]]></dir><!-- <dir>x</dir> -->" "$(file)"
try "<dir>$work&#47;mor&#x65;</dir>" "$(file)"
try "<dir>$work/data</dir><dir>$work/more&nbsp;</dir>" "$(file)"
try "<match target='pattern'><edit name='x'><string>a &lt; b</string></edit></match><dir>$work/more</dir>" "$(file)"
try "" XDG_CONFIG_HOME="$work/config"
try "" XDG_CONFIG_HOME="$work/config" XDG_DATA_HOME="$work/data"
echo "settings: $n kinds, $compared lines compared, $differ differ"; [ $differ = 0 ]
