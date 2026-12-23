#!/usr/bin/env bash
# shellcheck disable=SC2016 # single quotes: code for the fakes
#
# Tests of candela-deploy with a pretend docker and curl (tests/fakes) and the
# real git on a local repository.
#
#   deploy/updater/tests/run.sh            all tests
#   deploy/updater/tests/run.sh rollback   tests with "rollback" in the name
#
# Needs bash, git, jq, flock, setsid and pkill. tests/e2e.sh does the same kind
# of thing with a real Docker.
set -uo pipefail

HERE=$(cd "$(dirname "$0")" && pwd)
ROOT=$(cd "$HERE/../../.." && pwd)
SCRIPT=$HERE/../candela-deploy
TMP=$(mktemp -d)
trap 'rm -rf "${TMP:?}"' EXIT
IMG=ghcr.io_lofismusk_candela-server
export GIT_AUTHOR_NAME=t GIT_AUTHOR_EMAIL=t@example.com GIT_COMMITTER_NAME=t GIT_COMMITTER_EMAIL=t@example.com

fail() { printf '    %s\n' "$*"; BAD=1; }

# --- The world of one test --------------------------------------------------

# commit <file> [text]: a commit on main upstream; prints its id.
commit() {
  mkdir -p "$W/up/$(dirname "$1")"
  printf '%s\n' "${2:-$RANDOM$RANDOM}" >>"$W/up/$1"
  git -C "$W/up" add -A && git -C "$W/up" commit -qm "change $1" && git -C "$W/up" rev-parse HEAD
}
ci() { echo "$2" >"$W/ci/$1"; }
breaks() { touch "$W/bad/sha256:$1"; }
migrates() { echo "$2" >"$W/migrates/sha256:$1"; }

