# Build the unified Windows executable into .\dist.
param([switch]$Debug, [switch]$Test)
$ErrorActionPreference = "Stop"
$env:PATH = "$env:USERPROFILE\.cargo\bin;$env:USERPROFILE\mingw64\bin;$env:PATH"
Set-Location $PSScriptRoot
if ($Test) {
    cargo test --workspace --locked -- --test-threads=1
    if ($LASTEXITCODE) { exit $LASTEXITCODE }
}
$profile = if ($Debug) { "debug" } else { "release" }
$flags = @(if (!$Debug) { "--release" })
cargo build -p agent --bin cyberspyde-agent --locked @flags
if ($LASTEXITCODE) { exit $LASTEXITCODE }
New-Item -ItemType Directory -Force dist | Out-Null
Copy-Item "target\$profile\cyberspyde-agent.exe" "dist\cyberspyde-agent.exe" -Force
(Get-Content Cargo.toml | Select-String '^version = "(.+)"').Matches[0].Groups[1].Value |
    Set-Content -Encoding ascii dist\version.txt
