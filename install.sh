#!/bin/sh
# nadi installer. Installs nadi, starts it, and prints the link that sets it up.
#
#   curl -fsSL https://raw.githubusercontent.com/indev-id/nadi/main/install.sh | sh
#
# Run it again to upgrade. To remove nadi (your data stays):
#   curl -fsSL https://raw.githubusercontent.com/indev-id/nadi/main/install.sh | sh -s -- uninstall
#
# Options, as environment variables before `sh`:
#   NADI_VERSION=v0.1.0               install a specific release (default: latest)
#   NADI_PREFIX=/usr/local            install prefix
#   NADI_LISTEN=0.0.0.0:3001          dashboard address (first install only)
#   NADI_PUBLIC_LISTEN=0.0.0.0:3002   status pages on their own port (first install only)
#   NADI_NO_SERVICE=1                 only install the binary
#   NADI_DOWNLOAD_URL=https://…       download the release files from a mirror
set -eu

REPO="indev-id/nadi"
LABEL="id.indev.nadi"

say() { printf '%s\n' "$*"; }
step() { printf '  \033[32m✓\033[0m %s\n' "$*"; }
die() { printf '\033[31merror:\033[0m %s\n' "$*" >&2; exit 1; }
need() { command -v "$1" >/dev/null 2>&1 || die "needs '$1'"; }

fetch() {
  if command -v curl >/dev/null 2>&1; then curl -fsSL "$1" -o "$2"
  elif command -v wget >/dev/null 2>&1; then wget -qO "$2" "$1"
  else die "needs curl or wget"; fi
}

detect() {
  need uname; need tar
  os=$(uname -s); arch=$(uname -m)
  case "$arch" in
    x86_64|amd64) arch=x86_64 ;;
    aarch64|arm64) arch=aarch64 ;;
    *) die "unsupported CPU: $arch" ;;
  esac
  case "$os" in
    Linux) target="$arch-unknown-linux-musl" ;;
    Darwin) target="$arch-apple-darwin" ;;
    *) die "unsupported OS: $os. Use Docker instead: indevid/nadi" ;;
  esac
  PREFIX="${NADI_PREFIX:-/usr/local}"
  BIN="$PREFIX/bin/nadi"
  SUDO=""
  if [ "$(id -u)" -ne 0 ] && command -v sudo >/dev/null 2>&1; then SUDO=sudo; fi
  service=none
  if [ -z "${NADI_NO_SERVICE:-}" ]; then
    if [ "$os" = Darwin ]; then
      [ "$(id -u)" -ne 0 ] || die "on macOS, run this without sudo. It asks for your password if it needs it"
      service=launchd
      PLIST="$HOME/Library/LaunchAgents/$LABEL.plist"
      DATA="$HOME/Library/Application Support/nadi"
    elif command -v systemctl >/dev/null 2>&1 && [ -d /run/systemd/system ]; then
      service=systemd
      DATA=/var/lib/nadi
    fi
  fi
}

# Sets BIN_SUDO to what is needed to write to $PREFIX/bin.
bin_access() {
  BIN_SUDO=$SUDO
  if mkdir -p "$PREFIX/bin" 2>/dev/null && [ -w "$PREFIX/bin" ]; then BIN_SUDO=""; fi
}

download() {
  version="${NADI_VERSION:-latest}"
  if [ -n "${NADI_DOWNLOAD_URL:-}" ]; then base="${NADI_DOWNLOAD_URL%/}"
  elif [ "$version" = latest ]; then base="https://github.com/$REPO/releases/latest/download"
  else base="https://github.com/$REPO/releases/download/$version"; fi
  asset="nadi-$target.tar.gz"
  tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT
  fetch "$base/$asset" "$tmp/$asset" || die "could not download $base/$asset"
  fetch "$base/SHA256SUMS" "$tmp/SHA256SUMS" || die "could not download SHA256SUMS to verify the release"
  expected=$(grep " $asset\$" "$tmp/SHA256SUMS" | cut -d' ' -f1)
  if command -v sha256sum >/dev/null 2>&1; then actual=$(sha256sum "$tmp/$asset" | cut -d' ' -f1)
  else actual=$(shasum -a 256 "$tmp/$asset" | cut -d' ' -f1); fi
  [ -n "$expected" ] && [ "$expected" = "$actual" ] || die "the download does not match its checksum"
  tar -xzf "$tmp/$asset" -C "$tmp"
  step "Downloaded and verified"
}

