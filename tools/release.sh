#!/usr/bin/env bash
# Shared local release builder for Lamproom Rust apps.
#
# Reads release.toml in the current repo root and builds:
#   - x86_64-unknown-linux-gnu in the shared builder image (Ubuntu 24.04, glibc 2.39)
#   - x86_64-unknown-linux-musl when musl_bins is set
#   - x86_64-pc-windows-msvc via cargo-xwin when windows_bins is set
#
# The checks and each build step are heavy jobs handed to lowprio from the
# release's worktree, so a repo whose .yard.toml has a [remote] table runs
# them on a Switchyard place (hoarfrost) in its docker/yard.Dockerfile, a
# copy of tools/yard.Dockerfile, and here only when the places are full or
# down. tools/release-build.sh is each build step; its results come back
# through [remote].outputs (.yard-out). Publishing, the pkgbuild and the
# install stay on this workstation.
#
# macOS and aarch64 Linux are compiled from source by users on those platforms.
# A dry run builds the version's tag when there is one; --head builds HEAD
# instead (what the next tag would be).
#
# Usage:
#   release.sh [--dry-run [--head]] [--skip-tests] [--no-pkgbuild] [--no-install] [vX.Y.Z]
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
DOCKERFILE="$SCRIPT_DIR/yard.Dockerfile"
PKGBUILD_REPO="${LAMPROOM_PKGBUILDS:-$HOME/Sites/lamproom-pkgbuilds}"
CACHE_ROOT="${LAMPROOM_BUILDER_CACHE:-/scratch/lamproom-builder}"

dry_run=0
from_head=0
skip_tests=0
no_pkgbuild=0
no_install=0
tag_arg=""

while [[ $# -gt 0 ]]; do
  case "$1" in
    --dry-run) dry_run=1 ;;
    --head) from_head=1 ;;
    --skip-tests) skip_tests=1 ;;
    --no-pkgbuild) no_pkgbuild=1 ;;
    --no-install) no_install=1 ;;
    -h|--help)
      sed -n '2,22p' "$0"
      exit 0
      ;;
    -*)
      echo "error: unknown flag: $1" >&2
      exit 2
      ;;
    *)
      if [[ -n $tag_arg ]]; then
        echo "error: unexpected extra argument: $1" >&2
        exit 2
      fi
      tag_arg="$1"
      ;;
  esac
  shift
done

REPO_ROOT="$(git rev-parse --show-toplevel)"
cd "$REPO_ROOT"

if [[ -f "$REPO_ROOT/docker/yard.Dockerfile" ]]; then
  DOCKERFILE="$REPO_ROOT/docker/yard.Dockerfile"
fi

if [[ ! -f release.toml ]]; then
  echo "error: no release.toml in $REPO_ROOT" >&2
  exit 1
fi

# Run a heavy command through Switchyard: on a place when the repo has
# [remote], else serialized on this machine's main line. Stdin is /dev/null:
# a pipe would make lowprio run it here directly.
run_heavy() {
  if command -v lowprio >/dev/null 2>&1; then
    lowprio "$@" </dev/null
  else
    "$@" </dev/null
  fi
}

# A release build step asks for its memory outright: all three share one exec
# name, and a glibc step that ran here (Docker's client, a few MB) would
# otherwise teach Switchyard a cap that kills the next step's rustc.
run_build() {
  LOWPRIO_MEM="${LOWPRIO_MEM:-12G}" run_heavy "$@"
}

# Parse release.toml + Cargo.toml + origin remote slug.
eval "$(python3 - "$REPO_ROOT" <<'PY'
import os, re, shlex, subprocess, sys, tomllib

root = sys.argv[1]
cfg = tomllib.load(open(os.path.join(root, "release.toml"), "rb"))
cargo = tomllib.load(open(os.path.join(root, "Cargo.toml"), "rb"))
version = (
    cargo.get("workspace", {}).get("package", {}).get("version")
    or cargo.get("package", {}).get("version")
)
if not version:
    sys.exit("error: Cargo.toml has no [workspace.package].version or [package].version")

