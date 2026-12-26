#!/bin/sh
# Writes README.md from source.txt. With the word "show" it prints the page and
# writes nothing. The repository's public address is in address.txt, and nowhere
# else. GitHub names a ZIP after the repository and the branch. The Railway part
# and its two links come from railway.txt.
set -eu
cd "$(dirname "$0")"
setting() { sed -n "s/^$1=//p" railway.txt; }
template=$(setting template) referral=$(setting referral)
# The page says a link of ours is paid, so it needs the link that pays.
if [ -n "$template" ] && [ -z "$referral" ]; then echo "railway.txt has a template and no referral code." >&2; exit 2; fi
case $template$referral in *[!A-Za-z0-9_-]*) echo "A code in railway.txt has a letter it can't have." >&2; exit 2 ;; esac
page() {
  address=$(cat address.txt)
  awk -v template="$template" -v referral="$referral" -v address="$address" -v folder="${address##*/}-main" '
    /^<!-- (both|railway|without) -->$/ { part = $2; next }
    part == "" || part == "both" || part == (template == "" ? "without" : "railway") { gsub(/\{\{address\}\}/, address); gsub(/\{\{zip\}\}/, folder ".zip"); gsub(/\{\{folder\}\}/, folder); gsub(/\{\{template\}\}/, template); gsub(/\{\{referral\}\}/, referral); print }
  ' source.txt
}
if [ "${1:-}" = show ]; then page; else page > ../README.md; fi
