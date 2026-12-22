#!/usr/bin/env bash
# SPDX-License-Identifier: MIT OR Apache-2.0
# SPDX-FileCopyrightText: The vcon-server contributors
# Runs the scale harness against a fresh server: makes a data directory, a
# master key, a CA and a server certificate, a tenant and a key, starts
# `serve`, runs `vcon-scale run`, and deletes every file it made, the stored
# vCons included, whatever the outcome.
#
#   scripts/scale-run.sh SERVER SCALE COUNT OUT [PARENT] [-- vcon-scale flags]
#
# SERVER and SCALE are the two binaries, COUNT the vCons to store, OUT the
# result file. The work directory is made under PARENT (default: the
# system's temporary directory); on a shared host, name a directory on the
# disk the numbers are meant for. SCALE_LABEL names the run (default
# "run"); SCALE_DISK states the disk (default: read with lsblk). Flags after
# `--` go to vcon-scale as they are (--concurrency, --reads, --seed,
# --mix, --max-load, --list-pages). See website/content/docs/scale.md.
#
# SCALE_NEIGHBOR_WRITERS=N makes a second tenant, `neighbor`, and runs N
# writers in it for the whole run (contend_writes.py --rated: a 429 waits
# its Retry-After), their summary in OUT with `.json` replaced by
# `-neighbor.json`; SCALE_NEIGHBOR_RATE=R (a number or none) sets that
# tenant's own rate with `vcon-server tenant limits`, and the measured
# tenant keeps the server's: the noisy-neighbor run of
# website/content/docs/scale.md.
# SCALE_WRITERS=N also runs N writers (scripts/contend_writes.py) for the
# whole of vcon-scale's run: each stores a vCon of its own in the same
# tenant and replaces it until vcon-scale ends, so reads are measured while
# the tenant is written. Their summary goes to OUT with `.json` replaced by
# `-writes.json`; a writer that failed fails the run. SCALE_CATALOG=FILE
# adds FILE's text to the end of the server's configuration (for example
# a `[catalog]` and a `[storage]` section for PostgreSQL and S3, whose
# database the caller has migrated, or a `[key_wrap]` table with
# `max_open_tenants`). SCALE_TENANTS=N (default 1) stores into N tenants, one
# key each, vCon i into tenant i mod N; the writers write the first.
# SCALE_ACTIVE=K (default N, at most N) stores only into the first K: the
# others are made and opened at start, and take no request.
# SCALE_PREPARE=DIR makes the tenants, their keys and the master key in DIR
# (new, left read-only) and ends without serving; each run makes its own
# certificates;
# SCALE_PREPARED=DIR then runs on a copy of them, making nothing: its
# tenants are the preparation's, SCALE_ACTIVE takes its first key files.
# Runs compared against each other use the same preparation.
#
# The run explains itself beside OUT: vcon-scale writes `-series.jsonl` in
# place of `.json` (each failed request with its time, and the rate and
# latencies of each minute), and this script writes the server's lines,
# its request lines left out, to `-server.log`, with how long each job
# held the tenants' catalogs each minute (log.catalog_holds). SCALE_HOLDS=0
# leaves that setting out: for a server that does not know it, and for the
# performance gate. SCALE_PURGE_INTERVAL=N sets the server's purge_interval,
# in seconds.
#
# SCALE_SERVE_WRAP=FILE starts `serve` as `FILE SERVER serve ...`, for
# example scripts/perf-serve.sh, which runs it under valgrind for the
# performance gate (scripts/perf_gate.py). SCALE_START_SECONDS (default
# 600) bounds the wait for the server to say where it listens, which grows
# with the tenants it opens at start and under a wrapper.
set -euo pipefail

[ "$#" -ge 4 ] || { echo "usage: $0 SERVER SCALE COUNT OUT [PARENT] [-- flags]" >&2; exit 2; }
writers="${SCALE_WRITERS:-0}"
case "$writers" in
  '' | *[!0-9]*) echo "scale-run: SCALE_WRITERS must be a number of writers, not \"$writers\"" >&2; exit 2 ;;
esac
wrap="${SCALE_SERVE_WRAP:-}"
if [ -n "$wrap" ] && [ ! -x "$wrap" ]; then
  echo "scale-run: SCALE_SERVE_WRAP names $wrap, which cannot be run" >&2
  exit 2
fi
prepare="${SCALE_PREPARE:-}"
prepared="${SCALE_PREPARED:-}"
if [ -n "$prepare" ] && [ -n "$prepared" ]; then
  echo "scale-run: SCALE_PREPARE makes a preparation and SCALE_PREPARED runs one: set one of them" >&2
  exit 2
fi
if [ -n "$prepare" ] && [ -e "$prepare" ]; then
  echo "scale-run: SCALE_PREPARE names $prepare, which exists: name a new directory" >&2
  exit 2