name = cfg.get("name")
if not name:
    sys.exit("error: release.toml is missing 'name'")
bins = cfg.get("bins")
if not bins:
    sys.exit("error: release.toml is missing 'bins'")

title = cfg.get("title") or name[:1].upper() + name[1:]
build_args = cfg.get("build_args", ["--workspace"])
windows_bins = cfg.get("windows_bins", [])
windows_build_args = cfg.get("windows_build_args", build_args)
windows_archive = cfg.get("windows_archive", "zip")
if windows_archive not in ("zip", "tar.gz"):
    sys.exit(f"error: windows_archive must be 'zip' or 'tar.gz', got {windows_archive!r}")
musl_bins = cfg.get("musl_bins", [])
musl_build_args = cfg.get("musl_build_args", build_args)
test_args = cfg.get("test_args", [])
include = cfg.get("include", [])
linux_include = cfg.get("linux_include", [])
package_script = cfg.get("package_script", "")
notes_file = cfg.get("notes_file", "")
post_release = cfg.get("post_release", "")
pkgbuild = cfg.get("pkgbuild", name)

remote = subprocess.check_output(
    ["git", "-C", root, "remote", "get-url", "origin"], text=True
).strip()
slug = re.sub(r"^(?:https://github\.com/|git@github\.com:|ssh://git@github\.com/)", "", remote)
slug = slug.removesuffix(".git")
if "/" not in slug:
    sys.exit(f"error: cannot derive GitHub owner/repo from origin {remote!r}")

def emit(k, v):
    print(f"{k}={shlex.quote(str(v))}")

def emit_arr(k, vals):
    print(f"{k}=(" + " ".join(shlex.quote(str(x)) for x in vals) + ")")

emit("NAME", name)
emit("TITLE", title)
emit("VERSION", version)
emit("REPO_SLUG", slug)
emit("WINDOWS_ARCHIVE", windows_archive)
emit("PACKAGE_SCRIPT", package_script)
emit("NOTES_FILE", notes_file)
emit("POST_RELEASE", post_release)
emit("PKGBUILD_NAME", pkgbuild)
emit_arr("BINS", bins)
emit_arr("BUILD_ARGS", build_args)
emit_arr("WINDOWS_BINS", windows_bins)
emit_arr("WINDOWS_BUILD_ARGS", windows_build_args)
emit_arr("MUSL_BINS", musl_bins)
emit_arr("MUSL_BUILD_ARGS", musl_build_args)
emit_arr("TEST_ARGS", test_args)
emit_arr("INCLUDE", include)
emit_arr("LINUX_INCLUDE", linux_include)
PY
)"

TAG="${tag_arg:-v$VERSION}"
if (( from_head && ! dry_run )); then
  echo "error: --head is for --dry-run only" >&2
  exit 2
fi
if [[ $TAG != "v$VERSION" ]]; then
  echo "error: tag is $TAG but Cargo.toml says $VERSION" >&2
  exit 1
fi

if (( ! dry_run )); then
  if [[ -n "$(git status --porcelain)" ]]; then
    echo "error: working tree is dirty; commit or stash changes before releasing" >&2
    exit 1
  fi
fi

