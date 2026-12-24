#!/bin/sh
# Refuses a push of main that would leave the remote's main on a side branch, as a `git pull` that merges
# does (hk's pre-push hook, .config/hk/pull-merges.pkl). Merging a branch into main is fine: the
# remote's main then stays on the first-parent line. stdin has git's "<local ref> <local sha> <remote
# ref> <remote sha>" lines.
status=0
# The last line may come without its line end.
while read -r _ local_sha remote_ref remote_sha || [ -n "$local_sha" ]; do
    [ "$remote_ref" = refs/heads/main ] || continue
    # A new main, a deleted one, or a forced push: nothing was merged into this one.
    git merge-base --is-ancestor "$remote_sha" "$local_sha" 2>/dev/null || continue
    git rev-list --first-parent "$local_sha" | grep -qx "$remote_sha" && continue
    echo "A pull merged the remote's main into yours. Put your commits on top of it, then push again:" >&2
    # Without rebase-cousins git leaves the commits, and the merge, where they are.
    echo "  git rebase --rebase-merges=rebase-cousins $remote_sha" >&2
    status=1
done
exit $status
