# Builds the Android app shell with the command-line Android SDK (no Gradle):
#   dist\TAREXEN.apk          - TAREXEN itself (free edition), signed with your release key
#   android\build\template.apk - unsigned shell that TAREXEN Code fills with a project and signs in the browser
# Needs: Android SDK (build-tools + platform), a JDK, Python 3.
param([switch]$TemplateOnly)
$ErrorActionPreference = "Stop"
$here = Split-Path -Parent $MyInvocation.MyCommand.Path
$root = Split-Path -Parent $here
$sdk = if ($env:ANDROID_HOME) { $env:ANDROID_HOME } else { "$env:LOCALAPPDATA\Android\Sdk" }
$bt = (Get-ChildItem "$sdk\build-tools" -Directory | Sort-Object Name | Select-Object -Last 1).FullName
$jar = (Get-ChildItem "$sdk\platforms" -Directory | Sort-Object Name | Select-Object -Last 1).FullName + "\android.jar"
$b = Join-Path $here "build"
Remove-Item -Recurse -Force $b -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force "$b\classes", "$b\dex", "$b\res\mipmap-xxxhdpi", "$b\res\mipmap-mdpi" | Out-Null

# Launcher icons from the TAREXEN logo.
Add-Type -AssemblyName System.Drawing
$logo = [System.Drawing.Image]::FromFile((Join-Path $root "logo-192.png"))
foreach ($pair in @(@("mipmap-xxxhdpi", 192), @("mipmap-mdpi", 48))) {
  $bmp = New-Object System.Drawing.Bitmap $pair[1], $pair[1]
  $g = [System.Drawing.Graphics]::FromImage($bmp); $g.InterpolationMode = "HighQualityBicubic"
  $g.DrawImage($logo, 0, 0, $pair[1], $pair[1]); $g.Dispose()
  $bmp.Save("$b\res\$($pair[0])\ic_launcher.png", [System.Drawing.Imaging.ImageFormat]::Png); $bmp.Dispose()
}
$logo.Dispose()

# Java -> dex (once, shared by both APKs).
& javac --release 11 -classpath $jar -d "$b\classes" (Join-Path $here "src\com\tarexen\shell\MainActivity.java")
if ($LASTEXITCODE) { throw "javac failed" }
$classFiles = Get-ChildItem "$b\classes" -Recurse -Filter *.class | ForEach-Object FullName
& "$bt\d8.bat" --release --min-api 24 --lib $jar --output "$b\dex" $classFiles
if ($LASTEXITCODE) { throw "d8 failed" }
& "$bt\aapt2.exe" compile --dir "$b\res" -o "$b\res.zip"
if ($LASTEXITCODE) { throw "aapt2 compile failed" }

function Build-Shell($package, $label, $htmlFile, $out) {
  $m = [IO.File]::ReadAllText((Join-Path $here "AndroidManifest.template.xml")).Replace("{{PACKAGE}}", $package).Replace("{{LABEL}}", $label)
  [IO.File]::WriteAllText("$b\AndroidManifest.xml", $m, (New-Object Text.UTF8Encoding($false)))
  Remove-Item -Recurse -Force "$b\assets" -ErrorAction SilentlyContinue
  New-Item -ItemType Directory -Force "$b\assets" | Out-Null
  Copy-Item $htmlFile "$b\assets\index.html"
  & "$bt\aapt2.exe" link -I $jar --manifest "$b\AndroidManifest.xml" -o "$b\base.apk" "$b\res.zip" -A "$b\assets" `
    --min-sdk-version 24 --target-sdk-version 35 --version-code 1 --version-name 1.0
  if ($LASTEXITCODE) { throw "aapt2 link failed" }
  python -I -c "import zipfile,sys; z=zipfile.ZipFile(sys.argv[1],'a',zipfile.ZIP_DEFLATED); z.write(sys.argv[2],'classes.dex'); z.close()" "$b\base.apk" "$b\dex\classes.dex"
  & "$bt\zipalign.exe" -f -p 4 "$b\base.apk" $out
  if ($LASTEXITCODE) { throw "zipalign failed" }
}

# 1) The template for "Download as Android app" (placeholders are patched in the browser), embedded into TAREXEN.html.
"<!doctype html><title>app</title>" | Set-Content -Encoding utf8 "$b\placeholder.html"
Build-Shell "com.tarexen.uaaaaaaaaaa" "TXAPPNAME_______________________" "$b\placeholder.html" "$b\template.apk"
$html = Join-Path $root "TAREXEN.html"
$tplB64 = [Convert]::ToBase64String([IO.File]::ReadAllBytes("$b\template.apk"))
$src = [IO.File]::ReadAllText($html)
$src = [regex]::Replace($src, 'const APK_TEMPLATE_B64 = "[A-Za-z0-9+/=]*"; /\*@APK_TEMPLATE@\*/', { param($m) 'const APK_TEMPLATE_B64 = "' + $tplB64 + '"; /*@APK_TEMPLATE@*/' })
[IO.File]::WriteAllText($html, $src, (New-Object Text.UTF8Encoding($false)))
"template.apk: $((Get-Item "$b\template.apk").Length) bytes (embedded in TAREXEN.html)"
if ($TemplateOnly) { return }

# 2) TAREXEN itself, signed with a release key kept outside the project (never commit it).
$keyDir = Join-Path $env:USERPROFILE ".tarexen"
$ks = Join-Path $keyDir "tarexen-release.jks"
$passFile = Join-Path $keyDir "keystore-password.txt"
if (-not (Test-Path $ks)) {
  New-Item -ItemType Directory -Force $keyDir | Out-Null
  $pw = -join ((48..57) + (65..90) + (97..122) | Get-Random -Count 24 | ForEach-Object { [char]$_ })
  [IO.File]::WriteAllText($passFile, $pw)
  & keytool -genkeypair -keystore $ks -alias tarexen -keyalg RSA -keysize 3072 -validity 36500 -dname "CN=TAREXEN" -storepass $pw -keypass $pw | Out-Null
}
$pw = [IO.File]::ReadAllText($passFile).Trim()
New-Item -ItemType Directory -Force (Join-Path $root "dist") | Out-Null
Build-Shell "com.tarexen.app" "TAREXEN" (Join-Path $root "dist\free\TAREXEN.html") "$b\tarexen-aligned.apk"
& "$bt\apksigner.bat" sign --ks $ks --ks-pass "pass:$pw" --key-pass "pass:$pw" --out (Join-Path $root "dist\TAREXEN.apk") "$b\tarexen-aligned.apk"
if ($LASTEXITCODE) { throw "apksigner failed" }
& "$bt\apksigner.bat" verify --print-certs (Join-Path $root "dist\TAREXEN.apk") | Select-Object -First 2
"TAREXEN.apk: $((Get-Item (Join-Path $root 'dist\TAREXEN.apk')).Length) bytes"

