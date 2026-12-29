#!/usr/bin/env bash
# nix run .#update: raises Chromium to the newest stable version that has a cef crate and an engine with H.264.
# Everything happens in a copy, so a failed step changes nothing here. Needs a signed-in gh.
set -euo pipefail

cd "$(git rev-parse --show-toplevel)"
tmp=$(mktemp -d)
notice=
trap 'rm -rf "$tmp"; [ -z "$notice" ] || printf "\nWarning: %s\n" "$notice" >&2' EXIT

distro=Devolutions/cef-distro
cdn=https://cef-builds.spotifycdn.com
nix() { command nix --extra-experimental-features 'nix-command flakes' "$@"; }
get() { curl -fsS --retry 3 "$1"; }

current=$(sed -n 's/^cef = "=\(.*\)"$/\1/p' Cargo.toml)
[ -n "$current" ] || { echo 'Cargo.toml has no line like: cef = "=1.2.3"' >&2; exit 1; }

get $cdn/index.json > "$tmp/official"
get https://index.crates.io/3/c/cef > "$tmp/crates"
get 'https://versionhistory.googleapis.com/v1/chrome/platforms/linux/channels/stable/versions/all/releases?filter=endtime=none' > "$tmp/chrome"
gh release list -R $distro -L 100 --exclude-drafts --exclude-pre-releases --json tagName > "$tmp/distro"

jq -n --arg current "$current" --slurpfile official "$tmp/official" --slurpfile crates "$tmp/crates" \
  --slurpfile chrome "$tmp/chrome" --slurpfile distro "$tmp/distro" '
  def number: split(".") | map(tonumber);
  ($distro[0] | map(.tagName | capture("^v(?<cef>[0-9.]+)(-(?<build>[0-9]+))?$")) | sort_by(.build // "0" | tonumber)
    | map({key: .cef, value: ("v" + .cef + if .build then "-" + .build else "" end)}) | from_entries) as $tags
  | ($official[0].linux64.versions | map(select(.channel == "stable") | . as $version | .files[] | select(.type == "minimal")
    | {key: ($version.cef_version | split("+")[0]), value: {name, sha1, chromium: $version.chromium_version}}) | from_entries) as $stable
  | [$crates[] | select(.yanked | not) | .vers | split("+") | select(.[0] | test("^[0-9.]+$"))
    | {crate: .[0], cef: .[1], tag: $tags[.[1] // ""]} + ($stable[.[1] // ""] // empty)
    | select((.crate | number) >= ($current | number))] | sort_by(.crate | number)
  | {
      newest: last,
      usable: (map(select(.tag)) | last),
      chrome: ($chrome[0].releases | map(.version) | max_by(number))
    }
  | .chromium = (.usable // {chromium: "0"}).chromium
  | .blocked = (.newest != null and (.newest.chromium | number) > (.chromium | number))
  | .behind = ((.chrome | number) > (.chromium | number))' > "$tmp/plan"
plan() { jq -r "$1" "$tmp/plan"; }

if [ "$(plan .blocked)" = true ]; then
  notice=$(plan '"Chromium \(.newest.chromium) is out and probably fixes security problems, but '$distro' has no engine of CEF \(.newest.cef) yet. The official engine is ready, without H.264 and AAC: see the README."')
  [ -z "${GITHUB_OUTPUT:-}" ] || echo "blocked=$notice" >> "$GITHUB_OUTPUT"
elif [ "$(plan .behind)" = true ]; then
  notice=$(plan '"Chromium \(.chrome) is out and probably fixes security problems, but there is no stable CEF with a cef crate for it yet. The newest one has Chromium \(.chromium)."')
fi

if [ "$(plan .usable)" = null ]; then
  echo "Nothing new: no engine matches cef $current or a newer version."
  exit
fi
IFS=$'\t' read -r crate cef tag name sha1 < <(plan '.usable | [.crate, .cef, .tag, .name, .sha1] | @tsv')
url=https://github.com/$distro/releases/download/$tag/cef-$cef-linux-x64.tar.xz
if [ "$crate" = "$current" ] && [ "$url" = "$(jq -r .codecs.url packaging/engines.json)" ]; then
  echo "Nothing new: cef $current with the engine $tag is the newest usable version."
  exit
fi

echo "Raising cef from $current to $crate, with the engine $tag"
# fetch <url>: prints its hash and where it is
fetch() { nix store prefetch-file --json "$1" | jq -r '"\(.hash) \(.storePath)"'; }
read -r hash archive < <(fetch "$url")
gh attestation verify "$archive" -R $distro --signer-workflow $distro/.github/workflows/release.yml
read -r official_hash official_archive < <(fetch "$cdn/$name")
sha1sum --check --quiet <<< "$sha1  $official_archive"

copy=$tmp/litura
mkdir "$copy"
git ls-files -z --cached --others --exclude-standard | tar -c --null -T - | tar -x -C "$copy"
(
  cd "$copy"
  sed -i "s/^cef = .*/cef = \"=$crate\"/" Cargo.toml
  cargo update --quiet --package cef
  jq -n --arg url "$url" --arg hash "$hash" --arg official_url "$cdn/$name" --arg official_hash "$official_hash" \
    '{codecs: {$url, $hash}, official: {url: $official_url, hash: $official_hash}}' > packaging/engines.json
  nix flake check --print-build-logs "path:$copy"
)
cp "$copy/Cargo.toml" "$copy/Cargo.lock" .
cp "$copy/packaging/engines.json" packaging/
echo "Raised cef to $crate. Try the browser's own pages before you commit: see AGENTS.md."
