#!/usr/bin/env bash
# Runs before every `apt-get update` in CI.
#
# actions/runner-images#15501 (open since 2026-12-09): on some AWS-hosted
# ubuntu-26.04 runners with image 20261207.23.1, cloud-init leaves
# /etc/apt/sources.list.d/ubuntu.sources empty. apt then only sees
# packages.microsoft.com and every Ubuntu package fails with "Unable to locate
# package" (PR #23's final gate stopped on python3-pil this way). Writing the
# standard Ubuntu source back fixes the machine, so do that when the file is
# there but empty; healthy machines are left alone.
#
# APT_SOURCES_FILE overrides the target (used to check the output off CI).
set -euo pipefail

sources="${APT_SOURCES_FILE:-/etc/apt/sources.list.d/ubuntu.sources}"
if [ ! -e "$sources" ] || [ -s "$sources" ]; then
  exit 0
fi

. /etc/os-release
codename="${VERSION_CODENAME:?no VERSION_CODENAME in /etc/os-release}"
key=""
for candidate in /usr/share/keyrings/ubuntu-archive-keyring.gpg /usr/share/keyrings/ubuntu-archive-keyring.pgp; do
  if [ -e "$candidate" ]; then
    key="$candidate"
    break
  fi
done

stanza() {
  printf 'Types: deb\nURIs: %s\nSuites: %s\nComponents: main restricted universe multiverse\n' "$1" "$2"
  if [ -n "$key" ]; then
    printf 'Signed-By: %s\n' "$key"
  fi
}

as_root=()
if [ "$(id -u)" -ne 0 ] && [ -z "${APT_SOURCES_FILE:-}" ]; then
  as_root=(sudo)
fi

{
  stanza http://archive.ubuntu.com/ubuntu/ "$codename $codename-updates $codename-backports"
  echo
  stanza http://security.ubuntu.com/ubuntu/ "$codename-security"
} | "${as_root[@]}" tee "$sources" >/dev/null

echo "::warning::$sources was empty (actions/runner-images#15501); wrote the standard Ubuntu $codename source back"
