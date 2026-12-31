#!/usr/bin/env bash
# The version stands in three files, and in the tag of a release: check-version.sh [tag]
set -euo pipefail
cd "$(dirname "$0")/.."
version=$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -1)
windows=$(sed -n 's/.*<Version>\(.*\)<\/Version>.*/\1/p' windows-app/Directory.Build.props)
mac=$(sed -n 's/.*MARKETING_VERSION = \(.*\);/\1/p' macos-app/StudyPal.xcodeproj/project.pbxproj | sort -u)
echo "Cargo.toml $version, Windows $windows, Mac $mac${1:+, tag $1}"
[[ -n $version && $windows == "$version" && $mac == "$version" && ${1:-v$version} == "v$version" ]]
