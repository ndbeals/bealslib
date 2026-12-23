#!/bin/sh
# Tests for check-paths.sh in a throwaway repo. Run: mise run hooks-test
# The bad examples are built from pieces so this file never holds a real-looking path itself.
set -u
here=$(cd "$(dirname "$0")" && pwd)
guard="$here/check-paths.sh"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
cd "$tmp" || exit 1
git init -q .
export GIT_AUTHOR_NAME=t GIT_AUTHOR_EMAIL=1+t@users.noreply.github.com
export GIT_COMMITTER_NAME=t GIT_COMMITTER_EMAIL=1+t@users.noreply.github.com
export PATH_GUARD_ALLOW="$tmp/allow"
export CI=1 # no user-name rule here: it depends on the machine
echo "allowed.md" > allow

failed=0
# expect <0|1> <what> <command...>
expect() {
    want=$1; what=$2; shift 2
    "$@" > /dev/null 2>&1
    got=$?
    if [ "$got" -ne "$want" ]; then echo "FAIL: $what (exit $got, wanted $want)"; failed=1; else echo "ok: $what"; fi
}
# stage <file> <line>: a new file holding one line
stage() { printf '%s\n' "$2" > "$1"; git add "$1"; }
unstage() { git reset -q; rm -f -- "$@"; }

d='H'; drive="$d:/Home/code/x"
expect_staged() { want=$1; what=$2; file=$3; line=$4; stage "$file" "$line"; expect "$want" "$what" sh "$guard" staged; unstage "$file"; }

expect_staged 0 "plain text passes" a.md "see ../other-repo/src/lib.rs and https://example.com/a/b"
expect_staged 0 "a Rust newline escape after a colon passes" a.rs 'panic!("{text:?} missing in:\n{}")'
expect_staged 1 "a drive path fails" a.md "see $drive"
expect_staged 1 "a drive path with backslashes fails" a.md "see C:\\Users\\x"
expect_staged 1 "a doubled-backslash Rust string fails" a.rs 'let p = "C:\\\\Users\\\\x";'
expect_staged 1 "a bare drive root with a backslash fails" a.md 'Open H:\ and look'
expect_staged 1 "a drive root at the end of a line fails" a.md 'the folder is H:\'
expect_staged 1 "a quoted drive root fails" a.md 'path = "H:\"'
expect_staged 1 "a lower-case drive root with a slash fails" a.md 'cd /d h:/'
expect_staged 1 "an escaped drive root fails" a.rs 'let p = "H:\\";'
expect_staged 0 "a drive letter with no separator passes" a.md "the drive C: is full"
expect_staged 0 "a printf %q before a colon and a quote passes" a.json '"command": "printf %q:\"$PATH\""'
expect_staged 1 "a UNC path fails" a.md 'copy \\fileserver\share\x'
expect_staged 1 "a UNC path in a Rust string, backslashes doubled, fails" a.rs 'let p = "\\\\fileserver\\share\\x";'
expect_staged 0 "backslashes before a character class pass" a.rs 'let re = "\\\\[A-Za-z0-9_.-]+\\share";'
expect_staged 0 "escaped newlines around a word pass" a.rs 'let s = "x\\\\nb\\\\ny";'
expect_staged 0 "an escaped newline pair passes" a.rs 'let s = "a\\nb";'
expect_staged 1 "a home folder fails" a.md "/home/someone/code"
expect_staged 1 "a Users folder fails" a.md "/Users/someone/code"
expect_staged 1 "a WSL drive path fails" a.md "cd /mnt/h/code"
expect_staged 0 "a plain /mnt mention is not a drive path" a.md "mounted under /mnt/data"
expect_staged 1 "a personal mail address fails" a.md "mail me at someone@gmail.com"
expect_staged 0 "a noreply address passes" a.md "1+someone@users.noreply.github.com"
expect_staged 0 "the path-ok marker skips a line" a.md "see $drive path-ok"
expect_staged 0 "an allowed file is skipped" allowed.md "see $drive"
expect_staged 1 "a file that is not allowed is not" other.md "see $drive"

printf 'allowed.md\r\n' > allow
expect_staged 0 "an allow list with CRLF line ends works" allowed.md "see $drive"
echo "allowed.md" > allow
expect_staged 1 "a path after a byte that isn't UTF-8 fails" a.md "$(printf 'caf\351 ')$drive"

# The user name rule, which CI turns off.
stage a.md "zaphodb runs as root"
expect 1 "the user's name fails" env CI= USERNAME=zaphodb sh "$guard" staged
expect 0 "a stock account name is only a word" env CI= USERNAME=root sh "$guard" staged
unstage a.md

# Only added lines count: a removed path, or one already committed, is not a new problem.
stage old.md "see $drive"
GIT_AUTHOR_EMAIL=1+t@users.noreply.github.com git commit -q --no-verify -m seed
git rm -q old.md
expect 0 "a deleted path passes" sh "$guard" staged
git reset -q --hard

# The identity the commit gets. Set with env: before a function, macOS's sh keeps it set afterwards.
stage a.md fine
expect 1 "a non-noreply author fails" env GIT_AUTHOR_EMAIL=me@example.com sh "$guard" staged
expect 1 "a non-noreply committer fails" env GIT_COMMITTER_EMAIL=me@example.com sh "$guard" staged
unstage a.md

# Commit ranges (pre-push, CI).
git commit -q --allow-empty -m base
base=$(git rev-parse HEAD)
stage b.md "see $drive"
git commit -q --no-verify -m leak
stage c.md "clean"
git commit -q --no-verify -m clean
expect 1 "a range holding a leaked commit fails" sh "$guard" commits "$base..HEAD"
expect 1 "the leaked commit alone fails" sh "$guard" commits "$base..HEAD~1"
expect 0 "the clean commit alone passes" sh "$guard" commits "HEAD~1..HEAD"
expect 1 "a range that does not exist fails" sh "$guard" commits "no-such-ref..HEAD"
git commit -q --allow-empty --no-verify -m other --author="x <me@example.com>"
expect 1 "a commit with another author email fails" sh "$guard" commits "HEAD~1..HEAD"

# A push, as git's pre-push hook describes it on stdin.
zero=0000000000000000000000000000000000000000
push() { printf '%s' "$1" | PATH_GUARD_REMOTE="origin ../x" sh "$(dirname "$guard")/check-push.sh"; }
expect 1 "a push holding a leaked commit fails" push "refs/heads/main $(git rev-parse HEAD~1) refs/heads/main $base"
expect 0 "a push of a clean commit passes" push "refs/heads/main $(git rev-parse HEAD~1) refs/heads/main $(git rev-parse HEAD~2)"
expect 1 "a new branch holding a leaked commit fails" push "refs/heads/new $(git rev-parse HEAD~1) refs/heads/new $zero"
expect 0 "a deleted branch passes" push "(delete) $zero refs/heads/old $base"
exit $failed
