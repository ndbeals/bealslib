# In a clone: installs the tools, then builds what the switches say. The second time, in an open clone, the tools are there
# and cargo builds only what changed.
param([string]$rust, [string]$nextest, [string]$uv, [string]$mingw, [switch]$probe, [switch]$live, [switch]$suite)
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
[Net.ServicePointManager]::SecurityProtocol = 'Tls12'
Set-Location C:\t # path-ok

function Get-Zip($url, $to) {
    Invoke-WebRequest $url -OutFile "$to.zip" -UseBasicParsing
    New-Item $to -ItemType Directory -Force | Out-Null
    tar -xf "$to.zip" -C $to
    if ($LASTEXITCODE) { throw "unpacking $url failed" }
}
function Invoke-Tool($line) {
    cmd /c "$line 2>&1"
    if ($LASTEXITCODE) { throw "failed: $line" }
}

# Rust without Microsoft's linker and SDK: the gnullvm toolchain, with llvm-mingw's linker.
if (!(Test-Path tools.done)) {
    Invoke-WebRequest https://win.rustup.rs/x86_64 -OutFile rustup-init.exe -UseBasicParsing
    Invoke-Tool ".\rustup-init.exe -q -y --profile minimal --default-host x86_64-pc-windows-gnullvm --default-toolchain $rust-x86_64-pc-windows-gnullvm"
    Get-Zip "https://github.com/mstorsjo/llvm-mingw/releases/download/$mingw/llvm-mingw-$mingw-ucrt-x86_64.zip" mingw
    Get-Zip "https://github.com/nextest-rs/nextest/releases/download/cargo-nextest-$nextest/cargo-nextest-$nextest-x86_64-pc-windows-msvc.zip" tools
    Get-Zip "https://github.com/astral-sh/uv/releases/download/$uv/uv-x86_64-pc-windows-msvc.zip" tools
    New-Item tools.done | Out-Null
}
. .\env.ps1

# Files that are gone from the checkout go here too. tar keeps the times, so cargo sees what changed.
Get-ChildItem src -Force -Exclude target | Remove-Item -Recurse -Force
tar -xf tree.tar -C src
if ($LASTEXITCODE) { throw 'unpacking the tree failed' }
Set-Location src
Remove-Item .cargo -Recurse -Force # it asks for sccache

if ($probe) {
    Invoke-Tool 'cargo build -q -p beals-platform --all-features --example windows_probe'
    # Where only administrators can write, as an elevated autostart entry's program should be.
    New-Item "$env:ProgramFiles\beals-probe" -ItemType Directory -Force | Out-Null
    $built = (Get-ChildItem target -Recurse -Filter windows_probe.exe | Select-Object -First 1).FullName
    Copy-Item $built C:\t\probe.exe # path-ok
    Copy-Item $built "$env:ProgramFiles\beals-probe\probe.exe"
}

if ($suite -or $live) {
    # GPUI needs the Windows SDK's shader compiler. The rest is as in cross-test.yml.
    $without = Select-String gpui-kit crates\*\Cargo.toml -List | ForEach-Object { "--exclude $(Split-Path -Leaf (Split-Path $_.Path))" }
    $crates = if ($suite) { "--workspace --exclude beals $($without -join ' ')" } else { '-p beals-platform -p beals-daemon' }
    Invoke-Tool "cargo-nextest nextest archive --cargo-quiet $crates --all-features -E `"platform(target) and not binary(compile_fail) and not binary(plan_fail)`" --archive-file ..\archives\workspace.tar.zst"
}
if ($suite) {
    Invoke-Tool 'cargo-nextest nextest archive --cargo-quiet -p beals --all-features --archive-file ..\archives\beals.tar.zst'
}
