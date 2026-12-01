#!/usr/bin/env bash
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root"
allow=scripts/test-sleeps.allow
pattern='(\bsleep\(|thread::sleep|bone\.sleep)'

counts() {
  git ls-files 'crates/*.rs' \
    | grep -v '/vendor/' \
    | grep -E '(/tests/|tests?\.rs$)' \
    | while read -r f; do
        n=$(grep -cE "$pattern" "$f" || true)
        if [ "$n" -gt 0 ]; then echo "$f $n"; fi
      done
}

if [ "${1:-}" = "--update" ]; then
  counts > "$allow"
  echo "wrote $allow"
  exit 0
fi

status=0
while read -r f n; do
  allowed=$(awk -v f="$f" '$1 == f { print $2 }' "$allow")
  allowed=${allowed:-0}
  if [ "$n" -gt "$allowed" ]; then
    echo "$f: $n fixed sleeps, $allowed allowed. Wait for a condition instead (until_within, a deadline loop, settle)."
    grep -nE "$pattern" "$f" | sed 's/^/  /'
    status=1
  fi
done < <(counts)
exit $status
