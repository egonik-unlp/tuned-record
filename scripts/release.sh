#!/usr/bin/env bash
# release.sh — publishes the built app as a GitHub release, after checking that every file it
# uploads was built from the commit at the tip of the branch on GitHub.
#
#   scripts/release.sh                 release the current branch as v<version> (from Cargo.toml)
#   scripts/release.sh --build         build everything first, then release
#   scripts/release.sh --dry-run       check everything and show the plan; change nothing
#
# Options:
#   --branch NAME   release this branch (default: the current one)
#   --tag NAME      tag and release name (default: v<version>, the version at that commit)
#   --notes FILE    release notes (default: an existing release keeps its own)
#   --retag         the tag exists at another commit: move it to this build's commit
#   --draft         create the release as a draft
#   --yes           don't ask before publishing
#
# Every build carries the commit it was made from (build.rs: `tuned-record-build:<hash>`, with
# `-dirty` when its sources had uncommitted changes). This script reads that stamp out of each
# file it uploads — the Linux binary in its archive, loopback_check.exe, and the tuned-record.exe
# inside the setup program — and refuses unless every one names exactly the commit origin/<branch> points
# at, and the local branch is that same commit (pushed, nothing to pull).
#
# Uploads tuned-record-<version>-linux-x86_64.tar.gz (the Linux binary, executable, and the
# README), tuned-record-setup-<version>.exe (Windows), loopback_check.exe and SHA256SUMS. An existing release with the tag gets these files replaced and the build section
# of its notes rewritten; other files on it stay. Needs git, gh (logged in), 7z (p7zip-full),
# sha256sum; --build also needs what scripts/build-windows.sh needs.

set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"
cd "$ROOT"

fail() { echo "release: $*" >&2; exit 1; }
short() { git rev-parse --short "$1"; }

BRANCH="" TAG="" NOTES="" RETAG=false DRAFT=false BUILD=false DRY=false YES=false
while [ $# -gt 0 ]; do
  case "$1" in
    --branch) BRANCH="${2:?--branch needs a name}"; shift ;;
    --tag) TAG="${2:?--tag needs a name}"; shift ;;
    --notes) NOTES="${2:?--notes needs a file}"; shift ;;
    --retag) RETAG=true ;;
    --draft) DRAFT=true ;;
    --build) BUILD=true ;;
    --dry-run) DRY=true ;;
    --yes) YES=true ;;
    -h|--help) sed -n '2,/^$/s/^# \{0,1\}//p' "$0"; exit 0 ;;
    *) fail "unknown option $1 (see --help)" ;;
  esac
  shift
done
[ -z "$NOTES" ] || [ -f "$NOTES" ] || fail "no notes file $NOTES"

# 1. Prerequisites.
for tool in git gh 7z sha256sum; do
  command -v "$tool" >/dev/null || fail "missing: $tool (see the header of this script)"
done
gh auth status >/dev/null 2>&1 || fail "gh is not logged in: gh auth login"

# 2. The commit to release: the tip of the branch on GitHub, the same as the local branch.
if [ -z "$BRANCH" ]; then
  BRANCH="$(git symbolic-ref --short -q HEAD)" || fail "detached HEAD: pass --branch"
fi
git fetch --quiet origin "refs/heads/$BRANCH:refs/remotes/origin/$BRANCH" \
  || fail "origin has no branch $BRANCH: push it first"
COMMIT="$(git rev-parse "refs/remotes/origin/$BRANCH")"
LOCAL="$(git rev-parse -q --verify "refs/heads/$BRANCH")" || fail "no local branch $BRANCH"
if [ "$LOCAL" != "$COMMIT" ]; then
  if git merge-base --is-ancestor "$COMMIT" "$LOCAL"; then
    fail "$BRANCH has commits not on GitHub ($(short "$LOCAL") vs origin $(short "$COMMIT")): push first"
  else
    fail "$BRANCH ($(short "$LOCAL")) differs from origin/$BRANCH ($(short "$COMMIT")): pull or push first"
  fi
