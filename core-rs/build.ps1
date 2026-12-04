# Builds TAREXEN Recall (Rust) to WebAssembly and embeds it into ..\TAREXEN.html.
# Usage (from anywhere):  powershell -File tarexen\core-rs\build.ps1
# Needs: rustup target add wasm32-unknown-unknown
$ErrorActionPreference = "Stop"
$here = Split-Path -Parent $MyInvocation.MyCommand.Path
$html = Join-Path (Split-Path -Parent $here) "TAREXEN.html"

Push-Location $here
try {
  cargo test --release --quiet
  if ($LASTEXITCODE -ne 0) { throw "Rust tests failed" }
  cargo build --release --target wasm32-unknown-unknown --quiet
  if ($LASTEXITCODE -ne 0) { throw "WebAssembly build failed" }
} finally { Pop-Location }

$wasm = Join-Path $here "target\wasm32-unknown-unknown\release\tarexen_core.wasm"
$b64 = [Convert]::ToBase64String([IO.File]::ReadAllBytes($wasm))
$text = [IO.File]::ReadAllText($html)
$pattern = 'const RECALL_WASM_B64 = "[A-Za-z0-9+/=]*"; /\*@RECALL_WASM@\*/'
if (-not [regex]::IsMatch($text, $pattern)) { throw "Embed marker not found in TAREXEN.html" }
$text = [regex]::Replace($text, $pattern, { param($m) 'const RECALL_WASM_B64 = "' + $b64 + '"; /*@RECALL_WASM@*/' })
[IO.File]::WriteAllText($html, $text, (New-Object Text.UTF8Encoding($false)))
"Embedded Recall engine: $((Get-Item $wasm).Length) bytes of WebAssembly -> TAREXEN.html"
