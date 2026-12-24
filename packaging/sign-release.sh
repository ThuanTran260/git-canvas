#!/usr/bin/env bash
# Signs the Setup exe of a release, then checks the signature the way the app will.
#
#   packaging/sign-release.sh <secret-key-file> <setup-exe> <version>   password on standard input
#   packaging/sign-release.sh --verify <setup-exe> <version>            only the check
#
# The signature is written to <setup-exe>.minisig. The public keys come from
# packaging/update-keys.txt (or UPDATE_KEYS_FILE), minisign from PATH (or MINISIGN).
set -euo pipefail

minisign="${MINISIGN:-minisign}"
keys_file="${UPDATE_KEYS_FILE:-packaging/update-keys.txt}"

die() {
  echo "sign-release: $*" >&2
  exit 1
}

[ $# -eq 3 ] || die "Usage: sign-release.sh <secret-key-file>|--verify <setup-exe> <version>"
key="$1"
setup="$2"
version="$3"
[[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || die "version '$version' is not X.Y.Z"
[ -f "$setup" ] || die "no setup file at $setup"
signature="$setup.minisig"
# The app accepts a signature only with this trusted comment for the version it offers.
comment="git-canvas setup $version"

if [ "$key" != --verify ]; then
  # Whatever fails below, no signature stays behind to be uploaded.
  rm -f -- "$signature"
  trap '[ $? -eq 0 ] || rm -f -- "$signature"' EXIT
fi

[ -f "$keys_file" ] || die "no key list at $keys_file"
list="$(<"$keys_file")"
# An editor may put a byte order mark in front. The app ignores it, so this does too.
list="${list#$'\xef\xbb\xbf'}"
keys=()
while IFS= read -r line; do
  line="${line%%#*}"
  line="${line//[[:space:]]/}"
  [ -z "$line" ] || keys+=("$line")
done <<<"$list"
[ ${#keys[@]} -gt 0 ] || die "$keys_file holds no key"

if [ "$key" != --verify ]; then
  # minisign reads the password from the standard input of this script.
  "$minisign" -S -s "$key" -t "$comment" -x "$signature" -m "$setup"
fi

refusals=""
for public in "${keys[@]}"; do
  # -H: refuse the legacy format, as the app does.
  if said="$("$minisign" -V -H -P "$public" -x "$signature" -m "$setup" 2>&1)"; then
    found="$(printf '%s\n' "$said" | tr -d '\r' | sed -n 's/^Trusted comment: //p')"
    [ "$found" = "$comment" ] || die "the trusted comment is '$found', expected '$comment'"
    echo "sign-release: verified '$comment'"
    exit 0
  fi
  refusals+="$said"$'\n'
done
printf '%s' "$refusals" >&2
die "no key of $keys_file accepts $signature"
