#!/usr/bin/env bash
# Three people on Rekindle, on a Veilid network of their own (compose.yml).
#
# Usage:
#   scripts/harness.sh up              build, start, wait until all are ready
#   scripts/harness.sh status          what every node says of itself
#   scripts/harness.sh test            the people use it; exits 1 on a failure
#   scripts/harness.sh rk NAME ARG...  run `rekindle` as alice, bob or carol
#   scripts/harness.sh tui NAME        their terminal client
#   scripts/harness.sh shell NAME      a shell on their machine
#   scripts/harness.sh logs [NAME]     the network's log, or a person's
#   scripts/harness.sh link [PRESET]   put the network on a bad link: mobile,
#                                      mobile-bad or mtu-blackhole; none, well
#   scripts/harness.sh down            stop, and keep everyone
#   scripts/harness.sh clean           stop, and forget everyone
#
# NAME is alice, bob or carol, or 1, 2 or 3. `mise docker` is this script:
# `mise docker tui 1`.
#
# PROFILE=release builds as a release does. The default is a dev build.
set -euo pipefail

here=$(dirname "${BASH_SOURCE[0]}")
# shellcheck source=scripts/lib/common.sh
source "${here}/lib/common.sh"

PEOPLE=(alice bob carol)
NODES=10
PROFILE=${PROFILE:-dev}
COMPOSE=(docker compose --project-directory "${PROJECT_DIR}" -f "${PROJECT_DIR}/compose.yml")

# Cargo names the directory of its dev profile for what it used to be.
built=${PROFILE}
[[ ${PROFILE} != dev ]] || built=debug
export REKINDLE_BIN=${CARGO_TARGET_DIR:-${PROJECT_DIR}/target}/${built}
# compose.yml wants every path to be set, and only `up` starts nodes with this
# one: it finds the real one.
export VEILID_SERVER=${VEILID_SERVER:-/usr/bin/veilid-server}

usage() {
    sed -n '2,/^set -/{/^#/p;}' "${BASH_SOURCE[0]}" >&2
    exit 2
}

# The network runs the Veilid that Rekindle links, so that a failure is not
# two versions disagreeing.
find_veilid_server() {
    local linked packaged package
    linked=$(sed -n '/^name = "veilid-core"$/{n;s/^version = "\(.*\)"$/\1/p;}' "${PROJECT_DIR}/Cargo.lock")
    packaged=$(nix eval --inputs-from "${PROJECT_DIR}" --raw nixpkgs#veilid.version)
    [[ ${linked} == "${packaged}" ]] \
        || error "Rekindle links Veilid ${linked} and the locked nixpkgs has ${packaged}"
    package=$(nix build --inputs-from "${PROJECT_DIR}" --no-link --print-out-paths nixpkgs#veilid)
    VEILID_SERVER=${package}/bin/veilid-server
}

# Who NAME is, in `name`: one of the people, or their number from 1.
person() { # NAME
    name=$1
    if [[ ${name} =~ ^[1-9]$ ]]; then
        name=${PEOPLE[name - 1]:-}
    fi
    [[ -n ${name} && " ${PEOPLE[*]} " == *" ${name} "* ]] \
        || error "no such person: $1 (${PEOPLE[*]}, or 1 to ${#PEOPLE[@]})"
}

# Run `rekindle` as a person. What it said is in `said` and how it ended in
# `code`, for the caller to judge.
said=""
code=0
rk() { # NAME ARG...
    local name=$1
    shift
    code=0
    said=$(docker exec --user rekindle "rekindle-${name}" \
        rekindle --format json --no-input "$@") || code=$?
}

# The same, where nothing can go on without it.
need() { # NAME ARG...
    rk "$@"
    ((code == 0)) || error "$*: ${said}"
}

# As a person answers a review: run it, and when it is reviewed, run it again
# with the confirmation the review names. Its answer is the last JSON value.
reviewed() { # NAME ARG...
    local name=$1 message
    shift
    rk "${name}" "$@"
    ((code != 0)) || return 0
    message=$(jq -rs 'last | .error.message // empty' <<<"${said}")
    case ${message} in
        *--confirm=*) rk "${name}" "--confirm=${message##*--confirm=}" "$@" ;;
        *--yes*) rk "${name}" --yes "$@" ;;
        *) ;; # refused for another reason, which `said` has
    esac
}

