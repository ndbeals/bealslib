#!/bin/sh
# Keeps machine-specific paths, personal mail addresses and non-noreply commit emails out of
# commits and out of the remote. Looks only at what a change ADDS. Allowed: a file listed in
# allow-paths, or a line that carries `path-ok`.
#   check-paths.sh staged           what is staged            (pre-commit)
#   check-paths.sh commits <args>   the commits `git log <args>` lists   (check-push.sh, CI)
# Set up once per clone: `mise run hooks`.
set -u
here=$(cd "$(dirname "$0")" && pwd)
mode=${1:-}
shift || true

export PATH_GUARD_ALLOW=${PATH_GUARD_ALLOW:-$here/allow-paths}
PATH_GUARD_EMAIL_RE=$(tr -d '\r' < "$here/allowed-emails") # \r: a checkout with CRLF
export PATH_GUARD_EMAIL_RE
# The user name check is for this machine; CI's runner name would only cause false hits.
if [ -z "${CI:-}" ]; then export PATH_GUARD_USER=${USERNAME:-${USER:-}}; else export PATH_GUARD_USER=; fi
# Nor does a stock account name say who the user is, and it is a word that files need.
case "$PATH_GUARD_USER" in
root | [Uu]ser | [Aa]dmin | Administrator | ubuntu | debian | runner | vscode | node) PATH_GUARD_USER= ;;
esac
# Bytes, not characters: macOS's awk stops at text that isn't valid in the locale's encoding.
export LC_ALL=C

status=0
case "$mode" in
staged)
    # The identity the commit is about to get.
    for kind in AUTHOR COMMITTER; do
        email=$(git var "GIT_${kind}_IDENT" 2>/dev/null | sed -n 's/.*<\(.*\)>.*/\1/p')
        if [ -n "$email" ] && ! printf '%s\n' "$email" | grep -Eq "$PATH_GUARD_EMAIL_RE"; then
            echo "path-guard: git identity: $kind email is not a noreply address: $email" >&2
            status=1
        fi
    done
    # The commit email isn't in the diff, so the awk script is told not to check emails here.
    # Captured first, not piped: POSIX sh (dash) has no pipefail, and a failing git must count.
    out=$(git diff --cached -U0 --no-color --no-ext-diff --diff-filter=ACMR) || status=1
    printf '%s\n' "$out" | PATH_GUARD_EMAIL_RE= awk -f "$here/check-paths.awk" || status=1
    ;;
commits)
    out=$(git log -p -U0 --no-color --no-ext-diff --format='@@COMMIT %H %ae %ce' "$@") || status=1
    printf '%s\n' "$out" | awk -f "$here/check-paths.awk" || status=1
    ;;
*)
    echo "usage: check-paths.sh staged | commits <git log args>" >&2
    exit 2
    ;;
esac

if [ "$status" -ne 0 ]; then
    echo "path-guard: use a relative path (../other-repo/...), or mark a deliberate one with path-ok / allow-paths." >&2
fi
exit "$status"
