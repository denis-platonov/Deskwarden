#!/bin/bash
# Unlocks with the login of the computer: polkit asks for the user's password
# through PAM, and the key comes out of a real keyring. Everything is made up
# and lives in a container of its own.
#
#   scripts/linux/check-login.sh <the linux_probe program> <the .policy file>
#
# Needs docker where it is not already root in a container, and there dbus,
# polkitd, pkexec, gnome-keyring and python3.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
probe=$(realpath "$1"); policy=$(realpath "$2")
if [ ! -e /.dockerenv ]; then
  exec docker run --rm --init -v "$here:/scripts:ro" -v "$probe:/probe:ro" -v "$policy:/its.policy:ro" ubuntu:24.04 bash -c \
    'apt-get update -qq && DEBIAN_FRONTEND=noninteractive apt-get install -y -qq --no-install-recommends dbus dbus-x11 polkitd pkexec gnome-keyring python3 libxkbcommon0 libwayland-client0 > /dev/null 2>&1; bash /scripts/check-login.sh /probe /its.policy'
fi
id=io.github.denis_platonov.Deskwarden.unlock
if [ "$(id -u)" = 0 ]; then
  useradd -m ann; echo "ann:made-up-password" | chpasswd
  install -Dm644 "$policy" /usr/share/polkit-1/actions/$id.policy
  # Nobody sits at a container, which the rule asks for.
  mkdir -p /etc/polkit-1/rules.d
  echo "polkit.addRule(function(a) { if (a.id == '$id') return polkit.Result.AUTH_SELF; });" > /etc/polkit-1/rules.d/00-test.rules
  chmod 755 /etc/polkit-1/rules.d
  mkdir -p /run/dbus; dbus-daemon --system --fork
  /usr/lib/polkit-1/polkitd --no-debug > /tmp/polkitd 2>&1 & sleep 1
  cp "$probe" /tmp/probe; chmod 755 /tmp/probe; cp "$0" /tmp/check-login.sh; chmod 644 /tmp/check-login.sh
  exec timeout 60 su ann -c "bash /tmp/check-login.sh /tmp/probe /usr/share/polkit-1/actions/$id.policy"
fi
if [ -z "${INSIDE:-}" ]; then
  export INSIDE=1
  exec dbus-run-session -- bash "$0" "$probe" "$policy"
fi
cd; export XDG_RUNTIME_DIR=$HOME/run; mkdir -p run; chmod 700 run
printf 'the keyring' | gnome-keyring-daemon --unlock --components=secrets > keyring.txt 2>&1

cat > ask.py <<'X'
# Runs the probe, and answers polkit's question about it with a password.
import os, pty, subprocess, sys, time
sealed, password = sys.argv[2], sys.argv[3]
probe = subprocess.Popen([sys.argv[1], "pc-login", sealed], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
says = []
for line in probe.stdout:
    says.append(line)
    if line.startswith("asks next"): break
agent, screen = pty.fork()
if agent == 0:
    os.execvp("pkttyagent", ["pkttyagent", "--process", str(probe.pid)])
time.sleep(1)
probe.stdin.write("\n"); probe.stdin.flush()
seen = b""
while b"assword:" not in seen:
    seen += os.read(screen, 4096)
os.write(screen, password.encode() + b"\n")
says += probe.stdout.readlines()
sys.stdout.write("".join(says)); print("asked:", seen.decode(errors="replace").replace("\r\n", " "))
os.kill(agent, 15)
X
fail() { echo "FAILED: $1"; cat out keyring.txt; exit 1; }
has() { grep -qF -- "$1" out || fail "it did not say: $1"; }
echo "== the right password"
timeout 20 python3 ask.py "$probe" sealed made-up-password > out 2>&1 || fail "it did not end"
has "offered: true"; has "opened: what a sign-in leaves"; has "asked:"; has "Deskwarden"
! grep -q "sign-in" sealed || fail "the file is not sealed"
echo "== a wrong one"
timeout 20 python3 ask.py "$probe" sealed nonsense > out 2>&1 || fail "it did not end"
has "not opened: it was not allowed"
echo "== a file with another key"
sed 's/./A/40' sealed > other; ! cmp -s sealed other || sed -i 's/./B/40' other
timeout 20 python3 ask.py "$probe" other made-up-password > out 2>&1 || fail "it did not end"
has "not opened: the keyring's key did not open it"
echo "== all of it works"
