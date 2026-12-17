#!/usr/bin/env bash
# Installs, for you in this project (local scope), the plugins that .claude/settings.json
# enables. Settings only turn a plugin on; each clone has to install it once. Read it, then run:
# bash scripts/install-ai-plugins.sh
set -euo pipefail

known=$(claude plugin marketplace list 2>/dev/null || true)
add_marketplace() { # <github repo> <marketplace name>
  grep -qw -- "$2" <<<"$known" || claude plugin marketplace add "$1"
}
add_marketplace anthropics/claude-plugins-official claude-plugins-official
add_marketplace DietrichGebert/ponytail ponytail
add_marketplace ayghri/i-have-adhd i-have-adhd

failed=0
for plugin in \
  superpowers@claude-plugins-official \
  context7@anthropic-plugin-directory \
  claude-md-management@anthropic-plugin-directory \
  ponytail@ponytail \
  i-have-adhd@i-have-adhd; do
  # claude prints why it failed; keep going so the other plugins still install, then say it failed.
  claude plugin install "$plugin" --scope local || { echo "could not install $plugin: see the error above" >&2; failed=1; }
done
exit "$failed"