port_busy() {
  if command -v curl >/dev/null 2>&1; then
    # Not through a proxy: it would answer for every port.
    rc=0; curl -s -o /dev/null --noproxy '*' --max-time 2 "http://127.0.0.1:$1/" || rc=$?
    [ "$rc" -ne 7 ]
  else
    # Any answer means something is there, also an error page. BusyBox and GNU wget both say "refused" when nothing is.
    ! LC_ALL=C http_proxy= wget -T 2 -t 1 -O /dev/null "http://127.0.0.1:$1/" 2>&1 | grep -qi 'refused'
  fi
}

# The first free port from 3001 up, so nadi can sit next to a tool that already uses it.
pick_listen() {
  if [ -n "${NADI_LISTEN:-}" ]; then listen=$NADI_LISTEN; return; fi
  p=3001; public_port=${NADI_PUBLIC_LISTEN:-}
  while port_busy "$p" || [ "${public_port##*:}" = "$p" ]; do
    p=$((p + 1)); [ "$p" -le 3020 ] || die "ports 3001 to 3020 are all in use. Set NADI_LISTEN to choose one"
  done
  listen="$1:$p"
}

start_systemd() {
  if ! id nadi >/dev/null 2>&1; then
    $SUDO useradd --system --user-group --home-dir "$DATA" --shell /usr/sbin/nologin nadi 2>/dev/null \
      || $SUDO adduser -S -H -h "$DATA" nadi 2>/dev/null || die "could not create the 'nadi' user"
  fi
  $SUDO mkdir -p /etc/nadi "$DATA"
  $SUDO chown nadi "$DATA"
  $SUDO chmod 700 "$DATA"
  if [ ! -f /etc/nadi/nadi.env ]; then
    pick_listen 0.0.0.0
    {
      echo "# nadi settings. After a change: sudo systemctl restart nadi"
      echo "NADI_LISTEN=$listen"
      if [ -n "${NADI_PUBLIC_LISTEN:-}" ]; then echo "NADI_PUBLIC_LISTEN=$NADI_PUBLIC_LISTEN"
      else echo "# NADI_PUBLIC_LISTEN=0.0.0.0:3002   # serve status pages on their own port"; fi
      echo "# NADI_BASE_URL=http://nadi.internal:3001"
      echo "# NADI_PUBLIC_URL=https://status.example.com"
    } | $SUDO tee /etc/nadi/nadi.env >/dev/null
  fi
  listen=$(sed -n 's/^NADI_LISTEN=//p' /etc/nadi/nadi.env | tail -n 1)
  sed "s#/usr/local/bin/nadi#$BIN#" "$tmp/nadi.service" | $SUDO tee /etc/systemd/system/nadi.service >/dev/null
  $SUDO systemctl daemon-reload
  $SUDO systemctl enable nadi >/dev/null 2>&1 || true
  $SUDO systemctl restart nadi
}

xml() { printf '%s' "$1" | sed 's/&/\&amp;/g; s/</\&lt;/g; s/>/\&gt;/g'; }

start_launchd() {
  domain="gui/$(id -u)"
  mkdir -p "$DATA" "$HOME/Library/LaunchAgents" "$HOME/Library/Logs"
  chmod 700 "$DATA"
  if [ ! -f "$PLIST" ]; then
    pick_listen 127.0.0.1
    public=""
    if [ -n "${NADI_PUBLIC_LISTEN:-}" ]; then
      public="<key>NADI_PUBLIC_LISTEN</key><string>$(xml "$NADI_PUBLIC_LISTEN")</string>"
    fi
    cat > "$PLIST" <<PLIST_END
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>Label</key><string>$LABEL</string>
  <key>ProgramArguments</key><array><string>$(xml "$BIN")</string></array>
  <key>EnvironmentVariables</key><dict>
    <key>NADI_DATA</key><string>$(xml "$DATA")</string>
    <key>NADI_LISTEN</key><string>$(xml "$listen")</string>
    $public
  </dict>
  <key>RunAtLoad</key><true/>
  <key>KeepAlive</key><true/>
  <key>StandardOutPath</key><string>$(xml "$HOME/Library/Logs/nadi.log")</string>
  <key>StandardErrorPath</key><string>$(xml "$HOME/Library/Logs/nadi.log")</string>
</dict></plist>
PLIST_END
  fi
  listen=$(plutil -extract EnvironmentVariables.NADI_LISTEN raw "$PLIST")
  launchctl bootout "$domain/$LABEL" 2>/dev/null || true
  # Unloading takes a moment, and loading fails until it is done.
  n=0
  until launchctl bootstrap "$domain" "$PLIST" 2>/dev/null; do
    n=$((n + 1)); [ "$n" -lt 20 ] || die "could not start nadi. Try: launchctl bootstrap $domain '$PLIST'"
    sleep 0.5
  done
}