up() {
    local logs name
    find_veilid_server
    info "building (${PROFILE})"
    # From the repository, whose .cargo/config.toml cargo finds by where it is.
    (cd "${PROJECT_DIR}" && cargo build --profile "${PROFILE}" \
        -p rekindle-node -p rekindle-cli -p rekindle-tui --bins)
    info "starting ${NODES} Veilid nodes"
    if ! "${COMPOSE[@]}" up --build --wait bootstrap veilid; then
        status
        error "the network did not form"
    fi
    logs=$("${COMPOSE[@]}" logs bootstrap veilid)
    [[ ${logs} != *"unknown veilid-server config key"* ]] \
        || error "veilid-server.conf has a setting this Veilid does not know"
    info "starting ${PEOPLE[*]}"
    # Anew, so that who already ran runs what was just built. Their homes stay.
    if ! "${COMPOSE[@]}" up --wait --force-recreate --no-deps "${PEOPLE[@]}"; then
        status
        error "someone did not reach the network"
    fi
    for name in "${PEOPLE[@]}"; do
        identity "${name}"
    done
    status
}

# Make `name` an identity the first time, and unlock it after. Its passphrase
# is made on its machine and stays there.
identity() {
    local name=$1 file=/home/rekindle/passphrase state
    if docker exec --user rekindle "rekindle-${name}" test -e "${file}"; then
        need "${name}" status
        state=$(jq -r '.state' <<<"${said}")
        [[ ${state} != locked ]] || need "${name}" unlock --passphrase-file "${file}"
        return
    fi
    docker exec --user rekindle "rekindle-${name}" \
        sh -c "umask 077; head -c 18 /dev/urandom | base64 >${file}"
    need "${name}" init --display-name "${name}" --passphrase-file "${file}"
}

status() {
    local ids id name health state node load rows=""
    ids=$("${COMPOSE[@]}" ps --all --quiet)
    for id in ${ids}; do
        name=$(docker inspect --format '{{.Name}}' "${id}")
        name=${name#/}
        health=$(docker inspect --format '{{if .State.Health}}{{.State.Health.Status}}{{else}}{{.State.Status}}{{end}}' "${id}")
        # A node that is not up yet says nothing, and its row shows that.
        state=$(docker exec "${id}" node-state 2>/dev/null) || state='{}'
        node=$(jq -r '[.state, .ready, .peers, .daemon] | map(if . == null then "-" else . end) | @tsv' <<<"${state}")
        load=$(docker stats --no-stream --format '{{.CPUPerc}}\t{{.MemUsage}}' "${id}")
        rows+="${name#rekindle-}"$'\t'"${health}"$'\t'"${node}"$'\t'"${load%% / *}"$'\n'
    done
    rows=$(sort -V <<<"${rows%$'\n'}")
    column -t -s $'\t' <<<$'NODE\tHEALTH\tATTACHMENT\tINTERNET\tPEERS\tSTATE\tCPU\tMEMORY\n'"${rows}"
}

# Veilid's own fault injection, in each of the network's nodes: what is sent
# to or through them crosses links as it measured them on phones (veilid-core
# 0.5.8 `network_manager/chaos.rs`).
link() { # [PRESET]
    local preset=${1:-} ids id ask command="chaos reset"
    case ${preset} in
        "") ;;
        mobile | mobile-bad | mtu-blackhole) command="chaos preset ${preset}" ;;
        *) usage ;;
    esac
    ask=$(jq -nc --arg command "${command}" '{op: "Debug", command: $command}')
    ids=$("${COMPOSE[@]}" ps --quiet bootstrap veilid)
    for id in ${ids}; do
        docker exec "${id}" veilid-ask "${ask}"
    done
    info "the network's links are ${preset:-well}"
}

failed=0
bad() {
    echo -e "${RED}[x]${NC} $1"
    failed=$((failed + 1))
}

# What `eventually` waits for: jq's questions of an answer about env.IT.
ASKED='any(.[]; .publicKey == env.IT)'
FRIENDS='any(.[]; .publicKey == env.IT and .friendshipState == "accepted")'
READ='any(.messages[]; .body == env.IT)'

# Wait for something to be so: until QUESTION about IT is true of what
# `rekindle` says to ARG.
eventually() { # WHAT SECONDS QUESTION IT NAME ARG...
    local what=$1 deadline=$((SECONDS + $2)) from=${SECONDS} question=$3 it=$4
    shift 4
    while ((SECONDS < deadline)); do
        rk "$@"
        if ((code == 0)) && IT=${it} jq -e "${question}" <<<"${said}" >/dev/null; then
            info "${what} ($((SECONDS - from)) s)"
            return
        fi
        sleep 1
    done
    bad "${what}: not within $((SECONDS - from)) s; last: ${said:0:400}"
}