# Verify extra_version_checks and notes_file against the source commit.
check_tree_metadata() {
  local dir="$1"
  python3 - "$dir" "$REPO_ROOT/release.toml" "$VERSION" "$TAG" <<'PY'
import os, re, sys, tomllib

src_dir, cfg_path, version, tag = sys.argv[1:5]
cfg = tomllib.load(open(cfg_path, "rb"))
cargo = tomllib.load(open(os.path.join(src_dir, "Cargo.toml"), "rb"))
cv = (
    cargo.get("workspace", {}).get("package", {}).get("version")
    or cargo.get("package", {}).get("version")
)
if cv != version:
    sys.exit(f"error: {tag} has Cargo.toml version {cv}, expected {version}")

for chk in cfg.get("extra_version_checks", []):
    rel = chk["file"]
    pat = chk["regex"]
    full = os.path.join(src_dir, rel)
    if not os.path.isfile(full):
        sys.exit(f"error: extra_version_checks file missing: {rel}")
    text = open(full, encoding="utf-8").read()
    m = re.search(pat, text)
    if not m:
        sys.exit(f"error: pattern {pat!r} did not match in {rel}")
    got = m.group(1)
    if got != version:
        sys.exit(f"error: {rel} says {got}, expected {version} (tag {tag})")

notes_tpl = cfg.get("notes_file", "")
if notes_tpl:
    notes_rel = notes_tpl.replace("{version}", version).replace("{tag}", tag)
    if not os.path.isfile(os.path.join(src_dir, notes_rel)):
        sys.exit(f"error: no release notes at {notes_rel}")
PY
}

# Check whether release already exists on GitHub before doing heavy work.
if (( ! dry_run )); then
  if gh release view "$TAG" -R "$REPO_SLUG" >/dev/null 2>&1; then
    echo "error: GitHub release $TAG already exists in $REPO_SLUG" >&2
    exit 1
  fi
fi

# Resolve tag without ever overwriting an existing tag.
created_tag=0
if (( from_head )); then
  REF="HEAD"
elif git rev-parse -q --verify "refs/tags/$TAG" >/dev/null 2>&1; then
  REF="$TAG"
elif [[ -n "$(git ls-remote --tags origin "refs/tags/$TAG")" ]]; then
  git fetch origin "refs/tags/$TAG:refs/tags/$TAG"
  REF="$TAG"
elif (( dry_run )); then
  REF="HEAD"
else
  # Validate metadata on HEAD before tagging.
  check_tree_metadata "$REPO_ROOT"
  git tag -a "$TAG" -m "$TITLE $VERSION"
  created_tag=1
  REF="$TAG"
fi

WORK_ROOT="/tmp/lamproom-release-${NAME}-${TAG}"
rm -rf "$WORK_ROOT"
mkdir -p "$WORK_ROOT/artifacts"
SRC_DIR="$WORK_ROOT/src"
ARTIFACTS="$WORK_ROOT/artifacts"

cleanup() {
  local rc=$?
  if [[ -d $SRC_DIR ]]; then
    git -C "$REPO_ROOT" worktree remove --force "$SRC_DIR" >/dev/null 2>&1 || true
  fi
  if (( rc != 0 && created_tag == 1 )); then
    # Remove the local tag only if it was never pushed.
    if [[ -z "$(git -C "$REPO_ROOT" ls-remote --tags origin "refs/tags/$TAG")" ]]; then
      git -C "$REPO_ROOT" tag -d "$TAG" >/dev/null 2>&1 || true
    fi
  fi
  if (( rc == 0 && dry_run == 0 )); then
    rm -rf "$WORK_ROOT"
  fi
}
trap cleanup EXIT

git worktree add --detach "$SRC_DIR" "$REF" >/dev/null
check_tree_metadata "$SRC_DIR"

echo "==> Releasing $REPO_SLUG $TAG (from $REF)"

# Run local checks on the exact tagged tree.
if (( ! skip_tests )); then
  echo "==> Running local checks (fmt, clippy, test)"
  (
    cd "$SRC_DIR"
    cargo fmt --all -- --check
    run_heavy cargo clippy --workspace --all-targets --locked -- -D warnings
    run_heavy cargo test --workspace --locked "${TEST_ARGS[@]}"
    if [[ -f deny.toml ]] && command -v cargo-deny >/dev/null 2>&1; then
      run_heavy cargo deny check bans licenses sources
    fi
  )
fi

