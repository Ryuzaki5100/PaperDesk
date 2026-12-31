#!/usr/bin/env bash
# Puts a built program into a folder that Nix can download from, without what cache.nixos.org has already.
#   nix/cache.sh <store path or result> <folder> <file with the secret key>
set -euo pipefail
from=$(readlink -f "$1")
mkdir -p "$2/nar"
all=$(mktemp -d)
nix copy --to "file://$all?secret-key=$(realpath "$3")&compression=zstd" "$from"
for info in "$all"/*.narinfo; do
  code=$(curl -s -o /dev/null -w '%{http_code}' --retry 3 "https://cache.nixos.org/$(basename "$info")")
  case $code in
    200) ;;
    404 | 403)
      cp "$info" "$2/"
      cp "$all/$(sed -n 's/^URL: //p' "$info")" "$2/nar/"
      sed -n 's/^StorePath: /kept /p' "$info"
      ;;
    *) echo "cache.nixos.org answered $code"; exit 1 ;;
  esac
done
printf 'StoreDir: /nix/store\nWantMassQuery: 1\nPriority: 50\n' > "$2/nix-cache-info"
test -f "$2/$(basename "$from" | cut -c1-32).narinfo"
