$ErrorActionPreference = 'Stop'
$runtime = $PSScriptRoot
$model = Join-Path $runtime 'model'
$revision = '1939ad2a8e416c0acfeecc08a694d14ef25f2231'
$base = "https://huggingface.co/onnx-community/Kokoro-82M-v1.0-ONNX/resolve/$revision"
$files = @{
    'config.json' = 'DF34B4F930B23447CD4DC410FABFB42EB3F24E803E6C3F97D618FB359380A36F'
    'tokenizer_config.json' = 'BE1CB066D6EF6B074B3F15E6A6DD21AC88FF3CDAEDF325F0AAED686C70F75D20'
    'tokenizer.json' = '77A02C8E164413299B4B4C403B14F8E0E1C1B727DB4D46A09D6327B861060A34'
    'onnx/model_quantized.onnx' = 'FBAE9257E1E05FFC727E951EF9B9C98418E6D79F1C9B6B13BD59F5C9028A1478'
}

npm --prefix $runtime ci --omit=dev --ignore-scripts --no-audit --no-fund
if ($LASTEXITCODE) { throw "Kokoro dependencies failed to install ($LASTEXITCODE)" }

New-Item -ItemType Directory -Force (Join-Path $model 'onnx') | Out-Null
foreach ($name in $files.Keys) {
    $destination = Join-Path $model $name
    if ((Test-Path -LiteralPath $destination) -and
        (Get-FileHash -LiteralPath $destination).Hash -eq $files[$name]) { continue }
    $partial = "$destination.part"
    curl.exe --fail --location --silent --show-error --max-time 120 "$base/$name" -o $partial
    if ($LASTEXITCODE -or (Get-FileHash -LiteralPath $partial).Hash -ne $files[$name]) {
        throw "Kokoro model file could not be verified ($name)"
    }
    Move-Item -LiteralPath $partial -Destination $destination -Force
}
node (Join-Path $runtime 'speak.mjs') --prepare
if ($LASTEXITCODE) { throw "Kokoro help audio preparation failed ($LASTEXITCODE)" }
Write-Output "Kokoro Emma runtime ready at $runtime"