fi
if [ -n "$prepared" ]; then
  if [ ! -d "$prepared/data" ] || [ ! -r "$prepared/master.key" ] || [ ! -d "$prepared/keys" ]; then
    echo "scale-run: SCALE_PREPARED names $prepared, which holds no preparation (data, master.key, keys)" >&2
    exit 2
  fi
  # A preparation's tenants are its key files, one a tenant.
  made_tenants=$(find "$prepared/keys" -maxdepth 1 -name '*.key' | wc -l)
  if [ -n "${SCALE_TENANTS:-}" ] && [ "$SCALE_TENANTS" != "$made_tenants" ]; then
    echo "scale-run: SCALE_TENANTS is $SCALE_TENANTS, and the preparation in $prepared has $made_tenants tenants" >&2
    exit 2
  fi
  SCALE_TENANTS=$made_tenants
fi
tenants="${SCALE_TENANTS:-1}"
case "$tenants" in
  '' | *[!0-9]* | 0) echo "scale-run: SCALE_TENANTS must be a number of tenants above 0, not \"$tenants\"" >&2; exit 2 ;;
esac
active="${SCALE_ACTIVE:-$tenants}"
case "$active" in
  '' | *[!0-9]* | 0) echo "scale-run: SCALE_ACTIVE must be a number of tenants above 0, not \"$active\"" >&2; exit 2 ;;
esac
if [ "$active" -gt "$tenants" ]; then
  echo "scale-run: SCALE_ACTIVE ($active) must not be more than SCALE_TENANTS ($tenants)" >&2
  exit 2
fi
# A preparation makes every tenant's key, so any SCALE_ACTIVE can run it.
[ -z "$prepare" ] || active=$tenants
start_seconds="${SCALE_START_SECONDS:-600}"
case "$start_seconds" in
  '' | *[!0-9]* | 0) echo "scale-run: SCALE_START_SECONDS must be a number of seconds above 0, not \"$start_seconds\"" >&2; exit 2 ;;
esac
purge_interval="${SCALE_PURGE_INTERVAL:-}"
case "$purge_interval" in
  *[!0-9]*) echo "scale-run: SCALE_PURGE_INTERVAL must be a number of seconds, not \"$purge_interval\"" >&2; exit 2 ;;
esac
holds="${SCALE_HOLDS:-1}"
case "$holds" in
  0 | 1) ;;
  *) echo "scale-run: SCALE_HOLDS must be 0 or 1, not \"$holds\"" >&2; exit 2 ;;
esac
neighbors="${SCALE_NEIGHBOR_WRITERS:-0}"
case "$neighbors" in
  '' | *[!0-9]*) echo "scale-run: SCALE_NEIGHBOR_WRITERS must be a number of writers, not \"$neighbors\"" >&2; exit 2 ;;
esac
neighbor_rate="${SCALE_NEIGHBOR_RATE:-}"
case "$neighbor_rate" in
  '' | none) ;;
  *[!0-9]*) echo "scale-run: SCALE_NEIGHBOR_RATE must be a number or none, not \"$neighbor_rate\"" >&2; exit 2 ;;
esac
catalog="${SCALE_CATALOG:-}"
if [ -n "$catalog" ] && [ ! -r "$catalog" ]; then
  echo "scale-run: SCALE_CATALOG names $catalog, which cannot be read" >&2
  exit 2
fi
root="$(cd "$(dirname "$0")/.." && pwd)"
server="$(realpath "$1")"
scale="$(realpath "$2")"
count="$3"
out="$(realpath -m "$4")"
shift 4
parent="${TMPDIR:-/tmp}"
if [ "$#" -gt 0 ] && [ "$1" != -- ]; then parent="$1"; shift; fi
if [ "$#" -gt 0 ] && [ "$1" = -- ]; then shift; fi
work="$(mktemp -d -p "$parent" vcon-scale.XXXXXX)"
pid=""
wpid=""
npid=""
spid=""
cleanup() {
  if [ -n "$spid" ]; then kill "$spid" 2>/dev/null || true; wait "$spid" 2>/dev/null || true; fi
  if [ -n "$wpid" ]; then kill "$wpid" 2>/dev/null || true; wait "$wpid" 2>/dev/null || true; fi
  if [ -n "$npid" ]; then kill "$npid" 2>/dev/null || true; wait "$npid" 2>/dev/null || true; fi
  if [ -n "$pid" ]; then kill "$pid" 2>/dev/null || true; wait "$pid" 2>/dev/null || true; fi
  # The server's own lines outlive the directory; a request's do not.
  if [ -s "$work/server.log" ]; then
    grep -v ' request request_id=' "$work/server.log" > "${out%.json}-server.log" || true
  fi
  # A copy of a preparation is read-only until it is made writable; a run
  # that stops before then still removes it.
  chmod -R u+w "$work" 2>/dev/null || true
  rm -rf "$work"
}
trap cleanup EXIT
# A signal ends the script through exit, so the EXIT trap deletes the data.
trap 'exit 143' TERM
trap 'exit 130' INT