new_world() {
  W=$TMP/$1
  mkdir -p "$W"/{bin,images,labels,bad,silent,migrates,fail,ci,state,backups,deploy,up}
  cp "$HERE"/fakes/* "$W/bin/"
  : >"$W/calls"; : >"$W/ntfy"; : >"$W/out"
  echo 0 >"$W/counter"
  echo deployed >"$W/version"
  git -C "$W/up" init -q -b main
  echo a >"$W/up/README.md"
  commit server/migrations/0001_init.sql >/dev/null
  commit server/migrations/0002_more.sql >/dev/null
  commit deploy/Caddyfile >/dev/null
  commit deploy/docker-compose.yml >/dev/null
  C1=$(commit server/src/main.rs)
  cp "$W/up/deploy/"* "$W/deploy/"
  printf 'POSTGRES_PASSWORD=SECRET-db\n' >"$W/deploy/.env"
  jq -n --arg d "$W/deploy" '{"com.docker.compose.project": "candela-app",
    "com.docker.compose.project.working_dir": $d,
    "com.docker.compose.project.config_files": ($d + "/docker-compose.yml")}' >"$W/labels.json"
  # The first version runs, built by an earlier updater.
  echo "sha256:$C1" >"$W/images/${IMG}_deployed"
  echo "$C1" >"$W/labels/sha256:$C1"
  echo "container0 sha256:$C1 running 0 start0" >"$W/server"
  printf '1:true:aa\n2:true:bb\n' >"$W/migrations"
}

# go <arguments>: runs candela-deploy; output in OUT, status in RC.
go() {
  RC=0
  # The outer redirection hides bash's "Killed" when a test kills the updater.
  { env PATH="$W/bin:$PATH" HOSTNAME=updater1 TMPDIR="$W" \
    CANDELA_UPDATER_STATE_DIR="$W/state" CANDELA_UPDATER_BACKUP_MOUNT="$W/backups" \
    CANDELA_UPDATER_GIT_URL="$W/up" CANDELA_UPDATER_API_URL=https://api.example.com/repos/x/y \
    CANDELA_UPDATER_NTFY_URL=https://ntfy.example.com/SECRET-topic CANDELA_UPDATER_NTFY_TOKEN='SECRET-tok"en' \
    CANDELA_UPDATER_HEALTH_TIMEOUT=1 "${EXTRA[@]}" \
    setsid --wait "$SCRIPT" "$@" >"$W/last" 2>&1 || RC=$?; } 2>/dev/null
  OUT=$(cat "$W/last")
  cat "$W/last" >>"$W/out"
}
# loop <n>: the background loop for n polls.
loop() { echo "$1" >"$W/polls"; go loop; }

state() { jq -r "$1 // empty" "$W/state/state.json"; }
running() { cut -d ' ' -f 2 "$W/server" | sed 's/^sha256://'; }
called() { grep -c -- "$1" "$W/calls"; }
dumps() { find "$W/backups" -name 'candela-updater-*.dump' | wc -l; }

runs() { [ "$(running)" = "$1" ] || fail "runs $(running), expected $1"; }
says() { grep -qF -- "$1" <<<"$OUT" || fail "output lacks: $1"; }
silent_about() { ! grep -qF -- "$1" <<<"$OUT" || fail "output has: $1"; }
notified() { grep -qF -- "$1" "$W/ntfy" || fail "no notification: $1"; }
notifications() { [ "$(grep -c '^\[' "$W/ntfy")" = "$1" ] || fail "$(grep -c '^\[' "$W/ntfy") notifications, expected $1"; }
times() { [ "$(called "$2")" = "$1" ] || fail "$(called "$2") calls of \"$2\", expected $1"; }
ok() { [ "$RC" = 0 ] || fail "exit status $RC, expected 0"; }
not_ok() { [ "$RC" != 0 ] || fail "exit status 0, expected an error"; }
is() { [ "$1" = "$2" ] || fail "is \"$1\", expected \"$2\""; }
paused() { [ -e "$W/state/paused" ] || fail "not paused"; }
not_paused() { [ ! -e "$W/state/paused" ] || fail "paused"; }
live_tag() { is "$(cat "$W/images/${IMG}_deployed")" "sha256:$1"; }

# After every test: secrets stay out of the log, the messages and the command
# lines, nothing but `server` is touched, and nothing is left half done.
always() {
  if grep -q SECRET "$W/out" "$W/ntfy" "$W/calls"; then
    fail "a secret leaked: $(grep -h SECRET "$W/out" "$W/ntfy" "$W/calls" | head -n 3)"
  fi
  if grep -vqE -- '--no-deps .*--pull never .*server$' <<<"$(grep -E 'compose .* up ' "$W/calls" || echo '--no-deps --pull never server')"; then
    fail "compose up without its limits"
  fi
  if grep -qE 'system prune|image prune|volume|compose .* (down|rm|stop|restart|pull)( |$)' "$W/calls"; then fail "a forbidden docker call"; fi
  if grep -q 'build .*--no-cache' "$W/calls"; then fail "a build that empties cargo's cache mounts"; fi
  if [ -n "$(find "$W/backups" -name '.*.tmp')" ]; then fail "a temporary dump is left"; fi
  if [ -e "$W/state/job.json" ]; then fail "job.json is left"; fi
}

# --- Tests ------------------------------------------------------------------

t_green_ci_deploys() {
  local c2; c2=$(commit server/src/main.rs); ci "$c2" success
  loop 3
  runs "$c2"; live_tag "$c2"
  is "$(dumps)" 1
  is "$(state .previous.commit)" "$C1"
  notified "[low] Candela updated: Now running ${c2:0:12} (change server/src/main.rs), before: ${C1:0:12}."
  notifications 1
  times 1 'curl .*check-runs'
  times 1 'buildx build'
  times 1 "buildx build .*--build-arg CANDELA_COMMIT=$c2 "
  # The dump comes after the build and before the switch.
  is "$(grep -nE 'buildx build|pg_dump|up -d --no-deps --no-build' "$W/calls" | sed -E 's/.*(buildx build|pg_dump|up -d).*/\1/' | paste -sd,)" 'buildx build,pg_dump,up -d'
}

t_new_commit_polls_only_ask_git() {
  loop 4
  runs "$C1"
  times 0 curl
  times 4 'git ls-remote'
  says "up to date: ${C1:0:12}"
  is "$(grep -c 'up to date' <<<"$OUT")" 1
}

t_pending_ci_waits() {
  local c2 s; c2=$(commit crates/a.rs)
  for s in pending missing half foreign; do
    ci "$c2" "$s"
    go check; ok; runs "$C1"; says "waiting for CI of ${c2:0:12}"
  done
  notifications 0
  # The loop does not ask GitHub at every poll.
  : >"$W/calls"; loop 3; times 0 curl
  ci "$c2" success; go check; ok; runs "$c2"
}

t_failed_ci_skips_and_notifies_once() {
  local c2 c3; c2=$(commit crates/a.rs); ci "$c2" failed
  loop 3
  runs "$C1"; says "CI failed: Rust (fmt, clippy, test): failure"
  go check; go check
  runs "$C1"; notifications 1; notified "CI failed for ${c2:0:12}"
  times 0 'buildx build'
  # Someone runs the failed job again.
  ci "$c2" rerun; go check; ok; runs "$c2"
  c3=$(commit crates/a.rs); ci "$c3" success; go check; runs "$c3"
}

