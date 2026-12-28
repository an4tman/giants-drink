#!/usr/bin/env bash
# The checks that every change has to pass. GitHub runs these same commands (.github/workflows/checks.yml).
#
#   tools/check.sh              all of them, and at the end which failed
#   tools/check.sh NAME...      only these: format lint test build machine python dependencies
#
# `machine` needs docker. `python` takes two minutes. What the checks lack is fetched the first time: ruff, cargo-deny and
# Pillow into target/check-tools, and with rustup the Rust below, beside the one that `cargo run` goes on using.
set -euo pipefail
cd "$(dirname "$0")/.."

ALL="format lint test build machine python dependencies"

# The Rust that the checks use, here and on GitHub. Kept still, because a newer clippy may find new things to say about
# old code. Not in a rust-toolchain.toml: that would have everybody who only wants to play download it too.
RUST=1.100.0

rust() {
    case "$(rustc --version 2>/dev/null)" in "rustc $RUST "*) return ;; esac
    if ! command -v rustup >/dev/null; then
        echo "This is $(rustc --version) and GitHub checks with $RUST, which may see things differently."
        return
    fi
    rustup toolchain install "$RUST" --no-self-update --profile minimal --component clippy,rustfmt
    export RUSTUP_TOOLCHAIN=$RUST
}

check_format() { rust; cargo fmt --check; }
check_lint() { rust; cargo clippy --locked --all-targets -- -D warnings; }
check_test() { rust; cargo test --locked; }
check_build() { rust; cargo build --locked --release; }

# Both images build, and in each the player gets to a shell the game can work with.
check_machine() {
    for file in world/*/etc/profile.d/outpost.sh world/*/usr/local/lib/outpost/rc world/rootfs/usr/local/bin/*; do
        bash -n "$file"
    done
    name=giants-drink-check-$$
    trap 'docker rm -f $name; docker rmi -f $name:blank $name:stock || true' EXIT
    docker build --target blank -t "$name:blank" world
    docker build --target stock -t "$name:stock" world
    for image in blank stock; do
        docker run -dit --name "$name" --network none -e OUTPOST_WAIT=1 "$name:$image"
        docker exec -u root "$name" touch /run/outpost-ready
        # What the game uses inside: a list of what is running, and words to begin a scene from.
        soon "$image: its shell does not start" running_bash
        docker exec "$name" test -s /usr/share/dict/words
        docker exec -u root "$name" visudo -c
        if [ $image = stock ]; then
            # Its own rc has nobody log in, by way of sudo and the session script. who(1) is the scene's own too.
            docker exec "$name" perl -c /usr/local/lib/outpost/session
            soon "stock: nobody is not logged in, so its rc, sudoers, session or who is at fault" nobody_is_in
        fi
        # A command typed at the terminal, the way the game gets to a kept machine. Every mark that src/digest.rs reads
        # (OSC 133) has to come back, in order and with the exit status.
        printf 'false\nexit\n' | timeout 20 script -qec "docker attach $name" /dev/null >/dev/null || true
        marks=$(docker logs "$name" | grep -ao $'\033]133;[A-D][;0-9]*' | tr -d '\033\n' || true)
        case "$marks" in
            *']133;A]133;B]133;C]133;D;1'*) ;;
            *) echo "$image: the marks around a command that failed are not A, B, C and D;1 but $marks"; exit 1 ;;
        esac
        if docker logs "$name" | grep -aE '^-?bash: '; then echo "$image: bash complains at login"; exit 1; fi
        docker rm -f "$name"
        echo "$image: starts, and answers as the game expects"
    done
}
running_bash() { docker exec -u root "$name" perl -e "$(cat src/running.pl)" | tr '\0\037' '  ' | grep 'bash -l'; }
nobody_is_in() { docker exec "$name" who | grep '^nobody '; }

# soon COMPLAINT COMMAND...: tries for five seconds.
soon() {
    complaint=$1
    shift
    for _ in $(seq 50); do
        if "$@" >/dev/null; then return; fi
        sleep 0.1
    done
    echo "$complaint"
    exit 1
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
    # The picture maker draws a block and a letter.
    if ! python3 -c "import PIL" 2>/dev/null; then
        export PYTHONPATH=target/check-tools/pillow
        [ -d "$PYTHONPATH" ] || python3 -m pip install --quiet --target "$PYTHONPATH" --only-binary :all: --require-hashes \
            -r tools/check-pillow.txt
    fi
    part=$(mktemp -d)
    printf '2 1\nffffff 000000 - \342\226\200\nffffff 000000 b A\n' >"$part/a.cells"
    python3 -B tools/cells_to_png.py "$part/a.cells"
    rm -r "$part"
    python3 -B tools/lab/test_lab.py
    # Needs a real bash and time to type in, but no docker, tmux or model.
    python3 -B tools/lab/test_hands.py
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
