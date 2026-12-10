#!/usr/bin/env bash
set -euo pipefail

script_dir=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
root=$(cd "$script_dir/../.." && pwd)
source "$root/packaging/scripts/channel-lib.sh"

gh release download "$TAG" --repo jishnuteegala/stalelink --pattern stalelink.rb --dir .
git clone "https://x-access-token:${GH_TOKEN}@github.com/jishnuteegala/homebrew-tap.git" tap
update_homebrew_tap tap stalelink.rb "${TAG#v}"
git -C tap push