t_docs_only_change_is_skipped() {
  local c2 c3; c2=$(commit docs/guide.md); ci "$c2" success
  loop 2
  runs "$C1"; says "changes nothing in the image"
  times 0 curl; times 0 'buildx build'; notifications 0
  # The comparison is with what runs, not with the last commit seen.
  c3=$(commit server/src/main.rs); commit docs/guide.md >/dev/null
  c3=$(git -C "$W/up" rev-parse HEAD); ci "$c3" success
  go check; ok; runs "$c3"
}

t_stack_files_are_reported_not_applied() {
  local c2 before; before=$(cat "$W/deploy/Caddyfile")
  c2=$(commit deploy/Caddyfile new); commit deploy/updater/tests/x >/dev/null
  loop 2; loop 1
  runs "$C1"; is "$(cat "$W/deploy/Caddyfile")" "$before"
  notified "Changed on main and not applied automatically: deploy/Caddyfile ."; notifications 1
  go status; says "Update by hand     deploy/Caddyfile"
  cp "$W/up/deploy/Caddyfile" "$W/deploy/"
  go status; silent_about "Update by hand"
}

t_unknown_running_version_is_replaced() {
  local c2; c2=$(commit server/src/main.rs); ci "$c2" success
  rm "$W/labels/sha256:$C1"
  go check; ok
  says "the server runs an unknown commit"
  runs "$c2"
  is "$(state .previous.commit)" ""
  # The image that ran before has a tag of ours now.
  is "$(cat "$W/images/${IMG}_adopted-${C1:0:12}")" "sha256:$C1"
}

t_build_failure() {
  local c2 c3; c2=$(commit server/src/main.rs); ci "$c2" success; touch "$W/fail/build"
  loop 3
  runs "$C1"; live_tag "$C1"
  says "could not compile"; notified "${c2:0:12}: the image build failed"; notifications 1
  times 1 'buildx build'; times 0 pg_dump; not_paused
  rm "$W/fail/build"
  loop 2; runs "$C1"
  go deploy "$c2"; ok; runs "$c2"; is "$(state .failed.commit)" ""
  touch "$W/fail/build"; c3=$(commit server/src/main.rs); ci "$c3" success; go check; not_ok
  rm "$W/fail/build"; c3=$(commit server/src/main.rs); ci "$c3" success; go check; ok; runs "$c3"
}

t_no_valid_dump_no_deploy() {
  local c2 f
  for f in dump empty_dump list cut_dump; do
    c2=$(commit server/src/main.rs); ci "$c2" success; touch "$W/fail/$f"
    go check; not_ok
    runs "$C1"; live_tag "$C1"; notified "${c2:0:12}: no valid database dump"
    rm "$W/fail/$f"
  done
  notified "pg_dump failed"; notified "pg_dump wrote an empty file"
  notified "pg_restore --list cannot read the dump"; notified "the dump is damaged or incomplete"
  is "$(dumps)" 0; times 0 'up -d --no-deps --no-build'
}

t_bad_version_is_undone() {
  local c2 c3; c2=$(commit server/src/main.rs); ci "$c2" success; breaks "$c2"
  loop 3
  runs "$C1"; live_tag "$C1"; not_paused
  notified "[high] Candela update undone: ${c2:0:12} did not work"; notifications 1
  is "$(state .failed.commit)" "$c2"; is "$(state .previous.commit)" ""
  grep -q SECRET-link "$W/state/logs/failed-server.log" || fail "the log of the failed server is not kept"
  # Documentation on top changes nothing about it.
  c3=$(commit docs/x.md); ci "$c3" success; go check; ok; runs "$C1"; says "same server and web app"
  c3=$(commit server/src/main.rs); ci "$c3" success; go check; ok; runs "$c3"
}

t_silent_server_is_undone() {
  # Runs, never crashes, does not answer: the timeout decides.
  local c2; c2=$(commit server/src/main.rs); ci "$c2" success; touch "$W/silent/sha256:$c2"
  go check; not_ok
  runs "$C1"; notified "/healthz does not answer"
}

