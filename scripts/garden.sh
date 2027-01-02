#!/usr/bin/env bash
# Weed signals for a garden pass (docs/plans/garden.md): candidates to check, not verdicts.
set -uo pipefail
cd "$(dirname "$0")/.."

limit=${GARDEN_LIMIT:-25}
outside=("$HOME/.bone/libraries" "$HOME/projects/bone-catalog")
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

git ls-files 'crates/*.rs' | grep -v '/vendor/' > "$tmp/rs"
git ls-files 'runtime/*.lua' 'tests/*.lua' > "$tmp/lua"
git ls-files '*.md' '*.toml' '*.json' '*.yml' '*.sh' '*.js' '*.rc' '*.xml' '*.wgsl' '*.hlsl' \
  | grep -v '/vendor/' | cat - "$tmp/rs" "$tmp/lua" > "$tmp/text"
find "${outside[@]}" -type f \( -name '*.lua' -o -name '*.md' -o -name '*.json' \) 2>/dev/null > "$tmp/outside"

section() { printf '\n== %s\n' "$1"; }
cap() {
  awk -v n="$limit" 'NR <= n { print "  " $0 }
    END { if (NR > n) printf "  ... %d more (GARDEN_LIMIT=%d shows all)\n", NR - n, NR; if (NR == 0) print "  none" }'
}
words() { xargs -d '\n' cat 2>/dev/null | grep -oE '[A-Za-z_][A-Za-z0-9_]*'; }
{ words < "$tmp/text"; words < "$tmp/outside"; } | sort | uniq -c | awk '{ print $2, $1 }' > "$tmp/freq"
members() { xargs -d '\n' cat 2>/dev/null | tr "\"'" '..' | grep -oE '[.:][A-Za-z_][A-Za-z0-9_]*' | cut -c2-; }
{ members < "$tmp/text"; members < "$tmp/outside"; } | sort | uniq -c | awk '{ print $2, $1 }' > "$tmp/members"
once() { awk 'NR == FNR { c[$1] = $2; next } c[$1] <= 1 { $1 = $1; print }' "${1:-$tmp/freq}" -; }

section "Unused dependencies (cargo machete)"
if command -v cargo-machete > /dev/null; then
  cargo machete 2>/dev/null | grep -vE '^(Analyzing|Done|cargo-machete|$)' | cap
else
  echo "  cargo-machete not installed"
fi

section "Rust pub items named nowhere else (name file:line kind)"
xargs -d '\n' grep -nE '^\s*pub(\([a-z]+\))?\s+(async\s+)?(unsafe\s+)?(fn|struct|enum|trait|type|const|static)\s+[A-Za-z_]' < "$tmp/rs" \
  | sed -E 's/^([^:]+:[0-9]+):.*pub(\([a-z]+\))?\s+(async\s+)?(unsafe\s+)?(fn|struct|enum|trait|type|const|static)\s+([A-Za-z_][A-Za-z0-9_]*).*/\6 \1 \5/' \
  | once | cap

section "Lua exports never read as .name, :name or a string, here or in ~/.bone/libraries and bone-catalog (name file:line)"
xargs -d '\n' grep -nE '^\s*(function\s+[A-Za-z_][A-Za-z0-9_.]*[.:][A-Za-z_][A-Za-z0-9_]*\s*\(|[A-Z][A-Za-z0-9_]*\.[A-Za-z_][A-Za-z0-9_]*\s*=[^=])' < "$tmp/lua" \
  | sed -E 's/^([^:]+:[0-9]+):\s*(function\s+)?[A-Za-z_][A-Za-z0-9_.]*[.:]([A-Za-z_][A-Za-z0-9_]*).*/\3 \1/' \
  | once "$tmp/members" | cap

section "Lua local functions never used in their own file"
while read -r f; do
  grep -oE '^\s*local\s+(function\s+[A-Za-z_][A-Za-z0-9_]*|[A-Za-z_][A-Za-z0-9_]*\s*=\s*function)' "$f" \
    | sed -E 's/^\s*local\s+(function\s+)?([A-Za-z_][A-Za-z0-9_]*).*/\2/' | sort -u \
    | while read -r name; do
        [ "$(grep -cw "$name" "$f")" -le 1 ] && echo "$f $name"
      done
done < "$tmp/lua" | cap

