# Generates a release feed file (latest.json) for the DBTB Companion
# auto-updater: version parsed from the zip name, SHA-256 per artifact, and
# the artifacts copied next to the feed file (unless they already live there).
#
# Usage:
#   powershell -NoProfile -ExecutionPolicy Bypass -File scripts\make_latest.ps1 `
#     -Zip dist\DBTB_Companion_v2.4.0_Portable.zip `
#     [-SetupExe dist\DBTB_Companion_v2.4.0_Setup.exe] `
#     [-Out releases\latest.json]

param(
  [Parameter(Mandatory = $true)][string]$Zip,
  [string]$SetupExe = "",
  [string]$Out = "releases/latest.json"
)

$ErrorActionPreference = 'Stop'

if (-not (Test-Path $Zip)) { throw "Zip not found: $Zip" }
$version = if ($Zip -match '_v(\d+(?:\.\d+)+)') { $Matches[1] } else { '' }
if (-not $version) { throw "Cannot parse the version from the zip name '$Zip' (expected ..._vX.Y.Z_...)." }

function Sha256([string]$Path) {
  (Get-FileHash -Algorithm SHA256 $Path).Hash.ToLowerInvariant()
}

$files = @()
$files += [ordered]@{ name = (Split-Path $Zip -Leaf); sha256 = (Sha256 $Zip) }
if ($SetupExe -and (Test-Path $SetupExe)) {
  $files += [ordered]@{ name = (Split-Path $SetupExe -Leaf); sha256 = (Sha256 $SetupExe) }
}

$obj = [ordered]@{ version = $version; notes = "DBTB Companion $version"; files = $files }
$json = $obj | ConvertTo-Json -Depth 5

$dir = Split-Path $Out -Parent
if ($dir) { New-Item -ItemType Directory -Force -Path $dir | Out-Null }
Set-Content -Path $Out -Value $json -Encoding UTF8

$base = if ($dir) { $dir } else { '.' }
foreach ($src in @($Zip, $SetupExe)) {
  if ($src -and (Test-Path $src)) {
    $dst = Join-Path $base (Split-Path $src -Leaf)
    $dstResolved = Resolve-Path $dst -ErrorAction SilentlyContinue
    if (-not $dstResolved -or ((Resolve-Path $src).Path -ne $dstResolved.Path)) {
      Copy-Item $src $dst -Force
    }
  }
}

Write-Output "latest.json: version=$version"