fail() {
  echo "scale-run: $*" >&2
  exit 1
}

if [ -n "$prepared" ]; then
  # A copy of the preparation, which stays as it is: the server writes
  # only to the copy of its data directory.
  cp -a "$prepared/data" "$prepared/master.key" "$work/"
  chmod -R u+w "$work/data"
else
  mkdir "$work/data"
  head -c 32 /dev/urandom > "$work/master.key"
  chmod 0400 "$work/master.key"
fi
# The certificates, made for each run (they last a day, so a preparation
# does not keep them).
openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -days 1 \
  -subj "/CN=vcon-server scale test CA" \
  -addext "basicConstraints=critical,CA:TRUE" -addext "keyUsage=critical,keyCertSign,cRLSign" \
  -keyout "$work/ca.key" -out "$work/ca.pem" 2>/dev/null
openssl req -new -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes \
  -subj /CN=localhost -keyout "$work/key.pem" -out "$work/server.csr" 2>/dev/null
chmod 0600 "$work/key.pem"
printf 'subjectAltName=DNS:localhost\nbasicConstraints=critical,CA:FALSE\nkeyUsage=critical,digitalSignature\nextendedKeyUsage=serverAuth\n' \
  > "$work/server.ext"
openssl x509 -req -in "$work/server.csr" -CA "$work/ca.pem" -CAkey "$work/ca.key" \
  -days 1 -extfile "$work/server.ext" -out "$work/cert.pem" 2>/dev/null
if [ -n "$purge_interval" ]; then printf 'purge_interval = %s\n' "$purge_interval"; fi > "$work/vcon-server.toml"
printf 'listen = "127.0.0.1:0"\ndata_dir = "%s"\nmaster_key = "%s"\n\n[tls]\ncert = "%s"\nkey = "%s"\n' \
  "$work/data" "$work/master.key" "$work/cert.pem" "$work/key.pem" >> "$work/vcon-server.toml"
if [ "$holds" = 1 ]; then printf '\n[log]\ncatalog_holds = true\n' >> "$work/vcon-server.toml"; fi
if [ -n "$catalog" ]; then
  { echo; cat "$catalog"; } >> "$work/vcon-server.toml"
fi
config=(--config "$work/vcon-server.toml")
if [ -n "$prepared" ]; then
  # The first SCALE_ACTIVE key files of the preparation, in name order.
  # awk reads the whole list (head would stop early, and under pipefail
  # sort's SIGPIPE would end the run).
  mkdir "$work/keys"
  find "$prepared/keys" -maxdepth 1 -name '*.key' | sort | awk -v n="$active" 'NR <= n' \
    | while read -r file; do cp "$file" "$work/keys/"; done
  keys=(--key-dir "$work/keys")
else
  tenant="$("$server" tenant create scale "${config[@]}" | jq -r .id)"
  ( umask 077; "$server" key create --tenant "$tenant" --scope write --scope read --label scale \
    "${config[@]}" | jq -r .token > "$work/api.key" )
  keys=(--key-file "$work/api.key")
  # SCALE_TENANTS=N spreads the vCons over N tenants: the first one above and
  # N-1 more, each with a key file in keys/, which vcon-scale reads with
  # --key-dir in file-name order.
  if [ "$tenants" -gt 1 ]; then
    mkdir "$work/keys"
    cp "$work/api.key" "$work/keys/000001.key"
    for i in $(seq 2 "$tenants"); do
      made="$("$server" tenant create "scale-$i" "${config[@]}" | jq -r .id)"
      # Only the first SCALE_ACTIVE tenants take stores, so only they get a key.
      [ "$i" -le "$active" ] || continue
      ( umask 077; "$server" key create --tenant "$made" --scope write --scope read --label scale \
        "${config[@]}" | jq -r .token > "$work/keys/$(printf '%06d' "$i").key" )
    done
    keys=(--key-dir "$work/keys")
  fi
fi
# SCALE_PREPARE=DIR keeps what a run needs before its server starts, read
# only, in DIR, and ends: every tenant's data and a key file a tenant.
if [ -n "$prepare" ]; then
  [ -d "$work/keys" ] || { mkdir "$work/keys"; cp "$work/api.key" "$work/keys/000001.key"; }
  mkdir -p "$prepare"
  cp -a "$work/data" "$work/master.key" "$work/keys" "$prepare/"
  chmod -R a-w "$prepare"
  echo "scale-run: prepared $tenants tenants in $prepare" >&2
  exit 0
