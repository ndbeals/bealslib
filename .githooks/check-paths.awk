# Reads a diff (git diff, or git log -p with --format='@@COMMIT <sha> <author> <committer>') and
# reports what it ADDS that must not be published: machine-specific paths, personal mail
# addresses, this machine's user name and commit emails that aren't noreply addresses.
# Inputs come in the environment (awk -v would treat backslashes as escapes):
#   PATH_GUARD_ALLOW     file listing repo paths to skip
#   PATH_GUARD_EMAIL_RE  regex an author/committer email must match
#   PATH_GUARD_USER      OS user name to look for (empty: skip)
BEGIN {
    allow_file = ENVIRON["PATH_GUARD_ALLOW"]
    email_ok = ENVIRON["PATH_GUARD_EMAIL_RE"]
    user = ENVIRON["PATH_GUARD_USER"]
    while (allow_file != "" && (getline entry < allow_file) > 0) {
        sub(/#.*/, "", entry)
        gsub(/^[ \t]+|[ \t\r]+$/, "", entry) # \r: a checkout with CRLF
        if (entry != "") allowed[entry] = 1
    }
    n_rules = 0
    # A drive letter standing alone (so a URL scheme doesn't match), a colon, then a backslash or
    # slash, whatever follows or nothing at all. Doubled backslashes (Rust strings) match too. Not
    # after a percent sign: that is a printf format followed by a colon.
    add("drive path", "(^|[^A-Za-z0-9_%])[A-Za-z]:[\\\\/]")
    # Two backslashes, a host name, a backslash and a share.
    bs = "\\\\" # matches one backslash
    host = "[A-Za-z0-9_.-][A-Za-z0-9_.-]+"
    add("UNC path", "(^|[^A-Za-z0-9_\\\\])" bs bs host bs "[A-Za-z0-9_$]")
    # The same inside a string literal: every backslash doubled.
    add("UNC path", "(^|[^A-Za-z0-9_\\\\])" bs bs bs bs host bs bs "[A-Za-z0-9_$]")
    add("home folder path", "(^|[^A-Za-z0-9_.-])/(home|Users)/[A-Za-z0-9_]|/[a-z]/Users/")
    add("WSL drive path", "(^|[^A-Za-z0-9_.-])/mnt/[a-z]($|[^A-Za-z0-9_])")
    add("personal mail address", "@(gmail|googlemail|outlook|hotmail|yahoo|icloud)\\.com")
    if (length(user) >= 4) add("OS user name", "(^|[^A-Za-z0-9_])" user "($|[^A-Za-z0-9_])")
}

function add(name, re) { names[++n_rules] = name; rules[n_rules] = re }

function report(where, what, text) {
    printf("path-guard: %s: %s: %s\n", where, what, substr(text, 1, 110)) > "/dev/stderr"
    bad = 1
}

/^@@COMMIT / {
    commit = substr($2, 1, 9)
    file = ""
    for (i = 3; i <= 4; i++)
        if (email_ok != "" && $i !~ email_ok) report("commit " commit, "email is not a noreply address", $i)
    next
}
/^\+\+\+ / {
    file = substr($0, 5)
    if (file == "/dev/null") file = ""; else sub(/^b\//, "", file)
    next
}
/^@@ / {
    if (match($0, /\+[0-9]+/)) line_no = substr($0, RSTART + 1, RLENGTH - 1) - 1
    next
}
/^\+/ {
    line_no++
    text = substr($0, 2)
    if (file == "" || (file in allowed) || index(text, "path-ok")) next
    for (k = 1; k <= n_rules; k++)
        if (text ~ rules[k]) {
            report((commit != "" ? commit " " : "") file ":" line_no, names[k], text)
            break
        }
}
END { exit bad }
