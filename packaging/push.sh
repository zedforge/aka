#!/bin/sh
# Commits and pushes everything in a checked-out tap or bucket, if it changed.
#
#   packaging/push.sh <folder> <message>
set -eu
cd "$1"
git config user.name "Zouhair Loucif"
git config user.email "26085706+zeuslcf@users.noreply.github.com"
git add -A
if git diff --cached --quiet; then
  echo "Already up to date."
  exit 0
fi
git commit -qm "$2"
git push
