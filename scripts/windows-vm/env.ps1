# The tools setup.ps1 put in the clone.
$env:Path = "C:\t\tools;C:\t\mingw\bin;$((Get-ChildItem C:\t\mingw -Directory -Filter llvm-mingw* -ErrorAction Ignore).FullName)\bin;$env:USERPROFILE\.cargo\bin;$env:Path" # path-ok
$env:CARGO_INCREMENTAL = '0'
$env:CARGO_PROFILE_DEV_DEBUG = '0'
$env:NO_COLOR = '1'
[Console]::OutputEncoding = [Text.Encoding]::UTF8