fi
VERSION="$(git show "$COMMIT:Cargo.toml" | sed -n 's/^version = "\(.*\)"/\1/p' | head -1)"
[ -n "$VERSION" ] || fail "no version in Cargo.toml at $(short "$COMMIT")"
TAG="${TAG:-v$VERSION}"

# 3. Build, if asked: from a checkout of exactly that commit, with no source changes.
if $BUILD; then
  [ "$(git rev-parse HEAD)" = "$COMMIT" ] \
    || fail "--build: check out $BRANCH ($(short "$COMMIT")) first"
  changes="$(git status --porcelain -- src examples vendor installer .cargo build.rs Cargo.toml Cargo.lock)"
  [ -z "$changes" ] || fail "--build: the sources have uncommitted changes:
$changes"
  cargo build --release --bin tuned-record
  "$SCRIPT_DIR/build-windows.sh"
fi

# 4. The files, and the commit each one was built from.
LINUX="$ROOT/target/release/tuned-record"
SETUP="$ROOT/target/windows/tuned-record-setup-$VERSION.exe"
LOOPBACK="$ROOT/target/windows/loopback_check.exe"
for f in "$LINUX" "$SETUP" "$LOOPBACK"; do
  [ -f "$f" ] || fail "missing ${f#"$ROOT"/}: build it, or pass --build"
done

WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT

stamp_of() {
  { grep -aoE 'tuned-record-build:([0-9a-f]{40}(-dirty)?|unknown)' "$1" || true; } \
    | awk -F: 'NR == 1 { print $2 }'
}

check_stamp() { # name file
  local s
  s="$(stamp_of "$2")"
  case "$s" in
    "") fail "$1 has no build stamp: it was built before build.rs existed. Rebuild it." ;;
    unknown) fail "$1 was built outside a git checkout. Rebuild it here." ;;
    "$COMMIT") echo "  ok  $1  built from $(short "$COMMIT")" ;;
    *-dirty) fail "$1 was built from $(short "${s%-dirty}") with uncommitted changes. Commit, push, and rebuild." ;;
    *)
      if git merge-base --is-ancestor "$s" "$COMMIT" 2>/dev/null; then
        fail "$1 was built from $(short "$s"), older than origin/$BRANCH ($(short "$COMMIT")). Rebuild it."
      else
        fail "$1 was built from ${s:0:12}, not on origin/$BRANCH ($(short "$COMMIT")). Rebuild it."
      fi ;;
  esac
}

# The Linux binary goes out as an archive: a bare file downloaded from GitHub isn't executable.
head -c 4 "$LINUX" | grep -q $'\x7fELF' || fail "${LINUX#"$ROOT"/} is not a Linux executable"
ARCH="$(uname -m)"
LINUX_DIR="tuned-record-$VERSION-linux-$ARCH"
mkdir -p "$WORK/$LINUX_DIR"
install -m 755 "$LINUX" "$WORK/$LINUX_DIR/tuned-record"
git show "$COMMIT:README.md" >"$WORK/$LINUX_DIR/README.md"
LINUX_TAR="$WORK/$LINUX_DIR.tar.gz"
tar -C "$WORK" --owner=0 --group=0 --sort=name -czf "$LINUX_TAR" "$LINUX_DIR"

echo "Checking the build against origin/$BRANCH ($(short "$COMMIT"))"
check_stamp "tuned-record (in $(basename "$LINUX_TAR"))" "$WORK/$LINUX_DIR/tuned-record"
check_stamp "loopback_check.exe" "$LOOPBACK"
7z x -y -o"$WORK/setup" "$SETUP" >/dev/null || fail "could not unpack ${SETUP#"$ROOT"/} with 7z"
INNER="$(find "$WORK/setup" -iname tuned-record.exe -print -quit)"
[ -n "$INNER" ] || fail "${SETUP#"$ROOT"/} holds no tuned-record.exe"
check_stamp "tuned-record.exe (in $(basename "$SETUP"))" "$INNER"

