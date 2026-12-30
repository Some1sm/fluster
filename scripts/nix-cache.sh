#!/usr/bin/env bash

# Builds Fluster with Nix and uploads the result, so that others download it instead of compiling it.
#
#   scripts/nix-cache.sh [remote]
#
# The cache is the branch `nix-cache` of a git remote (`forgejo` if you don't name one). Nix reads it through the
# address that the server has for raw files, such as https://git.example/me/fluster/raw/branch/nix-cache. Do this
# before you push a release, so that nobody gets the release while its build is missing.
#
# This doesn't run the tests, because they'd have to be compiled a second time. Run `cargo test` yourself first.
#
# To build with a newer nixpkgs, run `nix flake update` first and commit flake.lock.
#
# Every build is signed with the key in $NIX_CACHE_KEY. Make one with
#   nix key generate-secret --key-name fluster-1 > file
# and keep it to yourself: whoever has it can sign programs that your computers will trust.
# `nix key convert-secret-to-public < file` prints the part for `trusted-public-keys`.

set -euo pipefail
cd "$(dirname "$(readlink -f "$0")")/.."

REMOTE=${1:-forgejo}
KEY=${NIX_CACHE_KEY:-${XDG_CONFIG_HOME:-$HOME/.config}/nix-cache/fluster.key}
UPSTREAM=https://cache.nixos.org
KEEP=5 # builds

[ -r "$KEY" ] || { echo "There's no key in $KEY, see the top of this script." >&2; exit 1; }
# Nix builds what is in the folder, and the cache should have what people get from git.
[ -z "$(git status --porcelain)" ] || { echo "Commit your changes first." >&2; exit 1; }

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir "$work/new" "$work/branch"

out=$(nix build --no-link --print-out-paths .#default)
echo "Built $out"

# Most of what Fluster needs is in the official cache. That doesn't have to be uploaded again.
mapfile -t paths < <(nix-store --query --requisites "$out") # Sorted: what a path needs comes before it.
hashes=()
for path in "${paths[@]}"; do
	name=${path#/nix/store/}
	hashes+=("${name%%-*}")
done
# `nix copy` checks that everything a path needs is there, so these go next to ours.
list=$(IFS=,; echo "${hashes[*]}")
curl --silent --show-error --retry 3 --parallel --output "$work/new/#1.narinfo" \
	--write-out '%{http_code} %{url}\n' "$UPSTREAM/{$list}.narinfo" > "$work/answers"
ours=()
for i in "${!paths[@]}"; do
	hash=${hashes[$i]}
	code=$(sed -n "s|^\([0-9]*\) .*/$hash\.narinfo\$|\1|p" "$work/answers")
	case $code in
		200) ;;
		403 | 404)
			rm "$work/new/$hash.narinfo" # The error page
			ours+=("${paths[$i]}")
			;;
		*) echo "$UPSTREAM answered '$code' for ${paths[$i]}" >&2; exit 1 ;;
	esac
done
[ ${#ours[@]} -gt 0 ] || { echo "All of it is in the official cache."; exit 0; }
nix copy --no-recursive --to "file://$work/new?secret-key=$KEY&compression=xz" "${ours[@]}"

# The branch as it is now, without the builds that are too old. `builds` has one line for each: its narinfo files.
if git fetch --quiet "$REMOTE" nix-cache 2>/dev/null; then
	git archive FETCH_HEAD | tar -x -C "$work/branch"
fi
cd "$work/branch"
mkdir -p nar
touch builds
line=
for path in "${ours[@]}"; do
	name=${path#/nix/store/}
	line+="${name%%-*} "
done
{ grep -vxF "$line" builds || true; echo "$line"; } | tail -n "$KEEP" > "$work/builds"
mv "$work/builds" builds

for path in "${ours[@]}"; do
	name=${path#/nix/store/}
	cp "$work/new/${name%%-*}.narinfo" .
	cp "$work/new/$(sed -n 's/^URL: //p' "${name%%-*}.narinfo")" nar/
done
for file in *.narinfo; do
	grep -qwF "${file%.narinfo}" builds || rm "$file"
done
for file in nar/*; do
	grep -qxF "URL: $file" ./*.narinfo || rm "$file"
done
# After the official cache (40), which is faster.
printf 'StoreDir: /nix/store\nWantMassQuery: 1\nPriority: 50\n' > nix-cache-info
cat > README.md <<'EOF'
Builds of Fluster for Nix, made by `scripts/nix-cache.sh`. This branch only ever has one commit.
EOF

# One commit without a history, so that old builds don't pile up on the server.
export GIT_DIR
GIT_DIR=$(git -C "$OLDPWD" rev-parse --absolute-git-dir)
export GIT_INDEX_FILE=$work/index GIT_WORK_TREE=$work/branch
git add --all --force .
commit=$(git commit-tree "$(git write-tree)" -m "Fluster ${out##*-fluster-}")
git push --force "$REMOTE" "$commit:refs/heads/nix-cache"
echo "Uploaded:"
printf '  %s\n' "${ours[@]}"