section "Lua modules nothing requires by name"
grep '^runtime/lua/' "$tmp/lua" | while read -r f; do
  m=${f#runtime/lua/}; m=${m%.lua}; m=${m%/init}; m=${m//\//.}
  n=$({ xargs -d '\n' grep -lF "$m" < "$tmp/text"; xargs -d '\n' grep -lF "$m" < "$tmp/outside"; } 2>/dev/null \
    | grep -cvxF "$f")
  [ "$n" -eq 0 ] && echo "$f ($m)"
done | cap

section "Rust comments other than SAFETY (docs/testing.md: Rust code has no comments)"
xargs -d '\n' awk '
  FNR == 1 { blk = 0 }
  /^[[:space:]]*\/\// { if (!blk) { blk = 1; safe = ($0 ~ /SAFETY:/) } if (!safe) n[FILENAME]++; next }
  { blk = 0 }
  /[;{}),][[:space:]]*\/\/[ \/!]/ && !/"[^"]*\/\/[^"]*"/ { n[FILENAME]++ }
  END { for (f in n) { t += n[f]; print n[f], f } print t + 0, "TOTAL" }' < "$tmp/rs" | sort -rn | cap

section "Lint escapes"
xargs -d '\n' grep -nE '#!?\[(allow|expect)\((dead_code|unused)' < "$tmp/rs" | cap

section "Debug leftovers and markers"
cat "$tmp/rs" "$tmp/lua" | xargs -d '\n' grep -nE '\b(dbg|todo|unimplemented)!\(|\b(TODO|FIXME|XXX|HACK)\b' | cap

section "Ignored tests"
xargs -d '\n' grep -c '#\[ignore' < "$tmp/rs" | grep -v ':0$' | cap

section "Assets no text file names"
git ls-files '*.png' '*.jpg' '*.svg' '*.ico' '*.ttf' '*.otf' '*.wgsl' '*.hlsl' | grep -v '/vendor/' | while read -r f; do
  [ -z "$(xargs -d '\n' grep -lF "$(basename "$f")" < "$tmp/text" 2>/dev/null)" ] && echo "$f"
done | cap

section "Docs naming repo paths that no longer exist (doc: count, first few)"
git ls-files '*.md' | grep -v '/vendor/' | while read -r f; do
  miss=$(grep -oE '(^|[^A-Za-z0-9_./~-])(crates|runtime|scripts|tests|docs|npm)/[A-Za-z0-9_./-]*[A-Za-z0-9_]' "$f" \
    | sed -E 's/^[^a-z]//' | sort -u \
    | while read -r p; do [ -e "$p" ] || compgen -G "crates/*/$p" > /dev/null || echo "$p"; done)
  [ -n "$miss" ] && echo "$f: $(echo "$miss" | wc -l) ($(echo "$miss" | head -3 | tr '\n' ' '))"
done | cap

section "Plans (last change, open and closed items)"
for f in docs/plans/*.md; do
  [ -e "$f" ] || continue
  echo "$(git log -1 --format=%cs -- "$f") $f open=$(grep -cE '^\s*- \[ \]' "$f") closed=$(grep -cE '^\s*- \[[x-]\]' "$f")"
done | sort | cap

section "Largest files (over 1200 lines)"
cat "$tmp/rs" "$tmp/lua" | xargs -d '\n' wc -l | awk '$2 != "total" && $1 > 1200' | sort -rn | cap

section "Repo root entries git does not track"
for e in $(ls -A); do
  case "$e" in .git | target) continue ;; esac
  [ -n "$(git ls-files -- "$e" | head -1)" ] && continue
  if [ -d "$e" ] && [ -z "$(ls -A "$e")" ]; then echo "$e (empty)";
  elif git check-ignore -q "$e"; then echo "$e (ignored)"; else echo "$e (untracked)"; fi
done | cap

section "Branches merged into main (and their worktrees)"
git branch --merged main --format='%(refname:short) %(worktreepath)' | grep -vE '^(main|garden-[0-9]+) ' | cap

section "Active branches: hands off the files they change"
git branch --no-merged main --format='%(refname:short)' | while read -r b; do
  echo "$b ($(git log -1 --format=%cr "$b")): $(git diff --name-only "main...$b" | tr '\n' ' ')"
done | cap