fi
# The noisy neighbor: a second tenant whose writers run for the whole of
# vcon-scale's run, held to its own rate when SCALE_NEIGHBOR_RATE is set;
# the measured tenant keeps the server's limits.
if [ "$neighbors" -gt 0 ]; then
  neighbor="$("$server" tenant create neighbor "${config[@]}" | jq -r .id)"
  ( umask 077; "$server" key create --tenant "$neighbor" --scope write --scope read \
    --label neighbor "${config[@]}" | jq -r .token > "$work/neighbor.key" )
  if [ -n "$neighbor_rate" ]; then
    "$server" tenant limits "$neighbor" --rate "$neighbor_rate" "${config[@]}" > /dev/null
  fi
fi

# The log exists before the server starts: the background child creates
# its redirection target only when it runs, and a first read of the log
# before that failed the script under `set -e` (seen once in 40 runs of
# scripts/test_contend_writes.py at load 17).
: > "$work/server.log"
serve=("$server" serve "${config[@]}")
if [ -n "$wrap" ]; then serve=("$wrap" "${serve[@]}"); fi
"${serve[@]}" 2>> "$work/server.log" &
pid=$!
# The server opens every tenant's Store before it listens, so its start
# takes longer the more tenants there are: wait while it runs, up to
# SCALE_START_SECONDS (default 600).
port=""
deadline=$((SECONDS + start_seconds))
while :; do
  port="$(sed -n 's/.* serving listen=127\.0\.0\.1:\([0-9][0-9]*\)$/\1/p' "$work/server.log")"
  [ -n "$port" ] && break
  kill -0 "$pid" 2>/dev/null || { cat "$work/server.log" >&2; fail "the server stopped"; }
  [ "$SECONDS" -lt "$deadline" ] || fail "the server did not say where it listens within $start_seconds s"
  sleep 0.1
done
echo "scale-run: the server listened after $((SECONDS + start_seconds - deadline)) s" >&2

disk="${SCALE_DISK:-}"
if [ -z "$disk" ]; then
  source="$(findmnt -no SOURCE --target "$work" 2>/dev/null || true)"
  parent_dev="$(lsblk -no PKNAME "$source" 2>/dev/null | head -n 1 || true)"
  disk="$(lsblk -dno MODEL,TRAN "/dev/${parent_dev:-none}" 2>/dev/null | xargs || true)"
  disk="${disk:-unknown disk}"
fi
commit="$(git -C "$root" rev-parse HEAD 2>/dev/null || echo unknown)"

if [ "$writers" -gt 0 ]; then
  python3 -I "$root/scripts/contend_writes.py" --port "$port" --ca "$work/ca.pem" \
    --key-file "$work/api.key" --stop "$work/stop-writers" --out "${out%.json}-writes.json" \
    --writers "$writers" &
  wpid=$!
fi
if [ "$neighbors" -gt 0 ]; then
  python3 -I "$root/scripts/contend_writes.py" --port "$port" --ca "$work/ca.pem" \
    --key-file "$work/neighbor.key" --stop "$work/stop-writers" \
    --out "${out%.json}-neighbor.json" --writers "$neighbors" --rated &
  npid=$!
fi

status=0
# In the background, waited for: bash runs a trap only once the foreground
# command has ended, so a SIGTERM would wait for the whole run, and the
# cleanup stops vcon-scale too when a signal ends the script.
"$scale" run --url "https://localhost:$port" --ca "$work/ca.pem" "${keys[@]}" \
  --count "$count" --out "$out" --data-dir "$work/data" --server-pid "$pid" \
  --commit "$commit" --disk "$disk" --label "${SCALE_LABEL:-run}" "$@" &
spid=$!
wait "$spid" || status=$?
spid=""
if [ "$status" -ne 0 ]; then
  echo "scale-run: vcon-scale exited $status; the server's last lines:" >&2
  tail -n 20 "$work/server.log" >&2
fi
if [ -n "$wpid" ]; then
  touch "$work/stop-writers"
  wstatus=0
  wait "$wpid" || wstatus=$?
  wpid=""
  if [ "$wstatus" -ne 0 ]; then
    echo "scale-run: the writers exited $wstatus" >&2
    [ "$status" -ne 0 ] || status="$wstatus"
  fi
fi
if [ -n "$npid" ]; then
  touch "$work/stop-writers"
  nstatus=0
  wait "$npid" || nstatus=$?
  npid=""
  if [ "$nstatus" -ne 0 ]; then
    echo "scale-run: the neighbor's writers exited $nstatus" >&2
    [ "$status" -ne 0 ] || status="$nstatus"
  fi
fi
exit "$status"
