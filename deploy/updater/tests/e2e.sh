#!/usr/bin/env bash
# The updater against a real Docker: the real docker-compose.yml with an
# override that puts the database on an internal network, a real PostgreSQL,
# real image builds. Only GitHub, ntfy and the Candela server are stand-ins
# (tests/stub.py, and a small server that migrates like sqlx does).
#
#   deploy/updater/tests/e2e.sh
#
# Runs in CI. Needs Docker with compose and buildx, git and jq, and port 8080.
# Everything it creates is in the compose project "candela-e2e" and a temporary
# directory; both are removed at the end.
set -euo pipefail

HERE=$(cd "$(dirname "$0")" && pwd)
DEPLOY=$(cd "$HERE/../.." && pwd)
T=$(mktemp -d)
D=$T/deploy
IMAGE=ghcr.io/lofismusk/candela-server
export GIT_AUTHOR_NAME=t GIT_AUTHOR_EMAIL=t@example.com GIT_COMMITTER_NAME=t GIT_COMMITTER_EMAIL=t@example.com

step() { printf '\n=== %s (%ss)\n' "$*" "$SECONDS"; }
die() {
  printf 'FAILED: %s\n' "$*"
  trap - ERR
  updater status || true
  dc ps -a || true
  dc logs --tail 60 updater server || true
  exit 1
}
dc() { (cd "$D" && docker compose --profile updater "$@"); }
updater() { dc exec -T updater candela-deploy "$@"; }
cleanup() {
  dc down -v --timeout 1 >/dev/null 2>&1 || true
  docker image ls "$IMAGE" --format '{{.Repository}}:{{.Tag}}' | grep -E ':(deployed|git-.*|adopted-.*)$' |
    xargs -r docker image rm >/dev/null 2>&1 || true
  rm -rf "${T:?}"
}
trap cleanup EXIT
trap 'die "line $LINENO"' ERR

# --- The project upstream ---------------------------------------------------

UP=$T/up
WWW=$T/www
mkdir -p "$UP/server/migrations" "$UP/deploy" "$WWW" "$D"
git -C "$UP" init -q -b main

cat >"$UP/server/Dockerfile" <<'DOCKERFILE'
FROM postgres:17-alpine AS build
COPY server/run.sh /run.sh
RUN --mount=type=cache,id=candela-e2e,target=/cache sh -n /run.sh && echo >>/cache/builds && echo "build $(wc -l </cache/builds) with this cache"
FROM postgres:17-alpine
COPY --from=build /run.sh /run.sh
COPY server/migrations /migrations
ENTRYPOINT ["sh", "/run.sh"]
DOCKERFILE

# What candela-server does at start: migrate, refuse a newer database, listen.
cat >"$UP/server/run.sh" <<'SERVER'
set -eu
q() { psql "$DATABASE_URL" -XAtq -v ON_ERROR_STOP=1 "$@"; }
q -c 'CREATE TABLE IF NOT EXISTS _sqlx_migrations (version BIGINT PRIMARY KEY, success BOOLEAN NOT NULL, checksum BYTEA NOT NULL)'
for v in $(q -c 'SELECT version FROM _sqlx_migrations'); do
  ls /migrations/000"$v"_* >/dev/null || { echo "migration $v was applied but is missing"; exit 1; }
done
for f in /migrations/*.sql; do
  v=$(basename "$f" | sed 's/^0*\([0-9]*\)_.*/\1/')
  [ -z "$(q -c "SELECT 1 FROM _sqlx_migrations WHERE version = $v")" ] || continue
  q -1 -f "$f" -c "INSERT INTO _sqlx_migrations VALUES ($v, true, sha384('$v'))"
done
BEHAVIOUR=good
[ "$BEHAVIOUR" != broken ] || { echo "I am broken"; exit 1; }
[ "$BEHAVIOUR" != slow ] || sleep 6
printf '#!/bin/sh\nprintf "HTTP/1.0 200 OK\\r\\nContent-Length: 2\\r\\n\\r\\nok"\n' >/tmp/answer
chmod +x /tmp/answer
exec nc -lk -p 8080 -e /tmp/answer
SERVER
echo 'CREATE TABLE notes (text TEXT);' >"$UP/server/migrations/0001_notes.sql"
cp "$DEPLOY/docker-compose.yml" "$DEPLOY/Caddyfile" "$UP/deploy/"

