#!/bin/sh
# Opens worlds in the original Beta 1.7.3 client and takes a picture of each
# (ParityLaunch.java), in a compositor that shows nothing.
#
#   tools/parity/run.sh SAVES_DIR OUT_DIR WORLD:TICKS...
#
# SAVES_DIR holds the world folders; they are copied. The client, its libraries
# and Java 8 are the ones of the Prism instance (MC_PRISM: Prism's folder). The
# game gets a home directory of its own, so no ~/.minecraft is touched.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
prism=${MC_PRISM:-$HOME/.local/share/PrismLauncher}
saves=$(cd "$1" && pwd)
mkdir -p "$2"
out=$(cd "$2" && pwd)
shift 2
work=$out/work
rm -rf "$work"
mkdir -p "$work/classes" "$work/natives" "$work/home/.minecraft"
cp -r "$saves" "$work/home/.minecraft/saves"

jar=$prism/libraries/com/mojang/minecraft/b1.7.3/minecraft-b1.7.3-client.jar
libs=$(find "$prism/libraries" -name '*.jar' \
  \( -name 'lwjgl*' -o -name 'jinput*' -o -name 'jutils*' \) ! -name '*natives*' | tr '\n' ':')
find "$prism/libraries" -name '*natives-linux*.jar' \( -name 'lwjgl*' -o -name 'jinput*' \) \
  -exec unzip -qo {} -d "$work/natives" \;
# Our classes are in the same (unnamed) package as the jar's signed ones, which
# Java allows only without the signatures. The classes stay as they are.
cp "$jar" "$work/unsigned.jar"
zip -qd "$work/unsigned.jar" 'META-INF/*'

# `--release 8` would need a full JDK.
java -m jdk.compiler/com.sun.tools.javac.Main -source 8 -target 8 -nowarn -Xlint:-options \
  -bootclasspath "$prism/java/jre-legacy/lib/rt.jar" -cp "$work/unsigned.jar:$libs" -d "$work/classes" "$here/ParityLaunch.java"

cat > "$work/start.sh" <<END
#!/bin/sh
cd "$work"
exec "$prism/java/jre-legacy/bin/java" -Xmx1024m -Duser.home="$work/home" \
  -Djava.library.path="$work/natives" -cp "$work/classes:$work/unsigned.jar:$libs" \
  ParityLaunch "$out" $* > "$out/log.txt" 2>&1
END
chmod +x "$work/start.sh"
XDG_CONFIG_HOME=$work/config timeout "${MC_TIMEOUT:-300}" kwin_wayland --virtual --xwayland \
  --width 1280 --height 800 --scale 1 --no-lockscreen --no-global-shortcuts \
  --socket "mc-parity-$$" --exit-with-session "$work/start.sh" > "$work/kwin.txt" 2>&1 || true
grep -E '^(done|FAILED)' "$out/log.txt"
