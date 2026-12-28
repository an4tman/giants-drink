#!/usr/bin/env bash
# The checks that every change has to pass. GitHub runs these same commands (.github/workflows/checks.yml).
#
#   tools/check.sh              all of them, and at the end which failed
#   tools/check.sh NAME...      only these: format lint test build machine python dependencies
#
# `machine` needs docker. `python` and `dependencies` each fetch one program into target/check-tools the first time.
set -euo pipefail
cd "$(dirname "$0")/.."

ALL="format lint test build machine python dependencies"

check_format() { cargo fmt --check; }
check_lint() { cargo clippy --locked --all-targets -- -D warnings; }
check_test() { cargo test --locked; }
check_build() { cargo build --locked --release; }

# Both images build, and in each the player gets to a shell the game can work with.
check_machine() {
    name=giants-drink-check-$$
    trap 'docker rm -f $name; docker rmi -f $name:blank $name:stock || true' EXIT
    docker build --target blank -t "$name:blank" world
    docker build --target stock -t "$name:stock" world
    for image in blank stock; do
        docker run -dt --name "$name" --network none -e OUTPOST_WAIT=1 "$name:$image"
        docker exec -u root "$name" touch /run/outpost-ready
        # The prompt, with the mark that the game finds it by (OSC 133). Docker's log holds back a line that has not
        # ended, as a prompt has not, so one is ended here.
        prompt=
        for _ in $(seq 50); do
            docker exec "$name" sh -c 'echo >/proc/1/fd/1'
            if docker logs "$name" | grep $'\033]133;B' >/dev/null; then prompt=yes; break; fi
            sleep 0.2
        done
        if [ -z "$prompt" ]; then echo "$image: no prompt after ten seconds"; exit 1; fi
        # What the game uses inside: a list of what is running, and words to begin a scene from.
        docker exec -u root "$name" perl -e "$(cat src/running.pl)" | grep bash >/dev/null
        docker exec "$name" test -s /usr/share/dict/words
        docker rm -f "$name"
        echo "$image: starts, and gets to a prompt"
    done
}

# Mistakes only, no matters of style. An unused import (F401) does no harm. Syntax newer than Python 3.12, which
# Ubuntu 24.04 has, is refused.
check_python() {
    fetch ruff 0.17.8 fdd7fac9ac7658db5c045c6683438e08e3f524f9bad68ed7e898b96e3915b96e \
        https://github.com/astral-sh/ruff/releases/download/0.17.8/ruff-x86_64-unknown-linux-musl.tar.gz
    "$tool" check --isolated --no-cache --select E9,F --ignore F401 --target-version py312 tools
    # Each part of the lab can be loaded, and finds the others.
    for file in tools/lab/*.py; do
        PYTHONPATH=tools/lab python3 -B -c "import $(basename "$file" .py)"
    done
}

# Known vulnerabilities, licences that do not fit ours, and sources other than crates.io. The rules are in deny.toml.
check_dependencies() {
    fetch cargo-deny 0.22.3 f035cdae94653ba549241b4ef9e442b35649e9f7f5c1ee462381571763a9ff8c \
        https://github.com/EmbarkStudios/cargo-deny/releases/download/0.22.3/cargo-deny-0.22.3-x86_64-unknown-linux-musl.tar.gz
    "$tool" --locked check advisories licenses sources
}

# fetch NAME VERSION SHA256 URL: sets `tool` to the program, taken from its release and compared with the checksum.
# On a computer that the release is not for, it is whatever is installed there.
fetch() {
    if [ "$(uname -sm)" != "Linux x86_64" ]; then
        tool=$(command -v "$1") || { echo "Please install $1 $2: there is none to fetch for this computer."; exit 1; }
        return
    fi
    tool=target/check-tools/$1-$2
    if [ -x "$tool" ]; then return; fi
    mkdir -p target/check-tools
    part=$(mktemp -d target/check-tools/part-XXXXXX)
    curl -fsSL --retry 3 -o "$part/archive" "$4"
    echo "$3  $part/archive" | sha256sum --check --quiet
    tar -xzf "$part/archive" -C "$part" --strip-components=1
    mv "$part/$1" "$tool"
    rm -r "$part"
}

for name in "$@"; do
    case " $ALL " in *" $name "*) ;; *) echo "No check is called $name. There are: $ALL"; exit 2 ;; esac
done
if [ $# = 1 ]; then
    "check_$1"
    exit
fi
# shellcheck disable=SC2086 # Split into names on purpose.
if [ $# = 0 ]; then set -- $ALL; fi
failed=
for name in "$@"; do
    echo "== $name"
    "$0" "$name" || failed="$failed $name"
done
if [ -n "$failed" ]; then
    echo "== failed:$failed"
    exit 1
fi
echo "== all passed"
