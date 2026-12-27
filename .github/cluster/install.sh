#!/usr/bin/env bash
set -euo pipefail
tool=$1
case "$tool" in
  cargo-maelstrom) sha=cb1ce40aba4ec58ccd0129b39ce7b927d72a9b4e51663e3cbec78ab91944d2bf ;;
  maelstrom-worker) sha=bd308c0854e81dff90d65d1cb52b66cd7b947968dc9d28bdd2cbc20e58108954 ;;
  maelstrom-broker) sha=4d6590936cc4464d7d4a5caee011983b5096c520ca174ec13795a3d678679087 ;;
  maelstrom-admin) sha=1c5510ffd73fa0930723f20823f4c6fe2ce186cd7eeec0f8d2f19fe138a5268b ;;
  *) exit 1 ;;
esac
cd "$RUNNER_TEMP"
curl --fail --location --silent --show-error --retry 3 --max-time 60 \
  "https://github.com/maelstrom-software/maelstrom/releases/download/v0.14.0/$tool-x86_64-unknown-linux-gnu.tgz" -o tool.tgz
echo "$sha  tool.tgz" | sha256sum -c -
tar xzf tool.tgz "$tool"
sudo install -D -m 0755 "$tool" "/opt/ks-trial/$tool"
# Permit namespaces only for the verified executable on this ephemeral VM.
if [[ "$tool" == cargo-maelstrom || "$tool" == maelstrom-worker ]]; then
  if [[ $(cat /proc/sys/kernel/apparmor_restrict_unprivileged_userns 2>/dev/null || echo 0) == 1 ]]; then
    sudo apparmor_parser -r <<PROFILE
abi <abi/4.0>,
include <tunables/global>
profile ks-trial-$tool /opt/ks-trial/$tool flags=(unconfined) {
  userns,
}
PROFILE
  fi
fi
