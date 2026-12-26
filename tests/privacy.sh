#!/usr/bin/env bash
set -euo pipefail

invoked=$PWD
root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)

private_terms=${PRIVATE_TERMS_FILE:-}
if [ -n "$private_terms" ]; then
  if [ ! -e "$private_terms" ] && [ -e "$invoked/$private_terms" ]; then
    private_terms="$invoked/$private_terms"
  elif [ ! -e "$private_terms" ] && [ -e "$root/$private_terms" ]; then
    private_terms="$root/$private_terms"
  fi
  if [ ! -f "$private_terms" ]; then
    printf 'Cannot read the private terms file.\n' >&2
    exit 1
  fi
  private_terms="$(cd -- "$(dirname -- "$private_terms")" && pwd)/$(basename -- "$private_terms")"
fi

cd "$root"

files=()
while IFS= read -r -d '' file; do
  if [ -f "$file" ]; then
    if [ -z "$private_terms" ] || [ "$root/$file" != "$private_terms" ]; then
      files+=("$file")
    fi
  fi
done < <(git ls-files -z --cached --others --exclude-standard)

bad=0

if [ "${#files[@]}" -gt 0 ]; then
  email_pattern='[A-Za-z0-9._%+-]+@[A-Za-z0-9-]+(\.[A-Za-z0-9-]+)*\.[A-Za-z]{2,}'

  for file in "${files[@]}"; do
    while IFS= read -r hit; do
      if [ -z "$hit" ]; then
        continue
      fi
      line=${hit%%:*}
      address=${hit#*:}
      domain=${address##*@}
      domain=$(printf '%s' "$domain" | tr '[:upper:]' '[:lower:]')
      legacy=0
      case "$file" in
        plugins/sales-pipeline/shared/personal-exercise.md|tests/test_integration.py|tests/test_onboarding.py|tests/test_research.py|tests/test_workflow.py)
          legacy=1
          ;;
      esac
      case "$domain" in
        *.example|*.invalid|example.com|*.example.com) ;;
        *.example.org|example.org|*.example.test|example.test)
          if [ "$legacy" -ne 1 ]; then
            printf 'Email address outside reserved example domains: %s:%s\n' "$file" "$line" >&2
            bad=1
          fi
          ;;
        *)
          printf 'Email address outside reserved example domains: %s:%s\n' "$file" "$line" >&2
          bad=1
          ;;
      esac
    done < <(grep -IonE -e "$email_pattern" -- "$file" || true)
  done

  if [ -n "$private_terms" ]; then
    while IFS= read -r term || [ -n "$term" ]; do
      term=${term%$'\r'}
      case "$term" in
        *[![:space:]]*) ;;
        *) continue ;;
      esac
      while IFS= read -r file; do
        if [ -n "$file" ]; then
          printf 'Private term found in %s\n' "$file" >&2
          bad=1
        fi
      done < <(grep -IlF -e "$term" -- "${files[@]}" 2>/dev/null || true)
    done < "$private_terms"
  fi
fi

exit "$bad"
