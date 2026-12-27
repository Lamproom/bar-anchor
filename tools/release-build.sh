#!/usr/bin/env bash
# One build step of release.sh, run in the release's worktree:
#
#   bash .lamproom-release.sh linux-gnu|musl|windows
#
# release.sh copies this file into the worktree as .lamproom-release.sh, with
# its settings in .lamproom-release.env, and hands each step to lowprio. Both
# files are untracked and not ignored, so a `yard exec` sends them along with
# the tree: on a place (the repo's .yard.toml has [remote]) the step runs in
# the repo's docker/yard.Dockerfile, the shared builder, and what it makes
# comes back through `[remote].outputs` (.yard-out). Outside the builder image, each
# step runs itself again in that image under Docker, so linux-gnu keeps the
# Ubuntu 24.04 glibc floor and musl/windows have the pinned cross-compilers.
#
# Each step leaves its result in .yard-out:
#   linux-gnu  <name>-x86_64-unknown-linux-gnu.tar.gz, smoke-tested in the image
#   musl       <name>-x86_64-unknown-linux-musl/ with the static binaries, smoke-tested
#   windows    dist-win/ with the .exe files and includes (release.sh smoke-tests
#              them under wine here and packs them)
set -euo pipefail

mode="${1:?usage: release-build.sh linux-gnu|musl|windows}"
# shellcheck disable=SC1091
. ./.lamproom-release.env
out=.yard-out
mkdir -p "$out"
target_dir="${CARGO_TARGET_DIR:-target}"

# Copies the include patterns given into a dist folder.
copy_includes() {
  local dist="$1" pat p
  shift
  shopt -s nullglob
  for pat in "$@"; do
    # shellcheck disable=SC2206
    local matched=($pat)
    if (( ${#matched[@]} == 0 )); then
      echo "error: include pattern matched nothing: $pat" >&2
      exit 1
    fi
    for p in "${matched[@]}"; do
      cp -r "$p" "$dist/"
    done
  done
  shopt -u nullglob
}

# Checks that `<bin> --version` names the release's version (the GUI-only
# binaries are skipped: they open windows).
smoke() {
  local label="$1" bin="$2" name="$3" out_line
  case "$name" in
    *-board|*-bar|*-tray|*-dialog) return 0 ;;
  esac
  out_line="$("$bin" --version 2>&1 | head -n 1)"
  echo "  smoke ($label): $name --version -> $out_line"
  if [[ " $out_line " != *" $VERSION "* ]]; then
    echo "error: $label $name reported '$out_line', expected version $VERSION" >&2
    exit 1
  fi
}

case "$mode" in
  linux-gnu|musl|windows) ;;
  *)
    echo "error: unknown step $mode (linux-gnu, musl or windows)" >&2
    exit 2
    ;;
esac

if [[ -z ${LAMPROOM_BUILDER:-} ]]; then
  # Outside the builder image: run this same step inside it.
  image="lamproom-builder:$(sha256sum "$LOCAL_DOCKERFILE" | cut -c1-12)"
  if ! docker image inspect "$image" >/dev/null 2>&1; then
    echo "==> Building Docker image $image"
    docker build -t "$image" -f "$LOCAL_DOCKERFILE" "$(dirname "$LOCAL_DOCKERFILE")"
  fi
  mkdir -p "$LOCAL_CACHE/cargo" "$LOCAL_CACHE/target/$NAME"
  exec docker run --rm \
    --user "$(id -u):$(id -g)" \
    -v "$PWD:/work" \
    -v "$LOCAL_CACHE/cargo:/cargo" \
    -v "$LOCAL_CACHE/target/$NAME:/target" \
    -w /work \
    -e CARGO_HOME=/cargo \
    -e XWIN_CACHE_DIR=/cargo/xwin \
    -e CARGO_TARGET_DIR=/target \
    -e HOME=/tmp \
    "$image" bash .lamproom-release.sh "$mode"
fi

case "$mode" in
  linux-gnu)
    target=x86_64-unknown-linux-gnu
    cargo build --release --locked --target "$target" "${BUILD_ARGS[@]}"
    OUT="$target_dir/$target/release"
    DIST="/tmp/dist-$target"
    rm -rf "$DIST"
    mkdir -p "$DIST"
    for b in "${BINS[@]}"; do
      cp "$OUT/$b" "$DIST/"
    done
    cp README.md LICENSE "$DIST/"
    copy_includes "$DIST" "${INCLUDE[@]}" "${LINUX_INCLUDE[@]}"
    if [[ -n $PACKAGE_SCRIPT ]]; then
      TARGET="$target" OUT="$OUT" DIST="$DIST" VERSION="$VERSION" bash -euo pipefail -c "$PACKAGE_SCRIPT"
    fi
    # Smoke-test every binary in the image, against its glibc and libraries.
    for b in "${BINS[@]}"; do
      ldd_out="$(ldd "$DIST/$b" 2>&1 || true)"
      if grep -Fq "not found" <<<"$ldd_out"; then
        echo "error: $b has missing shared libraries:" >&2
        printf '%s\n' "$ldd_out" >&2
        exit 1
      fi
      smoke linux "$DIST/$b" "$b"
    done
    tar -czf "$out/${NAME}-${target}.tar.gz" -C "$DIST" .
    ;;
  musl)
    target=x86_64-unknown-linux-musl
    cargo build --release --locked --target "$target" "${MUSL_BUILD_ARGS[@]}"
    dist="$out/${NAME}-$target"
    rm -rf "$dist"
    mkdir -p "$dist"
    for b in "${MUSL_BINS[@]}"; do
      cp "$target_dir/$target/release/$b" "$dist/"
      smoke musl "$dist/$b" "$b"
    done
    ;;
  windows)
    target=x86_64-pc-windows-msvc
    cargo xwin build --release --locked --target "$target" "${WINDOWS_BUILD_ARGS[@]}"
    dist="$out/dist-win"
    rm -rf "$dist"
    mkdir -p "$dist"
    for b in "${WINDOWS_BINS[@]}"; do
      cp "$target_dir/$target/release/${b}.exe" "$dist/"
    done
    cp README.md LICENSE "$dist/"
    copy_includes "$dist" "${INCLUDE[@]}"
    ;;
  *)
    echo "error: unknown step $mode (linux-gnu, musl or windows)" >&2
    exit 2
    ;;
esac
