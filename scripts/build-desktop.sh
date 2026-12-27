#!/usr/bin/env bash
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
export JAVA_HOME="${JAVA_HOME:-/usr/lib/jvm/java-25-openjdk}"
export ANDROID_HOME="${ANDROID_HOME:-$HOME/.android-sdk}"

PROFILE="release"
RUN_APP=0
RUN_TESTS=0
BUNDLE_JRE=0

for arg in "$@"; do
  case "$arg" in
    --debug) PROFILE="debug" ;;
    --release) PROFILE="release" ;;
    --run) RUN_APP=1 ;;
    --test) RUN_TESTS=1 ;;
    --bundle-jre) BUNDLE_JRE=1 ;;
    -h|--help)
      echo "Usage: $0 [--release|--debug] [--test] [--bundle-jre] [--run]"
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
JRE_OUT="$REPO_ROOT/desktop-core/build/install/desktop-core/jre"
# Clean any prior jlink tree first so Gradle's installDist Sync task doesn't trip on jlink's legal/ symlinks.
if [[ -d "$JRE_OUT" ]]; then
  find "$JRE_OUT" -type l -delete || true
fi
if [[ "$RUN_TESTS" -eq 1 ]]; then
  ./gradlew :desktop-core:test :desktop-core:installDist
else
  ./gradlew :desktop-core:installDist
fi

if [[ "$BUNDLE_JRE" -eq 1 ]]; then
  JRE_OUT="$REPO_ROOT/desktop-core/build/install/desktop-core/jre"
  echo "==> Bundling minimal Java 25 runtime (jlink) into $JRE_OUT…"
  rm -rf "$JRE_OUT"
  "$JAVA_HOME/bin/jlink" \
    --strip-debug --no-man-pages --no-header-files --compress=zip-6 \
    --add-modules java.base,java.desktop,java.instrument,java.logging,java.management,java.naming,java.net.http,java.prefs,java.scripting,java.security.jgss,java.security.sasl,java.sql,java.xml,jdk.charsets,jdk.crypto.ec,jdk.naming.dns,jdk.unsupported,jdk.zipfs \
    --output "$JRE_OUT"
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