# 5. What would change on GitHub.
TAG_AT="$(git ls-remote origin "refs/tags/$TAG" "refs/tags/$TAG^{}" | awk 'END { print $1 }')"
if [ -z "$TAG_AT" ]; then
  tag_plan="create tag $TAG at $(short "$COMMIT")"
  MOVE_TAG=false
elif [ "$TAG_AT" = "$COMMIT" ]; then
  tag_plan="tag $TAG already at $(short "$COMMIT")"
  MOVE_TAG=false
elif $RETAG; then
  tag_plan="MOVE tag $TAG from $(short "$TAG_AT" 2>/dev/null || echo "${TAG_AT:0:7}") to $(short "$COMMIT")"
  MOVE_TAG=true
else
  fail "tag $TAG is at ${TAG_AT:0:12}, not $(short "$COMMIT"). Bump the version in Cargo.toml, pass --tag, or --retag to move it."
fi
if gh release view "$TAG" >/dev/null 2>&1; then
  EXISTS=true
  release_plan="update release $TAG: replace its files, rewrite its build notes"
else
  EXISTS=false
  release_plan="create release $TAG"
  if $DRAFT; then release_plan+=" (draft)"; fi
fi

ASSETS=("$LINUX_TAR" "$SETUP" "$LOOPBACK")
(cd "$WORK" && for f in "${ASSETS[@]}"; do
  printf '%s  %s\n' "$(sha256sum "$f" | cut -d' ' -f1)" "$(basename "$f")"
done) >"$WORK/SHA256SUMS"
ASSETS+=("$WORK/SHA256SUMS")

URL="$(gh repo view ${GH_REPO:+"$GH_REPO"} --json url -q .url)"
BASE=""
if [ -n "$NOTES" ]; then
  BASE="$(cat "$NOTES")"
elif $EXISTS; then
  BASE="$(gh release view "$TAG" --json body -q .body | sed '/<!-- build-info -->/,$d')"
fi
{
  if [ -n "${BASE//[[:space:]]/}" ]; then printf '%s\n\n' "$BASE"; fi
  echo "<!-- build-info -->"
  echo "**Build:** \`$BRANCH\` at [\`$(short "$COMMIT")\`]($URL/commit/$COMMIT) — every file below was checked to be built from this commit."
  echo
  echo "| File | SHA-256 |"
  echo "|---|---|"
  awk '{ printf "| %s | `%s` |\n", $2, $1 }' "$WORK/SHA256SUMS"
} >"$WORK/notes.md"

echo
echo "Release $TAG from $BRANCH at $(short "$COMMIT"): $(git log -1 --format=%s "$COMMIT")"
echo "  $tag_plan"
echo "  $release_plan"
for f in "${ASSETS[@]}"; do echo "  upload $(basename "$f")"; done
if $DRY; then
  echo
  echo "Dry run: nothing was changed. Notes would be:"
  sed 's/^/    /' "$WORK/notes.md"
  exit 0
fi
if ! $YES; then
  [ -t 0 ] || fail "not a terminal: pass --yes to publish without asking"
  read -r -p "Publish? [y/N] " answer
  [[ "$answer" =~ ^[Yy]$ ]] || fail "cancelled"
fi

# 6. Publish.
if $MOVE_TAG; then
  git tag -f "$TAG" "$COMMIT" >/dev/null
  git push --quiet --force origin "refs/tags/$TAG"
fi
if $EXISTS; then
  gh release upload "$TAG" "${ASSETS[@]}" --clobber
  gh release edit "$TAG" --notes-file "$WORK/notes.md"
else
  draft=()
  if $DRAFT; then draft=(--draft); fi
  gh release create "$TAG" "${ASSETS[@]}" --target "$COMMIT" --title "$TAG" \
    --notes-file "$WORK/notes.md" "${draft[@]}"
fi
echo "Published: $(gh release view "$TAG" --json url -q .url)"
