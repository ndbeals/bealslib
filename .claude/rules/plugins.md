# Plugins

`.claude/settings.json` enables the plugins this project uses (superpowers, context7,
claude-md-management, ponytail, i-have-adhd). Enabling does not install: each clone runs
`bash scripts/install-ai-plugins.sh` once. Agents don't run it, because it installs software;
tell the user when a plugin shows as "enabled but not installed".