# The build steps run tools/release-build.sh in the worktree, with this
# release's settings beside it.
cp "$SCRIPT_DIR/release-build.sh" "$SRC_DIR/.lamproom-release.sh"
LOCAL_DOCKERFILE="$DOCKERFILE"
LOCAL_CACHE="$CACHE_ROOT"
declare -p NAME VERSION BINS BUILD_ARGS INCLUDE LINUX_INCLUDE PACKAGE_SCRIPT \
  MUSL_BINS MUSL_BUILD_ARGS WINDOWS_BINS WINDOWS_BUILD_ARGS LOCAL_DOCKERFILE LOCAL_CACHE \
  >"$SRC_DIR/.lamproom-release.env"
OUT_DIR="$SRC_DIR/.yard-out"

# 1) Build Linux x86_64-unknown-linux-gnu in the builder image.
echo "==> Building Linux x86_64-unknown-linux-gnu in the builder image"
(cd "$SRC_DIR" && run_build bash .lamproom-release.sh linux-gnu)
mv "$OUT_DIR/${NAME}-x86_64-unknown-linux-gnu.tar.gz" "$ARTIFACTS/"

# 2) Optional static Linux musl build.
if (( ${#MUSL_BINS[@]} > 0 )); then
  echo "==> Building static x86_64-unknown-linux-musl"
  (cd "$SRC_DIR" && run_build bash .lamproom-release.sh musl)
  musl_dir="${NAME}-x86_64-unknown-linux-musl"
  for b in "${MUSL_BINS[@]}"; do
    out="$("$OUT_DIR/$musl_dir/$b" --version 2>&1 | head -n 1)"
    echo "  smoke (musl, here): $b --version -> $out"
    if [[ " $out " != *" $VERSION "* ]]; then
      echo "error: musl $b reported '$out', expected version $VERSION" >&2
      exit 1
    fi
  done
  tar -czf "$ARTIFACTS/$musl_dir.tar.gz" -C "$OUT_DIR" "$musl_dir"
  (cd "$ARTIFACTS" && sha256sum "$musl_dir.tar.gz" > "$musl_dir.tar.gz.sha256")
fi

# 3) Optional Windows x86_64-pc-windows-msvc build via cargo-xwin, smoke-tested
# under wine here.
if (( ${#WINDOWS_BINS[@]} > 0 )); then
  echo "==> Building Windows x86_64-pc-windows-msvc via cargo-xwin"
  (cd "$SRC_DIR" && run_build bash .lamproom-release.sh windows)
  dist="$OUT_DIR/dist-win"
  if command -v wine >/dev/null 2>&1; then
    for b in "${WINDOWS_BINS[@]}"; do
      case "$b" in
        *-tray|*-board|*-bar|*-dialog) ;;
        *)
          out="$(WINEDEBUG=-all wine "$dist/${b}.exe" --version 2>/dev/null | tr -d '\r' | head -n 1)"
          echo "  smoke (wine): ${b}.exe --version -> $out"
          if [[ " $out " != *" $VERSION "* ]]; then
            echo "error: windows ${b}.exe reported '$out', expected version $VERSION" >&2
            exit 1
          fi
          ;;
      esac
    done
  fi
  if [[ $WINDOWS_ARCHIVE == "zip" ]]; then
    (cd "$dist" && 7z a -bd "$ARTIFACTS/${NAME}-x86_64-pc-windows-msvc.zip" . >/dev/null)
  else
    tar -czf "$ARTIFACTS/${NAME}-x86_64-pc-windows-msvc.tar.gz" -C "$dist" .
  fi
fi

# 4) Checksums (main archives only, excluding .sha256 sidecars).
(
  cd "$ARTIFACTS"
  shopt -s nullglob
  archives=()
  for f in "${NAME}"-*.tar.gz "${NAME}"-*.zip; do
    [[ -s $f ]] || { echo "error: empty archive $f" >&2; exit 1; }
    archives+=("$f")
  done
  (( ${#archives[@]} > 0 )) || { echo "error: no archives built" >&2; exit 1; }
  sha256sum "${archives[@]}" > SHA256SUMS
  echo "==> Built artifacts:"
  ls -lh
  echo "==> SHA256SUMS:"
  cat SHA256SUMS
)

if (( dry_run )); then
  echo "==> Dry run complete; artifacts left in $ARTIFACTS"
  exit 0
fi

# 5) Push branch/tag and publish GitHub release.
echo "==> Pushing $TAG and publishing GitHub release $REPO_SLUG $TAG"
cur_branch="$(git branch --show-current)"
if [[ -n $cur_branch ]]; then
  git push origin "$cur_branch"
fi
git push origin "$TAG"

notes_args=(--generate-notes)
if [[ -n $NOTES_FILE ]]; then
  resolved_notes="${NOTES_FILE//\{version\}/$VERSION}"
  resolved_notes="${resolved_notes//\{tag\}/$TAG}"
  notes_args=(--notes-file "$SRC_DIR/$resolved_notes")
fi

gh release create "$TAG" "$ARTIFACTS"/* \
  --repo "$REPO_SLUG" \
  --title "$TITLE $VERSION" \
  "${notes_args[@]}" \
  --verify-tag

# 6) Optional post_release hook (runs on repo root, e.g., Formula/Scoop update).
if [[ -n $POST_RELEASE ]]; then
  echo "==> Running post_release hook"
  (
    cd "$REPO_ROOT"
    VERSION="$VERSION" TAG="$TAG" DIST_DIR="$ARTIFACTS" bash -euo pipefail -c "$POST_RELEASE"
  )
fi

# 7) Update lamproom-pkgbuilds and install locally on Arch.
if (( ! no_pkgbuild )) && [[ -n $PKGBUILD_NAME ]]; then
  if [[ -d $PKGBUILD_REPO ]]; then
    echo "==> Updating $PKGBUILD_REPO for $PKGBUILD_NAME"
    pkg_dir="lamproom-${PKGBUILD_NAME}-bin"
    old_ver="$(python3 -c 'import json, sys; d=json.load(open(sys.argv[1])); print(d.get(sys.argv[2], {}).get("version", "new"))' "$PKGBUILD_REPO/versions.json" "$PKGBUILD_NAME")"
    (
      cd "$PKGBUILD_REPO"
      ./update.py "$PKGBUILD_NAME"
      ./update.py --check
      # Light (makepkg of a -bin package), and it must run on Arch here.
      tools/build.sh "$pkg_dir"
      if ! git diff --quiet -- versions.json "$pkg_dir"; then
        git add versions.json "$pkg_dir"
        git commit -m "build: ${PKGBUILD_NAME} ${old_ver} -> ${VERSION}"
        git push origin main
      fi
    )
    if (( ! no_install )); then
      echo "==> Installing $pkg_dir locally"
      inst_work="$(mktemp -d "${TMPDIR:-/tmp}/lamproom-install.XXXXXX")"
      (
        trap 'rm -rf "$inst_work"' EXIT
        cp -R "$PKGBUILD_REPO/$pkg_dir" "$inst_work/$pkg_dir"
        cd "$inst_work/$pkg_dir"
        PKGDEST="$inst_work/out" SRCDEST="$inst_work/src" makepkg --nodeps --noconfirm
        sudo -n pacman -U --noconfirm "$inst_work/out"/*.pkg.tar.zst
      )
      for b in "${BINS[@]}"; do
        case "$b" in
          *-board|*-bar|*-tray|*-dialog) ;;
          *)
            got="$("/usr/bin/$b" --version 2>&1 | head -n 1)"
            echo "  installed: /usr/bin/$b --version -> $got"
            if [[ " $got " != *" $VERSION "* ]]; then
              echo "error: installed $b says '$got', expected $VERSION" >&2
              exit 1
            fi
            ;;
        esac
      done
      if command -v lamproom >/dev/null 2>&1; then
        echo "==> Reloading upgraded Lamproom binaries"
        lamproom session reload --upgraded || true
      fi
    fi
  else
    echo "warning: $PKGBUILD_REPO not found; skipping pkgbuild update" >&2
  fi
fi

echo "==> Done: $REPO_SLUG $TAG"