t_answers_once_then_fails_is_undone() {
  # The first health check is fine. Then, within the settle time, the server
  # crashes, or restarts and answers again, or stops answering.
  local c2 how
  for how in 'echo "$c $i restarting 1 $s" >"$W/server"' \
    'echo "$c $i running $((n + 1)) again$n" >"$W/server"' \
    'touch "$W/silent/$i"'; do
    c2=$(commit server/src/main.rs); ci "$c2" success; : >"$W/ntfy"; rm -f "$W/settled"
    printf '#!/bin/bash\nW=%s\nread -r c i _ n s <"$W/server"\n[ "$i" = sha256:%s ] || exit 0\ntouch "$W/settled"\n%s\n' \
      "$W" "$c2" "$how" >"$W/during_settle"
    chmod +x "$W/during_settle"
    go check; not_ok
    [ -e "$W/settled" ] || fail "the first health check was not fine: $how"
    runs "$C1"; live_tag "$C1"; is "$(cut -d ' ' -f 3 "$W/server")" running; not_paused
    is "$(state .failed.commit)" "$c2"
    notified "Candela update undone: ${c2:0:12} did not work"; notifications 1
  done
}

t_bad_version_with_migration_stops() {
  local c2 c3 dump; commit server/migrations/0003_new.sql >/dev/null; c2=$(commit server/src/main.rs)
  ci "$c2" success; breaks "$c2"; migrates "$c2" 3:true:cc
  loop 3
  runs "$c2"; live_tag "$c2"; paused
  dump=$(basename "$(find "$W/backups" -name '*.dump')")
  notified "[urgent] Candela update needs you: ${c2:0:12} does not work"
  notified "It had already changed the database, and ${C1:0:12} cannot start on a newer database"
  notified "cat $W/backups/$dump | docker compose exec -T db pg_restore"
  notifications 1; times 1 'up -d --no-deps --no-build'
  times 0 'pg_restore -U'
  go rollback; not_ok; says "the database was migrated since ${C1:0:12} ran"; runs "$c2"
  # The way back from the message: after the restore, rollback works.
  printf '1:true:aa\n2:true:bb\n' >"$W/migrations"
  go rollback; ok; runs "$C1"; paused
  go resume; ok; loop 2; runs "$C1"; says "failed before (rolled back by hand)"
  # The way forward: a fix.
  c3=$(commit server/src/main.rs); ci "$c3" success; go check; ok; runs "$c3"
}

t_fix_after_migration() {
  local c2 c3; commit server/migrations/0003_new.sql >/dev/null; c2=$(commit server/src/main.rs)
  ci "$c2" success; breaks "$c2"; migrates "$c2" 3:true:cc
  go check; paused
  c3=$(commit server/src/main.rs); ci "$c3" success
  loop 2; runs "$c2"
  go deploy "$c3"; ok; runs "$c3"; paused; says "still paused"
  go resume; ok; not_paused
  # The version to go back to is still the last one that worked, and still blocked.
  is "$(state .previous.commit)" "$C1"; go rollback; not_ok
}

t_unreadable_database_after_failure_stops() {
  local c2; c2=$(commit server/src/main.rs); ci "$c2" success; breaks "$c2"
  sed -i 's|^  stop) |  stop) touch "$W/fail/sql"; |' "$W/bin/docker"
  go check; not_ok; paused; notified "The database does not answer, so it may have been changed"
}

t_compose_failure_before_the_switch() {
  # compose fails without touching the old container: no restart, tag back.
  local c2; c2=$(commit server/src/main.rs); ci "$c2" success; touch "$W/fail/up"
  go check; not_ok
  runs "$C1"; live_tag "$C1"; is "$(cut -d ' ' -f 1 "$W/server")" container0
  notified "Candela update undone"; not_paused; times 0 'docker stop'
}

t_old_version_does_not_come_back_either() {
  local c2; c2=$(commit server/src/main.rs); ci "$c2" success; breaks "$c2"; breaks "$C1"
  go check; not_ok; paused; notified "[urgent] Candela is down"; live_tag "$C1"
}

t_broken_before_and_after() {
  # The version that ran was broken already: no point in going back to it.
  local c2 c3; c2=$(commit server/src/main.rs); ci "$c2" success; breaks "$c2"
  echo "container0 sha256:$C1 restarting 9 start0" >"$W/server"
  go check; not_ok; runs "$c2"; paused; notified "There is no working earlier version"; is "$(state .previous.commit)" ""
  c3=$(commit server/src/main.rs); ci "$c3" success
  go deploy main; ok; runs "$c3"; is "$(state .previous.commit)" ""
}

t_rollback() {
  local c2 c3; c2=$(commit server/src/main.rs); ci "$c2" success; go check; runs "$c2"
  go status; says "Rollback           possible, to ${C1:0:12}"
  go rollback; ok
  runs "$C1"; live_tag "$C1"; paused; is "$(dumps)" 2; notified "Candela rolled back"
  times 1 'buildx build'
  loop 2; runs "$C1"
  go rollback; not_ok; says "no earlier version is recorded"
  go resume; loop 2; runs "$C1"
  c3=$(commit server/src/main.rs); ci "$c3" success; go check; runs "$c3"
}