behave() { sed -i "s/^BEHAVIOUR=.*/BEHAVIOUR=$1/" "$UP/server/run.sh"; }
# publish <CI conclusion>: commits upstream; HEAD is the new commit.
publish() {
  git -C "$UP" add -A
  git -C "$UP" commit -qm "change $SECONDS" --allow-empty
  HEAD=$(git -C "$UP" rev-parse HEAD)
  if [ -d "$WWW/repo.git" ]; then git -C "$WWW/repo.git" fetch -q "$UP" main:main; else git clone -q --bare "$UP" "$WWW/repo.git"; fi
  git -C "$WWW/repo.git" update-server-info
  mkdir -p "$WWW/api/commits/$HEAD"
  jq -n --arg c "$1" '{check_runs: [("Rust (fmt, clippy, test)", "Web (typecheck, test, build)")
    | {id: 1, name: ., status: "completed", conclusion: $c, app: {slug: "github-actions"}}]}' >"$WWW/api/commits/$HEAD/check-runs"
}

# --- The stack, set up as docs/self-hosting.md says ---------------------------

cp -R "$DEPLOY/docker-compose.yml" "$DEPLOY/Caddyfile" "$DEPLOY/updater" "$D/"
mkdir "$D/backups"
cat >"$D/.env" <<ENV
COMPOSE_PROJECT_NAME=candela-e2e
CANDELA_VERSION=deployed
POSTGRES_PASSWORD=e2e-SECRET-db
CANDELA_DEPLOY_DIR=$D
CANDELA_UPDATER_USER=$(id -u):$(stat -c %g /var/run/docker.sock)
CANDELA_UPDATER_HEALTH_TIMEOUT=30
CANDELA_UPDATER_NTFY_URL=http://stub/e2e-SECRET-topic
ENV
chmod 600 "$D/.env"
cat >"$D/docker-compose.override.yml" <<OVERRIDE
services:
  server:
    networks: [edge, backend]
  db:
    networks: [backend]
  updater:
    environment:
      CANDELA_UPDATER_GIT_URL: http://stub/repo.git
      CANDELA_UPDATER_API_URL: http://stub/api
      CANDELA_UPDATER_SETTLE: "2"
    depends_on: [stub]
  stub:
    image: python:3-alpine
    init: true
    command: python /stub.py
    volumes:
      - $HERE/stub.py:/stub.py:ro
      - $WWW:/www
networks:
  edge:
  backend:
    internal: true
OVERRIDE

id_of() { dc ps -q --no-trunc "$1"; }
runs() {
  local image
  image=$(docker inspect -f '{{index .Config.Labels "candela.updater.commit"}}' "$(id_of server)")
  [ "$image" = "$1" ] || die "the server runs \"$image\", expected $1"
  curl -fsS --max-time 5 --retry 10 --retry-connrefused --retry-delay 1 http://127.0.0.1:8080/healthz >/dev/null || die "no answer on port 8080"
}
sql() { dc exec -T db psql -U candela -XAtq -c "$1"; }
message() { grep -qF -- "$1" "$WWW/messages" || die "no message: $1"; }
# The rest of the stack is never touched.
same_rest() {
  [ "$(docker inspect -f '{{.Id}} {{.State.StartedAt}}' "$(id_of db)")" = "$DB" ] || die "the db container was touched"
}
wait_for() { # <seconds> <text in status>
  local end=$((SECONDS + $1))
  until grep -qF -- "$2" <<<"$(updater status 2>&1)"; do
    [ "$SECONDS" -lt "$end" ] || die "status does not say: $2"
    sleep 1
  done
}
# Killed as if the machine went down. Docker may still list the container as
# running for a moment, and "up" would then leave it stopped.
kill_updater() {
  local end=$((SECONDS + 20))
  dc kill updater
  while [ -n "$(dc ps -q --status running updater)" ]; do
    [ "$SECONDS" -lt "$end" ] || die "the updater does not stop"
    sleep 0.2
  done
}

step "setup: an image without a commit label runs, then the updater starts"
publish success
docker buildx build -q --load -f "$UP/server/Dockerfile" -t "$IMAGE:deployed" "$UP"
dc up -d --build
DB=$(docker inspect -f '{{.Id}} {{.State.StartedAt}}' "$(id_of db)")
wait_for 90 "Newest on main     ${HEAD:0:12} (running)"
runs "$HEAD"
C1=$HEAD
same_rest
message "Candela updated: Now running ${C1:0:12}"

step "a new version with a migration"
echo 'ALTER TABLE notes ADD COLUMN author TEXT;' >"$UP/server/migrations/0002_author.sql"
publish success
sql "INSERT INTO notes VALUES ('kept')"
updater check
runs "$HEAD"
C2=$HEAD
[ "$(sql 'SELECT count(author) + count(text) FROM notes')" = 1 ] || die "the migration did not run"
dump=$(find "$D/backups" -name "*-before-${C2:0:12}.dump")
dc exec -T db pg_restore --list <"$dump" | grep 'TABLE DATA public notes' >/dev/null || die "bad dump $dump"
if updater rollback; then die "rolled back over a migration"; fi
runs "$C2"

