# Builds every TAREXEN download from source, in order:
#   1. Rust engine (core-rs) -> WebAssembly, embedded in TAREXEN.html
#   2. Android app template, embedded in TAREXEN.html (for "Download as Android app")
#   3. Free + web editions (dist\free\TAREXEN.html, dist\site\index.html)
#   4. TAREXEN.apk (Android) and TAREXEN.exe (Windows, Rust + WebView2)
#   5. dist\TAREXEN-<version>.zip with everything + README + LICENSE
param([string]$Version = "1.2.0")
$ErrorActionPreference = "Stop"
$here = Split-Path -Parent $MyInvocation.MyCommand.Path
function Step($name, $block) { Write-Host "== $name" -ForegroundColor Cyan; & $block; if ($LASTEXITCODE) { throw "$name failed" } }

Step "Rust engine" { powershell -NoProfile -ExecutionPolicy Bypass -File "$here\core-rs\build.ps1" }
Step "Android template" { powershell -NoProfile -ExecutionPolicy Bypass -File "$here\android\build-apk.ps1" -TemplateOnly }
Step "Editions" { powershell -NoProfile -ExecutionPolicy Bypass -File "$here\build-editions.ps1" }
Step "Android app" { powershell -NoProfile -ExecutionPolicy Bypass -File "$here\android\build-apk.ps1" }
Step "Windows app" {
  $rc = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin" -Recurse -Filter rc.exe -ErrorAction SilentlyContinue | Where-Object FullName -match '\\x64\\' | Select-Object -First 1
  if ($rc) { $env:PATH = $rc.DirectoryName + ";" + $env:PATH }
  Push-Location "$here\desktop"; try { cargo build --release } finally { Pop-Location }
}
Copy-Item "$here\desktop\target\release\TAREXEN.exe" "$here\dist\TAREXEN.exe" -Force

$pkg = "$here\dist\TAREXEN-$Version"
Remove-Item -Recurse -Force $pkg -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force $pkg | Out-Null
Copy-Item "$here\dist\free\TAREXEN.html", "$here\dist\TAREXEN.apk", "$here\dist\TAREXEN.exe", "$here\README.md", "$here\LICENSE", "$here\computer\tarexen-computer.py" $pkg
Compress-Archive -Path "$pkg\*" -DestinationPath "$pkg.zip" -Force
Get-ChildItem "$here\dist" -File | Select-Object Name, @{ n = "KB"; e = { [math]::Round($_.Length / 1KB) } }
