#!/bin/sh
# Checks every commit that is about to reach the remote (hk's pre-push hook, .config/hk/path-guard.pkl).
# PATH_GUARD_REMOTE is git's "<remote> <url>"; stdin has its "<local ref> <local sha> <remote ref>
# <remote sha>" lines.
here=$(cd "$(dirname "$0")" && pwd)
remote=${PATH_GUARD_REMOTE%% *}
zero=0000000000000000000000000000000000000000
status=0
# The last line may come without its line end.
while read -r _ local_sha _ remote_sha || [ -n "$local_sha" ]; do
    [ "$local_sha" = "$zero" ] && continue # a deletion sends nothing
    if [ "$remote_sha" != "$zero" ] && git cat-file -e "$remote_sha^{commit}" 2>/dev/null; then
        sh "$here/check-paths.sh" commits "$remote_sha..$local_sha" || status=1
    else
        # A new branch, or a remote commit we don't have: everything the remote doesn't hold yet.
        sh "$here/check-paths.sh" commits "$local_sha" --not "--remotes=$remote" || status=1
    fi
done
exit $status