t_rollback_refused_after_migration() {
  local c2; commit server/migrations/0003_new.sql >/dev/null; c2=$(commit server/src/main.rs)
  ci "$c2" success; migrates "$c2" 3:true:cc
  go check; ok; runs "$c2"
  go status; says "not possible: the database was migrated"
  : >"$W/calls"; go rollback; not_ok; says "cannot roll back"; runs "$c2"; not_paused
  times 0 pg_dump; times 0 'docker tag'
  # The same through `deploy`.
  ci "$C1" success; go deploy "$C1"; not_ok; says "migrations this commit does not know (3)"; runs "$c2"
}

t_rollback_without_dump() {
  local c2; c2=$(commit server/src/main.rs); ci "$c2" success; go check
  touch "$W/fail/dump"; go rollback; not_ok; runs "$c2"; not_paused; says "--no-dump"
  go rollback --no-dump; ok; runs "$C1"
}

t_failed_rollback_returns() {
  local c2; c2=$(commit server/src/main.rs); ci "$c2" success; go check; breaks "$C1"
  go rollback; not_ok; runs "$c2"; live_tag "$c2"; paused; notified "Candela rollback failed"
}

t_pause_and_resume() {
  local c2; c2=$(commit server/src/main.rs); ci "$c2" success
  go pause; ok; loop 3; runs "$C1"; times 0 'git ls-remote'; is "$(grep -c 'paused;' <<<"$OUT")" 1
  go status; says "paused: paused by hand"
  go resume; ok; loop 1; runs "$c2"
}

t_pause_during_a_build() {
  local c2; c2=$(commit server/src/main.rs); ci "$c2" success
  printf '#!/bin/sh\necho by hand >"%s/state/paused"\n' "$W" >"$W/during_build"; chmod +x "$W/during_build"
  go check; runs "$C1"; says "paused during the build"; times 0 pg_dump
  rm "$W/during_build"; go resume; go check; runs "$c2"; times 1 'buildx build'
}

t_deploy_command() {
  local c2 c3 other; c2=$(commit server/src/main.rs); c3=$(commit server/src/main.rs)
  ci "$c2" success; ci "$c3" failed
  go deploy "${c3:0:9}"; not_ok; says "CI is not green"; runs "$C1"
  go deploy --force "${c3:0:9}"; ok; says "warning: CI is not green"; runs "$c3"; not_paused
  go deploy "$c3"; ok; says "already running"
  # An older commit would be replaced by the next poll: pause.
  go deploy "$c2"; ok; runs "$c2"; paused
  other=$(git -C "$W/up" commit-tree -m other "main^{tree}")
  go deploy "$other"; not_ok; says "not a commit on main"
  git -C "$W/up" branch side "$other"; git -C "$W/state/src" fetch -q "$W/up" side
  go deploy "$other"; not_ok; says "is not on main"
  go deploy 'main; rm'; not_ok; go deploy; not_ok
  go deploy main; not_ok; says "CI is not green"
}

t_first_version_without_a_server() {
  : >"$W/server"; rm "$W/migrations" "$W/images/${IMG}_deployed"; ci "$C1" success
  touch "$W/fail/network"   # nothing has created the server's networks yet
  loop 2; says "there is no server container"; times 0 'buildx build'
  go deploy main; ok; runs "$C1"; is "$(dumps)" 1
  go rollback; not_ok
}

t_first_version_fails() {
  : >"$W/server"; rm "$W/migrations"; ci "$C1" success; breaks "$C1"
  go deploy main; not_ok; paused; notified "There is no working earlier version"
}

t_stopped_server_stays_stopped() {
  local c2; c2=$(commit server/src/main.rs); ci "$c2" success
  echo "container0 sha256:$C1 exited 0 start0" >"$W/server"
  loop 2; runs "$C1"; says "the server is stopped"; times 0 'buildx build'
}

t_restart_during_the_build() {
  local c2; c2=$(commit server/src/main.rs); ci "$c2" success
  echo 'buildx build' >"$W/kill_at"; go check; not_ok; runs "$C1"
  go status; says "deploy of ${c2:0:12}, step: prepare"
  loop 1; says "interrupted before it changed anything"; runs "$c2"
  # Not for ever.
  c2=$(commit server/src/main.rs); ci "$c2" success
  for _ in 1 2 3; do echo 'buildx build' >"$W/kill_at"; go check; done
  go check; notified "${c2:0:12}: interrupted 3 times"; : >"$W/calls"; loop 2; times 0 'buildx build'
}