done_by() { # WHAT NAME ARG...: a reviewed command that has to work
    local what=$1 from=${SECONDS}
    shift
    reviewed "$@"
    if ((code == 0)); then
        info "${what} ($((SECONDS - from)) s)"
    else
        bad "${what}: ${said:0:400}"
    fi
}

declare -A KEY=()

befriend() { # ASKING ASKED
    local asking=${KEY[$1]} asked=${KEY[$2]} state url
    need "$1" friend list
    state=$(IT=${asked} jq -r 'map(select(.publicKey == env.IT))[0].friendshipState // "none"' <<<"${said}")
    [[ ${state} != accepted ]] || return 0
    if [[ ${state} == none ]]; then
        need "$2" friend code
        url=$(jq -er '.url' <<<"${said}")
        done_by "$1 asks $2" "$1" friend add "${url}" --message "it is $1"
    fi
    eventually "$2 is asked by $1" 120 "${ASKED}" "${asking}" "$2" friend requests
    done_by "$2 accepts $1" "$2" friend accept --request-id "${asking}"
    eventually "$1 has $2 as a friend" 120 "${FRIENDS}" "${asked}" "$1" friend list
    eventually "$2 has $1 as a friend" 120 "${FRIENDS}" "${asking}" "$2" friend list
}

says() { # FROM TO TEXT
    done_by "$1 writes to $2" "$1" dm send --friend "${KEY[$2]}" --message "$3"
    eventually "$2 reads it" 120 "${READ}" "$3" "$2" dm history --friend "${KEY[$1]}"
}

run_test() {
    local run name url from to
    run=$(date +%s)
    for name in "${PEOPLE[@]}"; do
        need "${name}" identity list
        KEY[${name}]=$(jq -er '.[0].publicKey' <<<"${said}")
    done
    befriend alice bob
    befriend alice carol
    befriend bob carol
    for from in "${PEOPLE[@]}"; do
        for to in "${PEOPLE[@]}"; do
            [[ ${from} == "${to}" ]] || says "${from}" "${to}" "${from} to ${to} ${run}"
        done
    done

    done_by "alice makes a community" alice community create "Harness ${run}"
    done_by "alice makes an invite" \
        alice community invite create --community "Harness ${run}" --max-uses 5
    url=$(jq -ers 'last | .url' <<<"${said}")
    done_by "bob joins it" bob community join --invite "${url}"
    done_by "carol joins it" carol community join --invite "${url}"
    for from in "${PEOPLE[@]}"; do
        done_by "${from} posts in it" \
            "${from}" channel send -c "Harness ${run}" -C general -m "${from} to all ${run}"
        for to in "${PEOPLE[@]}"; do
            eventually "${to} reads the post" 180 "${READ}" "${from} to all ${run}" \
                "${to}" channel history -c "Harness ${run}" -C general
        done
    done

    # A message to someone who is away waits for them.
    docker exec --user rekindle rekindle-bob systemctl --user stop rekindled
    done_by "alice writes to bob, who is away" \
        alice dm send --friend "${KEY[bob]}" --message "while away ${run}"
    docker exec --user rekindle rekindle-bob systemctl --user start rekindled
    identity bob
    eventually "bob is back and reads it" 240 "${READ}" "while away ${run}" \
        bob dm history --friend "${KEY[alice]}"

    ((failed == 0)) || error "${failed} failed"
    info "all of it worked"
}

command=${1:-}
[[ $# -eq 0 ]] || shift
case ${command} in
    up) up ;;
    status) status ;;
    test) run_test ;;
    link) link "$@" ;;
    down) "${COMPOSE[@]}" down ;;
    clean) "${COMPOSE[@]}" down --volumes ;;
    rk)
        [[ $# -ge 1 ]] || usage
        person "$1"
        shift
        exec docker exec --user rekindle "rekindle-${name}" rekindle "$@"
        ;;
    tui | shell)
        [[ $# -eq 1 ]] || usage
        person "$1"
        program=bash
        [[ ${command} == shell ]] || program=rekindle-tui
        exec docker exec -it --env TERM --env COLORTERM --user rekindle "rekindle-${name}" "${program}"
        ;;
    logs)
        [[ $# -gt 0 ]] || exec "${COMPOSE[@]}" logs --follow bootstrap veilid
        person "$1"
        # The daemon's log is a file a day, and its journal has only starts.
        exec docker exec --user rekindle "rekindle-${name}" \
            sh -c 'exec tail -n 200 -F "$HOME"/.local/share/com.rekindle.app/logs/rekindled.log.*'
        ;;
    *) usage ;;
esac
