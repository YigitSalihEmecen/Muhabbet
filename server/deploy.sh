#!/bin/sh
# Sync source to the box, build there, install, restart. Usage: ./deploy.sh
set -eu
HOST=${HOST:?set HOST to the server ssh host}
cd "$(dirname "$0")"
rsync -az --delete --exclude target --exclude deploy.sh ./ "$HOST:muhabbet/src/"
ssh "$HOST" 'set -eo pipefail; . ~/.cargo/env && cd ~/muhabbet/src && cargo build --release 2>&1 | tail -n 15 \
  && install -m755 target/release/muhabbet-server ~/muhabbet/bin/muhabbet-server.new \
  && mv ~/muhabbet/bin/muhabbet-server.new ~/muhabbet/bin/muhabbet-server \
  && systemctl --user restart muhabbet-server && sleep 1 && systemctl --user is-active muhabbet-server && curl -fsS --retry 5 --retry-connrefused localhost:7700/healthz'
rsync -az "$HOST:muhabbet/src/Cargo.lock" Cargo.lock