t_restart_during_the_dump() {
  local c2; c2=$(commit server/src/main.rs); ci "$c2" success
  echo 'pg_restore --list' >"$W/kill_at"; go check; not_ok
  is "$(find "$W/backups" -name '.*.tmp' | wc -l)" 1
  loop 1; runs "$c2"; is "$(dumps)" 1; times 1 'buildx build'
}

t_restart_during_the_switch() {
  local c2; c2=$(commit server/src/main.rs); ci "$c2" success
  echo 'up -d --no-deps --no-build' >"$W/kill_at"; go check; not_ok; runs "$C1"; live_tag "$c2"
  loop 1; says "continuing the interrupted deploy"; runs "$c2"; is "$(state .previous.commit)" "$C1"
}

t_restart_after_the_switch() {
  local c2; c2=$(commit server/src/main.rs); ci "$c2" success
  # Dies at the first health check of the new container.
  echo 'container:container1 ' >"$W/kill_at"; go check; not_ok; runs "$c2"
  loop 1; runs "$c2"; is "$(cut -d ' ' -f 1 "$W/server")" container1; notifications 1
}

t_restart_while_undoing() {
  local c2; c2=$(commit server/src/main.rs); ci "$c2" success; breaks "$c2"
  echo 'stop container1' >"$W/kill_at"; go check; not_ok; runs "$c2"
  loop 1; says "step: failed"; runs "$C1"; notifications 1; not_paused
  c2=$(commit server/src/main.rs); ci "$c2" success; breaks "$c2"
  echo "tag sha256:$C1 ghcr.io/lofismusk/candela-server:deployed" >"$W/kill_at"
  go check; not_ok; loop 1; says "step: revert"; runs "$C1"; live_tag "$C1"
}

t_restart_mid_deploy_while_paused_still_finishes() {
  local c2; c2=$(commit server/src/main.rs); ci "$c2" success
  echo 'up -d --no-deps --no-build' >"$W/kill_at"; go check; go pause; says "past the point"
  loop 1; runs "$c2"; paused
}

t_one_lock() {
  local c2; c2=$(commit server/src/main.rs); ci "$c2" success
  mkdir -p "$W/state"; (flock 9; exec sleep 20) 9>"$W/state/lock" & local holder=$!
  while flock -n "$W/state/lock" true; do sleep 0.05; done
  sed 's/flock -w 15/flock -w 1/' "$SCRIPT" >"$W/candela-deploy"; chmod +x "$W/candela-deploy"
  local SCRIPT=$W/candela-deploy
  go check; not_ok; says "a deploy is in progress"
  go rollback; not_ok; go pause; ok; go status; ok
  loop 1; runs "$C1"
  kill "$holder"; wait "$holder" 2>/dev/null
}

t_keeps_only_its_own_newest_dumps() {
  local c; EXTRA=(CANDELA_UPDATER_KEEP_DUMPS=2)
  echo mine >"$W/backups/backup-pre-0016.dump"; echo mine >"$W/backups/candela-updater-20200101T000000Z-before-abcdef012345.dump"
  # Dumps are named by the second.
  printf '#!/bin/bash\nif [ "$*" = "-u +%%Y%%m%%dT%%H%%M%%SZ" ]; then n=$(($(cat "%s/clock") + 1)); echo $n >"%s/clock"; echo "20260101T00000${n}Z"; else exec /usr/bin/env -i PATH=/usr/bin:/bin date "$@"; fi\n' "$W" "$W" >"$W/bin/date"
  chmod +x "$W/bin/date"; echo 0 >"$W/clock"
  for _ in 1 2 3 4; do c=$(commit server/src/main.rs); ci "$c" success; go check; ok; done
  is "$(find "$W/backups" -name '*.dump' -printf '%f\n' | sort | cut -c 1-32 | paste -sd,)" \
    'backup-pre-0016.dump,candela-updater-20200101T000000Z,candela-updater-20260101T000003Z,candela-updater-20260101T000004Z'
}

t_foreign_names_in_the_dump_list_survive() {
  local c; EXTRA=(CANDELA_UPDATER_KEEP_DUMPS=1)
  c=$(commit server/src/main.rs); ci "$c" success; go check; ok
  echo mine >"$W/backups/backup-pre-0016.dump"
  jq '.dumps = ["backup-pre-0016.dump", "../deploy/Caddyfile"] + .dumps' "$W/state/state.json" >"$W/s"; cp "$W/s" "$W/state/state.json"
  c=$(commit server/src/main.rs); ci "$c" success; go check; ok; runs "$c"
  [ -e "$W/backups/backup-pre-0016.dump" ] || fail "removed a foreign dump"
  [ -e "$W/deploy/Caddyfile" ] || fail "removed a file outside the backups"
}