wait_ready() {
  n=0
  until NADI_LISTEN="$listen" "$BIN" healthcheck >/dev/null 2>&1; do
    n=$((n + 1)); [ "$n" -lt 40 ] || return 1
    sleep 0.5
  done
}

# The address to open: this machine, or the one an SSH user connected to.
address() {
  port=${listen##*:}; host=${listen%:*}; check=$listen
  case "$host" in
    0.0.0.0|"[::]"|"")
      check="127.0.0.1:$port"
      if [ "$os" = Darwin ]; then host=localhost
      else
        host=$(printf '%s' "${SSH_CONNECTION:-}" | cut -d' ' -f3)
        [ -n "$host" ] || host=$(hostname -I 2>/dev/null | cut -d' ' -f1)
        case "$host" in *:*) host="[$host]" ;; esac
        [ -n "$host" ] || host=localhost
      fi ;;
    127.0.0.1) host=localhost ;;
  esac
  url="http://$host:$port"
}

install_nadi() {
  detect
  bin_access
  old=""
  if [ -x "$BIN" ]; then old=$("$BIN" --version 2>/dev/null | cut -d' ' -f2) || true; fi
  say ""
  say "Installing nadi"
  download
  $BIN_SUDO mkdir -p "$PREFIX/bin"
  $BIN_SUDO install -m 0755 "$tmp/nadi" "$BIN.new"
  # Try the new one before it replaces a working one.
  new=$("$BIN.new" --version 2>&1) || { $BIN_SUDO rm -f "$BIN.new"; die "this version of nadi does not run on this machine: $new"; }
  new=${new#nadi }
  $BIN_SUDO mv -f "$BIN.new" "$BIN"
  if [ -n "$old" ] && [ "$old" != "$new" ]; then step "Upgraded $BIN from $old to $new"
  else step "Installed $BIN ($new)"; fi

  if [ "$service" = none ]; then
    say ""
    say "Start it with:"
    say "  $BIN --data ./nadi-data"
    say "Then open http://localhost:3001 to set it up."
    return
  fi

  "start_$service"
  if [ "$service" = systemd ]; then logs="sudo journalctl -u nadi"; conf=/etc/nadi/nadi.env
  else logs="$HOME/Library/Logs/nadi.log"; conf=$PLIST; fi
  wait_ready || die "nadi was installed but did not start. Check the logs: $logs"
  step "Running, and starts again after a reboot"

  address
  fetch "http://$check/api/auth/state" "$tmp/state" 2>/dev/null || : > "$tmp/state"
  say ""
  if grep -q '"setup_needed":true' "$tmp/state"; then
    say "Open this link to set it up:"
    printf '\n  \033[1m%s\033[0m\n\n' "$url"
    say "The first person to open it creates the admin account, so do it now."
    if [ "$os" = Darwin ] && [ -t 1 ]; then open "$url" 2>/dev/null || true; fi
  else
    printf 'Your dashboard: \033[1m%s\033[0m\n' "$url"
  fi
  say ""
  say "  Settings  $conf"
  say "  Data      $DATA"
  say "  Logs      $logs"
  say ""
}

uninstall_nadi() {
  detect
  bin_access
  if [ "$service" = systemd ]; then
    $SUDO systemctl disable --now nadi >/dev/null 2>&1 || true
    $SUDO rm -f /etc/systemd/system/nadi.service
    $SUDO systemctl daemon-reload
  elif [ "$service" = launchd ]; then
    launchctl bootout "gui/$(id -u)/$LABEL" 2>/dev/null || true
    rm -f "$PLIST"
  fi
  $BIN_SUDO rm -f "$BIN"
  step "Removed nadi"
  if [ "$service" != none ]; then say "  Your data is still in $DATA"; fi
}

# Everything runs from here, so a download that is cut short does nothing.
case "${1:-install}" in
  install) install_nadi ;;
  uninstall) uninstall_nadi ;;
  *) die "unknown command: $1 (use 'install' or 'uninstall')" ;;
esac
