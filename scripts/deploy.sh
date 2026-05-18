#!/usr/bin/env bash
# Deploy rsclaw-tunnel to a Linux host via rsync + remote cargo build.
#
# Usage:
#   ./scripts/deploy.sh                  # uses defaults: ai@ai-server:12222
#   ./scripts/deploy.sh --host hostname --port 22 --user user
#   ./scripts/deploy.sh --restart        # also restarts systemd service
#   ./scripts/deploy.sh --install-unit   # one-shot: install the systemd unit
#
# Assumes the remote host already has:
#   - Rust toolchain at ~/.cargo (via rustup)
#   - gcc + make (for native deps)
#   - sshd reachable on the given port with key-based auth
#
# Repo location on the remote: ~/rsclaw-tunnel/

set -euo pipefail

HOST=ai-server
PORT=12222
USER=ai
DO_RESTART=0
DO_INSTALL_UNIT=0
LOCAL_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
REMOTE_DIR='~/rsclaw-tunnel'

while [[ $# -gt 0 ]]; do
  case "$1" in
    --host) HOST="$2"; shift 2 ;;
    --port) PORT="$2"; shift 2 ;;
    --user) USER="$2"; shift 2 ;;
    --restart) DO_RESTART=1; shift ;;
    --install-unit) DO_INSTALL_UNIT=1; shift ;;
    -h|--help)
      sed -n '1,/^set -euo/p' "$0" | head -n -1 | sed 's/^# \{0,1\}//'
      exit 0
      ;;
    *) echo "unknown arg: $1" >&2; exit 1 ;;
  esac
done

TARGET="$USER@$HOST"
SSH="ssh -p $PORT -o BatchMode=yes -o ConnectTimeout=10"

say() { printf '\033[1;36m::\033[0m %s\n' "$*"; }

say "syncing source → $TARGET:$REMOTE_DIR/"
rsync -az \
  --exclude=target --exclude=.git --exclude='*.swp' \
  -e "ssh -p $PORT" \
  "$LOCAL_DIR/" "$TARGET:rsclaw-tunnel/"

say "building --release on remote"
$SSH "$TARGET" 'source ~/.cargo/env && cd ~/rsclaw-tunnel && cargo build --release 2>&1 | tail -5'

say "remote binary metadata"
$SSH "$TARGET" 'ls -la ~/rsclaw-tunnel/target/release/rsclaw-tunnel'

if [[ $DO_INSTALL_UNIT -eq 1 ]]; then
  say "installing systemd unit (requires sudo on remote)"
  $SSH "$TARGET" "sudo cp ~/rsclaw-tunnel/deploy/systemd/rsclaw-tunnel-server.service /etc/systemd/system/ \
                  && sudo systemctl daemon-reload \
                  && sudo systemctl enable rsclaw-tunnel-server.service"
fi

if [[ $DO_RESTART -eq 1 ]]; then
  say "restarting rsclaw-tunnel-server.service"
  $SSH "$TARGET" 'sudo systemctl restart rsclaw-tunnel-server.service && sudo systemctl status rsclaw-tunnel-server.service --no-pager | head -10'
fi

say "done — sanity check: $TARGET → ./target/release/rsclaw-tunnel --version"
$SSH "$TARGET" '~/rsclaw-tunnel/target/release/rsclaw-tunnel --version'