t_keeps_the_last_images() {
  local c; EXTRA=(CANDELA_UPDATER_KEEP_IMAGES=1)
  echo sha256:x >"$W/images/${IMG}_edge"
  for _ in 1 2 3 4; do c=$(commit server/src/main.rs); ci "$c" success; go check; ok; done
  # deployed, someone else's edge, the running and the previous build.
  is "$(find "$W/images" -type f | wc -l)" 4; [ -e "$W/images/${IMG}_edge" ] || fail "removed a foreign image"
  times 0 'buildx prune'
  EXTRA+=(CANDELA_UPDATER_BUILD_CACHE_MAX=20GB); c=$(commit server/src/main.rs); ci "$c" success; go check
  times 1 'buildx prune --force --max-used-space 20GB'
}

t_problems_are_reported_once_and_do_not_mark_commits() {
  local c2 f; c2=$(commit server/src/main.rs); ci "$c2" success
  for f in config git network db docker; do
    : >"$W/ntfy"; touch "$W/fail/$f"
    loop 14; runs "$C1"; is "$(grep -c 'problem:' <<<"$OUT")" 1
    [ "$f" = docker ] || go status
    notifications 1; notified "Candela updates are not working"
    rm "$W/fail/$f"
  done
  echo latest >"$W/version"; go check; not_ok; says 'the server uses the tag "latest"'; echo deployed >"$W/version"
  mv "$W/deploy/.env" "$W/env"; go check; not_ok; says "cannot read $W/deploy/.env"; mv "$W/env" "$W/deploy/.env"
  jq '."com.docker.compose.project.config_files" = "/elsewhere/docker-compose.yml"' "$W/labels.json" >"$W/l"; cp "$W/labels.json" "$W/l2"; cp "$W/l" "$W/labels.json"
  go check; not_ok; says "set CANDELA_DEPLOY_DIR="; cp "$W/l2" "$W/labels.json"
  go check; ok; runs "$c2"; is "$(state .problem.text)" ""
}

t_compose_files() {
  local c2; c2=$(commit server/src/main.rs); ci "$c2" success
  touch "$W/deploy/docker-compose.override.yml" "$W/deploy/extra.yml"
  go check; ok
  # Default names: compose finds the files, the override too.
  times 0 'compose .* -f '; [ "$(called "compose --project-name candela-app --project-directory $W/deploy ")" -gt 0 ] || fail "project name or directory"
  jq --arg d "$W/deploy" '."com.docker.compose.project.config_files" = ($d + "/docker-compose.yml," + $d + "/extra.yml")' "$W/labels.json" >"$W/l"; cp "$W/l" "$W/labels.json"
  : >"$W/calls"; go status
  [ "$(called "-f $W/deploy/docker-compose.yml -f $W/deploy/extra.yml config")" = 1 ] || fail "-f files are not passed on"
}

t_github_limit_and_outage() {
  local c2; c2=$(commit server/src/main.rs); ci "$c2" limit
  loop 4; runs "$C1"; times 1 'curl .*check-runs'
  go deploy "$c2"; not_ok; says "request limit is used up"; times 1 'curl .*check-runs'
  jq 'del(.api_retry_at)' "$W/state/state.json" >"$W/s"; cp "$W/s" "$W/state/state.json"
  ci "$c2" down; go check; not_ok; says "GitHub did not answer"; notifications 0
  ci "$c2" success; go check; ok; runs "$c2"
}

t_ntfy() {
  local c2; c2=$(commit server/src/main.rs); ci "$c2" success; go check
  is "$(cat "$W/ntfy.config")" "$(printf 'url = "https://ntfy.example.com/SECRET-topic"\nheader = "Authorization: Bearer SECRET-tok\\"en"')"
  # A dead ntfy server does not matter, an unset one is not called.
  touch "$W/fail/ntfy"; c2=$(commit server/src/main.rs); ci "$c2" success; go check; ok; runs "$c2"; says "could not be sent"
  EXTRA=(CANDELA_UPDATER_NTFY_URL=); : >"$W/calls"; c2=$(commit server/src/main.rs); ci "$c2" success; go check; ok; runs "$c2"
  times 0 'curl .*--config'
}

