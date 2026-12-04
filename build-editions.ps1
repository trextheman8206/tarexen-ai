# Builds the two editions of TAREXEN from TAREXEN.html:
#   dist\free\TAREXEN.html  - downloadable, open source, no donation buttons (GitHub, Ko-fi, Payhip, .exe, APK)
#   dist\site\index.html    - the hosted web version shown on Google Sites (has the Ko-fi donate buttons)
$ErrorActionPreference = "Stop"
$here = Split-Path -Parent $MyInvocation.MyCommand.Path
$srcPath = Join-Path $here "TAREXEN.html"
$src = [IO.File]::ReadAllText($srcPath)
# Keep the downloadable computer-use helper in sync with computer\tarexen-computer.py.
$helperPath = Join-Path $here "computer\tarexen-computer.py"
if (Test-Path $helperPath) {
  $helperJs = ConvertTo-Json -InputObject ([IO.File]::ReadAllText($helperPath)) -Compress
  $src = [regex]::Replace($src, 'const COMPUTER_HELPER_PY = "(?:[^"\\]|\\.)*"; /\*@COMPUTER_HELPER@\*/', { param($m) 'const COMPUTER_HELPER_PY = ' + $helperJs + '; /*@COMPUTER_HELPER@*/' })
  [IO.File]::WriteAllText($srcPath, $src, (New-Object Text.UTF8Encoding($false)))
}
$siteSource = $src -match 'const EDITION = "site"; /\*@EDITION@\*/'
if (-not $siteSource -and $src -notmatch 'const EDITION = "free"; /\*@EDITION@\*/') { throw "EDITION marker missing" }
if ($src -notmatch 'const RECALL_WASM_B64 = "AGFzbQ') { throw "Rust engine not embedded - run core-rs\build.ps1 first" }

# Free: drop every <!--SITE-ONLY-->...<!--/SITE-ONLY--> block and switch the edition flag.
$free = [regex]::Replace($src, '(?s)[ \t]*<!--SITE-ONLY-->.*?<!--/SITE-ONLY-->[ \t]*\r?\n?', '')
$free = $free.Replace('const EDITION = "site"; /*@EDITION@*/', 'const EDITION = "free"; /*@EDITION@*/')
$free = $free.Replace('  { name: "support", desc: "Support TAREXEN on Ko-fi", builtin: true },' + "`n", '')
if ($free -match '<!--/?SITE-ONLY|data-site-only (href|>)|class="donate|kofi-btn" (data|href)') { throw "site-only content left in the free edition" }
$site = $src

# Safety: nothing personal or secret may ship.
foreach ($pat in @('[A-Za-z0-9._%+-]+@(gmail|outlook|hotmail|yahoo)\.com', 'sk-ant-[A-Za-z0-9]', 'AIza[0-9A-Za-z_-]{30}', ('GOC' + 'SPX-'), 'C:\\Users\\')) {
  if ($free -match $pat -or $site -match $pat) { throw "Blocked: found '$pat' in the build" }
}
$scriptPart = [regex]::Match($free, '(?s)\n<script>\n(.*)\n</script>').Groups[1].Value
if ($scriptPart -match '</script') { throw "A literal </script> inside the script would break the page" }

$utf8 = New-Object Text.UTF8Encoding($false)
New-Item -ItemType Directory -Force (Join-Path $here "dist\free"), (Join-Path $here "dist\site") | Out-Null
[IO.File]::WriteAllText((Join-Path $here "dist\free\TAREXEN.html"), $free, $utf8)
if ($siteSource) { [IO.File]::WriteAllText((Join-Path $here "dist\site\index.html"), $site, $utf8) }
"free edition: $([math]::Round($free.Length/1KB)) KB  ->  dist\free\TAREXEN.html"
"site edition: $([math]::Round($site.Length/1KB)) KB  ->  dist\site\index.html"
