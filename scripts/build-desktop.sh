#!/usr/bin/env bash
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
export JAVA_HOME="${JAVA_HOME:-/usr/lib/jvm/java-25-openjdk}"
export ANDROID_HOME="${ANDROID_HOME:-$HOME/.android-sdk}"

PROFILE="release"
RUN_APP=0
RUN_TESTS=0

for arg in "$@"; do
  case "$arg" in
    --debug) PROFILE="debug" ;;
    --release) PROFILE="release" ;;
    --run) RUN_APP=1 ;;
    --test) RUN_TESTS=1 ;;
    -h|--help)
      echo "Usage: $0 [--release|--debug] [--test] [--run]"
      exit 0
      ;;
    *)
      echo "Unknown option: $arg" >&2
      exit 2
      ;;
  esac
done

echo "==> Building desktop-core (:desktop-core:installDist)…"
cd "$REPO_ROOT"
if [[ "$RUN_TESTS" -eq 1 ]]; then
  ./gradlew :desktop-core:test :desktop-core:installDist
else
  ./gradlew :desktop-core:installDist
fi

echo "==> Building desktop-gtk ($PROFILE)…"
cd "$REPO_ROOT/desktop-gtk"
if [[ "$RUN_TESTS" -eq 1 ]]; then
  cargo fmt --check
  cargo clippy --all-targets -q -- -D warnings
  cargo test
fi
if [[ "$PROFILE" == "release" ]]; then
  cargo build --release
  BIN="$REPO_ROOT/desktop-gtk/target/release/komakit-gtk"
else
  cargo build
  BIN="$REPO_ROOT/desktop-gtk/target/debug/komakit-gtk"
fi

echo "==> Done: $BIN"
if [[ "$RUN_APP" -eq 1 ]]; then
  exec "$BIN"
fi