t_clean_checkout() {
  local c2; c2=$(commit server/src/main.rs); ci "$c2" success; go check
  touch "$W/state/src/server/stray.rs"; echo x >>"$W/state/src/server/src/main.rs"
  c2=$(commit crates/a.rs); ci "$c2" success; go check; runs "$c2"
  [ ! -e "$W/state/src/server/stray.rs" ] || fail "stray file in the build"
  is "$(git -C "$W/state/src" status --porcelain)" ""
  is "$(stat -c %a "$W/state/src/server/src/main.rs")" 644
  is "$(stat -c %a "$(find "$W/backups" -name '*.dump' | head -n 1)")" 600
  # A damaged checkout is cloned again.
  rm -rf "$W/state/src/.git/objects"; c2=$(commit crates/a.rs); ci "$c2" success; go check; ok; runs "$c2"
}

t_damaged_state_file() {
  local c2; go check; echo '{"curr' >"$W/state/state.json"
  c2=$(commit server/src/main.rs); ci "$c2" success; go check; ok; runs "$c2"
}

t_bad_settings() {
  EXTRA=(CANDELA_UPDATER_INTERVAL=5); go loop; not_ok; says "at least 60"
  EXTRA=(CANDELA_UPDATER_KEEP_DUMPS=0); go status; not_ok
  EXTRA=(); go nonsense; is "$RC" 2; go help; ok
}

t_image_paths_match_docker_yml() {
  local ours theirs
  ours=$(sed -n 's/^IMAGE_PATHS=(\(.*\))$/\1/p' "$SCRIPT" | tr ' ' '\n' | sort)
  theirs=$(sed -n '/^    paths:/,/^  [a-z]/s/^      - "\(.*\)"$/\1/p' "$ROOT/.github/workflows/docker.yml" |
    grep -vx '.github/workflows/docker.yml' | sed 's|/\*\*$||' | sort)
  [ -n "$theirs" ] || fail "no paths found in docker.yml"
  is "$ours" "$theirs"
}

t_dockerfile_keeps_cargos_cache_usable() {
  # The updater counts on server/Dockerfile here; the reasons are at its top.
  local builds line
  builds=$(sed -e ':a' -e '/\\$/{N;s/\\\n//;ba' -e '}' "$ROOT/server/Dockerfile" | grep '^RUN .*cargo build ')
  is "$(wc -l <<<"$builds")" 2
  while read -r line; do
    [[ $line =~ 'target=/src/target '.*'cargo clean --workspace --release '.*'&& cargo build --release ' ]] || fail "stale code possible: $line"
    # For the same target; without --target, clean and build mean the host's.
    is "$(grep -o -- '--target [a-z0-9-]*' <<<"${line%%&& cargo build*}")" "$(grep -o -- '--target [a-z0-9-]*' <<<"${line#*&& cargo build}" | grep -v -- '--target web')"
  done <<<"$builds"
  # Four cache mounts, none shared by the two builds, the server's one per architecture.
  is "$(grep -o 'type=cache,id=[^,]*' <<<"$builds" | sort -u | wc -l)" 4
  is "$(grep -o 'type=cache' <<<"$builds" | wc -l)" 4
  is "$(grep -o 'id=[^,]*-$TARGETARCH,' <<<"$builds" | wc -l)" 2
}

t_default_checks_match_ci_yml() {
  local name
  while read -r name; do
    grep -qxF "    name: $name" "$ROOT/.github/workflows/ci.yml" || fail "ci.yml has no job \"$name\""
  done < <(sed -n 's/^CHECKS=${CANDELA_UPDATER_CHECKS:-\(.*\)}$/\1/p' "$SCRIPT" | tr '|' '\n')
}

# --- Runner -----------------------------------------------------------------

# Every test has a world of its own, so they run side by side.
one() {
  BAD=0 EXTRA=() RC=0 OUT=''
  new_world "$1"
  "t_$1"
  always
  if [ "$BAD" = 0 ]; then
    echo "ok   $1"
  else
    echo "FAIL $1"
    tail -n 25 "$W/out" | sed 's/^/      | /'
  fi
}

jobs=$(nproc)
[ "$jobs" -le 16 ] || jobs=16
names=()
for t in $(declare -F | sed -n 's/^declare -f t_//p'); do
  [[ $t == *"${1:-}"* ]] || continue
  names+=("$t")
  while [ "$(jobs -rp | wc -l)" -ge "$jobs" ]; do wait -n; done
  one "$t" >"$TMP/$t.result" 2>&1 &
done
wait
failed=0
for t in "${names[@]}"; do
  cat "$TMP/$t.result"
  grep -qx "ok   $t" "$TMP/$t.result" || failed=$((failed + 1))
done
echo "${#names[@]} tests, $failed failed"
[ "$failed" = 0 ] && [ "${#names[@]}" -gt 0 ]
