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
if (!(Test-Path 'scripts\kokoro\model\onnx\model_quantized.onnx') -or !(Test-Path 'scripts\kokoro\node_modules\kokoro-js')) {
    & .\scripts\kokoro\setup.ps1
}
$nodePath = (Get-Command node.exe -CommandType Application | Select-Object -First 1).Source
$signature = Get-AuthenticodeSignature -LiteralPath $nodePath
if ($signature.Status -ne 'Valid' -or $signature.SignerCertificate.Subject -notmatch 'OpenJS Foundation|Node.js Foundation') {
    throw 'Packaging requires the signed Windows x64 Node.js runtime.'
}
python .\scripts\package_windows.py "target\$profile\cyberspyde-agent.exe" "dist\cyberspyde-agent.exe" $nodePath
if ($LASTEXITCODE) { exit $LASTEXITCODE }
(Get-Content Cargo.toml | Select-String '^version = "(.+)"').Matches[0].Groups[1].Value |
    Set-Content -Encoding ascii dist\version.txt
