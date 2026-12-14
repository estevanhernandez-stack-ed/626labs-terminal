#!/usr/bin/env bash
# 626 Labs Agent: pre-commit secret scan (adapted from RoRoRo Ur Task).
# Fails the commit if a staged file holds a private key, a known token shape, or PFX bytes.
# Installed as a git pre-commit hook by .claude/hooks/install.ps1.
# This repo is public: a leaked key or token is public the moment it is pushed.

set -euo pipefail

red() { printf "\033[31m%s\033[0m\n" "$*" >&2; }
green() { printf "\033[32m%s\033[0m\n" "$*"; }

# SCAN_ALL=1 (CI mode): scan every tracked file instead of the staged diff. The hook protects
# this machine's commits. CI protects commits from machines without the hook and --no-verify bypasses.
if [ "${SCAN_ALL:-0}" = "1" ]; then
  staged=$(git ls-files)
else
  staged=$(git diff --cached --name-only --diff-filter=ACM)
fi
if [ -z "$staged" ]; then
  exit 0
fi

# Patterns are built from pieces so this file does not match its own scan.
pem_header="-----BEGIN [A-Z ]*PRIVATE"" KEY-----"
gh_token="\b(gh[pousr]_[A-Za-z0-9]{36,}|github_pat_[A-Za-z0-9_]{50,})\b"
aws_key="\b(AKIA|ASIA)[0-9A-Z]{16}\b"
bearer="[Bb]earer[[:space:]]+[A-Za-z0-9._~+/=-]{40,}"
generic="(api[_-]?key|secret|token|passw(or)?d)[\"']?[[:space:]]*[:=][[:space:]]*[\"'][A-Za-z0-9._~+/=-]{24,}[\"']"

violations=0

while IFS= read -r file; do
  [ -z "$file" ] && continue
  [ ! -f "$file" ] && continue

  # 1. Private-key and token shapes in text files (-I skips binary).
  for pat in "$pem_header" "$gh_token" "$aws_key" "$bearer" "$generic"; do
    if grep -qIE -e "$pat" -- "$file"; then
      red "[secret-scan] FAIL: $file matches a secret pattern. Keys, tokens and codes never go in the repo."
      violations=$((violations + 1))
      break
    fi
  done

  # 2. Private-key bundle by extension.
  case "$file" in
    *.pfx|*.p12|*.key|*.pem)
      red "[secret-scan] FAIL: $file is a private-key bundle. .gitignore must cover this."
      violations=$((violations + 1))
      ;;
  esac

  # 3. PKCS-12 ASN.1 header bytes inside a non-key-extension file.
  size=$(stat -c%s "$file" 2>/dev/null || stat -f%z "$file" 2>/dev/null || echo 0)
  if [ "$size" -gt 0 ] && [ "$size" -lt 10000000 ]; then
    if head -c 4 "$file" 2>/dev/null | xxd -p 2>/dev/null | grep -qE "^3082"; then
      red "[secret-scan] FAIL: $file starts with PKCS-12 ASN.1 header (0x3082...). It looks like a private key blob."
      violations=$((violations + 1))
    fi
  fi
done <<< "$staged"

if [ "$violations" -gt 0 ]; then
  red ""
  red "[secret-scan] $violations violation(s) found. Commit blocked."
  red "[secret-scan] If a finding is a documented placeholder (a clearly fake test fixture),"
  red "[secret-scan] discuss before bypassing. Do NOT --no-verify silently."
  exit 1
fi

green "[secret-scan] clean: no private keys, tokens or PFX bytes in scanned files."
exit 0
