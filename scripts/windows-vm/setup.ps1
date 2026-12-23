# In a fresh clone: installs the tools, then builds the probe and, unless CI's archives are there, the test archives.
param([string]$rust, [string]$nextest, [string]$uv, [string]$mingw)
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
Invoke-WebRequest https://win.rustup.rs/x86_64 -OutFile rustup-init.exe -UseBasicParsing
Invoke-Tool ".\rustup-init.exe -q -y --profile minimal --default-host x86_64-pc-windows-gnullvm --default-toolchain $rust-x86_64-pc-windows-gnullvm"
Get-Zip "https://github.com/mstorsjo/llvm-mingw/releases/download/$mingw/llvm-mingw-$mingw-ucrt-x86_64.zip" mingw
Get-Zip "https://github.com/nextest-rs/nextest/releases/download/cargo-nextest-$nextest/cargo-nextest-$nextest-x86_64-pc-windows-msvc.zip" tools
Get-Zip "https://github.com/astral-sh/uv/releases/download/$uv/uv-x86_64-pc-windows-msvc.zip" tools
. .\env.ps1

tar -xf tree.tar -C src
Set-Location src
Remove-Item .cargo -Recurse -Force # it asks for sccache
Invoke-Tool 'cargo build -q -p beals-platform --all-features --example windows_probe'
# Where only administrators can write, as an elevated autostart entry's program should be.
New-Item "$env:ProgramFiles\beals-probe" -ItemType Directory -Force | Out-Null
$probe = (Get-ChildItem target -Recurse -Filter windows_probe.exe | Select-Object -First 1).FullName
Copy-Item $probe C:\t\probe.exe # path-ok
Copy-Item $probe "$env:ProgramFiles\beals-probe\probe.exe"

if (!(Test-Path ..\archives\*.tar.zst)) {
    # GPUI needs the Windows SDK's shader compiler. The rest is as in cross-test.yml.
    $without = Select-String gpui-kit crates\*\Cargo.toml -List | ForEach-Object { "--exclude $(Split-Path -Leaf (Split-Path $_.Path))" }
    Invoke-Tool ('cargo-nextest nextest archive --cargo-quiet --workspace --exclude beals ' + ($without -join ' ') + ' --all-features -E "platform(target) and not binary(compile_fail) and not binary(plan_fail)" --archive-file ..\archives\workspace.tar.zst')
    Invoke-Tool 'cargo-nextest nextest archive --cargo-quiet -p beals --all-features --archive-file ..\archives\beals.tar.zst'
}
