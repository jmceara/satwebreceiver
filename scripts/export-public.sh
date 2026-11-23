#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Builds a public copy of the repository: the complete commit history, rewritten so that it
# carries only what the application needs (source, tests, documentation, build scripts): no
# assistant-instruction files, no task plan, no mock-ups or capture samples, no names of the
# maintainer's private test hosts, and one public author identity.
# The working repository is never modified; the copy is made in a new directory.
#
# Usage: scripts/export-public.sh <output-directory> [public-remote-url]
# Requires: git and git-filter-repo (https://github.com/newren/git-filter-repo).
#
# Then review the copy and push it (see the end of the output).

set -euo pipefail

OUT="${1:?usage: export-public.sh <output-directory> [public-remote-url]}"
REMOTE="${2:-}"
SRC="${SWR_EXPORT_SOURCE:-$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)}"
PUBLIC_NAME="Jonis Maurin Ceará"
PUBLIC_EMAIL="jmceara@gmail.com"

command -v git-filter-repo >/dev/null 2>&1 || { echo "git-filter-repo is not installed" >&2; exit 1; }
[ ! -e "$OUT" ] || { echo "$OUT already exists; choose a new directory" >&2; exit 1; }

# A fresh clone, so filter-repo runs on a repository with no remote and no local-only state.
git clone --no-local --quiet "$SRC" "$OUT"
cd "$OUT"
git remote remove origin

PATHS="$(mktemp)"
REPLACE="$(mktemp)"
trap 'rm -f "$PATHS" "$REPLACE"' EXIT

# 1. Files for AI assistants: dropped from every commit.
cat > "$PATHS" <<'EOF'
literal:AGENTS.md
literal:tasks
literal:goes_config_samples
literal:samples
literal:capture-goes19.sh
literal:capture-text-watch.sh
literal:docs/frontend/mockups
literal:docs/development/remote-boards-ssh.md
literal:docs/development/traceability.md
literal:CLAUDE.md
literal:GEMINI.md
literal:.cursorrules
glob:.claude/**
glob:.cursor/**
glob:.gemini/**
glob:.github/copilot-instructions.md
EOF

# 2. Text rewritten in every commit. Links to the removed AGENTS.md become plain text; the maintainer's
#    private test hosts and LAN address are replaced by neutral names.
cat > "$REPLACE" <<'EOF'
regex:\[([^\]]*)\]\([^)\s]*(?:AGENTS\.md|tasks/|goes_config_samples|mockups/|capture-[a-z0-9-]*\.sh|remote-boards-ssh\.md|traceability\.md)[^)\s]*\)==>\1
literal:192.0.2.10==>192.0.2.10
literal:pi-server-1==>pi-server-1
literal:pi-station-2==>pi-station-2
literal:pi-station-3==>pi-station-3
literal:station.lan==>station.lan
literal:pi-station==>pi-station
literal:TestStation==>TestStation
literal:id_ed25519_example==>id_ed25519_example
EOF

# 3. One public author identity for every commit (author and committer).
MAILMAP="$(mktemp)"
trap 'rm -f "$PATHS" "$REPLACE" "$MAILMAP"' EXIT
git log --all --format='%ae%n%ce' | sort -u | while read -r mail; do
    echo "$PUBLIC_NAME <$PUBLIC_EMAIL> <$mail>"
done > "$MAILMAP"

git filter-repo --force --invert-paths --paths-from-file "$PATHS" --replace-text "$REPLACE" --mailmap "$MAILMAP"

# 4. Verify: nothing left in any commit.
echo "--- verification (every line below must be empty)"
git log --all --name-only --format= | sort -u | grep -iE '(^|/)(agents|claude|gemini)\.md$|^\.(claude|cursor|gemini)/' || true
git grep -lIE 'pi-server-1|pi-station|192\.168\.22\.19|TestStation|id_ed25519_example' $(git rev-list --all) -- . 2>/dev/null | head -5 || true
echo "--- end verification"

if [ -n "$REMOTE" ]; then
    git remote add origin "$REMOTE"
    echo "Remote added. Review, then: git -C '$OUT' push -u origin main"
else
    echo "Copy ready in $OUT. Add the remote and push: git remote add origin <url> && git push -u origin main"
fi