step "docker compose up -d keeps the version and restarts nothing"
server=$(id_of server)
dc up -d
[ "$(id_of server)" = "$server" ] || die "compose replaced the server"
same_rest

step "red CI, then a version that crashes: undone"
behave broken
publish failure
updater check
runs "$C2"
publish success
if updater check; then die "a broken version counts as a success"; fi
# cargo's cache mounts must survive from build to build. The first build with
# this one was made in the setup.
uses=$(dc exec -T updater cat /var/lib/candela-updater/logs/build.log | sed -nE 's/^#[0-9]+ [0-9.]+ build ([0-9]+) with this cache$/\1/p')
[ "${uses:-0}" -ge 2 ] || die "the updater's build started with an empty cache mount (build \"$uses\")"
runs "$C2"
message "Candela update undone: ${HEAD:0:12}"
dc exec -T updater cat /var/lib/candela-updater/logs/failed-server.log | grep 'I am broken' >/dev/null || die "no log of the failed server"
same_rest

step "a version that migrates and crashes: stop, then the printed way back"
echo 'ALTER TABLE notes DROP COLUMN author;' >"$UP/server/migrations/0003_drop.sql"
publish success
if updater check; then die "a broken version counts as a success"; fi
message "Candela update needs you: ${HEAD:0:12}"
if updater rollback; then die "rolled back over a migration"; fi
same_rest
# Runs the commands of step 3 of the message exactly as they are printed.
dc exec -T updater cat /var/lib/candela-updater/paused | sed -n '/^3\./,$p' | sed 1d >"$T/way-back"
cat "$T/way-back"
[ "$(wc -l <"$T/way-back")" = 6 ] || die "unexpected steps"
sed -i 's/exec updater/exec -T updater/' "$T/way-back"
(cd "$D" && bash -euo pipefail "$T/way-back" </dev/null)
runs "$C2"
[ "$(sql 'SELECT text FROM notes')" = kept ] || die "the restored data is wrong"
same_rest
updater resume

step "the updater is killed during the build and during the switch"
rm "$UP/server/migrations/0003_drop.sql"
behave slow
sed -i 's/^RUN .*/RUN sleep 5/' "$UP/server/Dockerfile"
publish success
updater check >"$T/check" 2>&1 &
wait_for 20 "deploy of ${HEAD:0:12}, step: prepare"
kill_updater
wait || true
dc up -d updater
wait_for 90 "step: switch"
kill_updater
dc up -d updater
wait_for 60 "Newest on main     ${HEAD:0:12} (running)"
runs "$HEAD"
C4=$HEAD
dc logs updater | grep 'continuing the interrupted deploy' >/dev/null || die "it did not continue"

step "rollback without a migration"
wait_for 20 "possible, to ${C2:0:12}"
updater rollback
runs "$C2"
updater check | grep 'paused' >/dev/null || die "not paused"
updater resume
updater check
runs "$C2"
updater deploy "${C4:0:10}"
runs "$C4"
same_rest

step "changed networks"
# Another definition of a network the database uses: compose leaves it alone.
sed -i 's/internal: true/internal: false/' "$D/docker-compose.override.yml"
behave good
publish success
updater check
runs "$HEAD"
[ "$(docker network inspect -f '{{.Internal}}' candela-e2e_backend)" = true ] || die "the network was recreated"
C5=$HEAD
# A new network: nobody has applied that edit, so no deploy.
sed -i 's/internal: false/internal: true/; s/^networks:/&\n  extra:/; s/\[edge, backend\]/[edge, backend, extra]/' "$D/docker-compose.override.yml"
echo >>"$UP/server/run.sh"
publish success
if updater check; then die "deployed with a network that is not applied"; fi
runs "$C5"
updater status | grep 'a new network that is not applied yet: candela-e2e_extra;' >/dev/null || die "status does not name the network"
sed -i '/^  extra:/d; s/, extra\]/]/' "$D/docker-compose.override.yml"
updater check
runs "$HEAD"
same_rest

step "nothing secret in the log or the messages, and it stops at once"
if dc logs updater 2>&1 | cat - "$WWW/messages" | grep SECRET; then die "a secret leaked"; fi
before=$SECONDS
dc stop updater
[ $((SECONDS - before)) -lt 8 ] || die "the updater does not react to SIGTERM"

step "all good"
