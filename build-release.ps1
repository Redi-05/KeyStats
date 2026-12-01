# Compile en release, rassemble dist\ et construit l'installateur si Inno Setup est installé.
$ErrorActionPreference = "Stop"
Set-Location $PSScriptRoot
cargo build --release --workspace
if ($LASTEXITCODE -ne 0) { throw "cargo build a échoué" }

$dist = Join-Path $PSScriptRoot "dist"
New-Item -ItemType Directory -Force $dist | Out-Null
Get-ChildItem $dist -File -ErrorAction SilentlyContinue | Remove-Item -Force

foreach ($n in "keystats-tray", "keystats-ui") {
    $p = "target\release\$n.exe"
    if (-not (Test-Path $p)) { throw "$p introuvable" }
    Copy-Item $p $dist
}
$core = "keystats-core.exe", "keystats-collector.exe", "keystats.exe" |
    Where-Object { Test-Path "target\release\$_" } | Select-Object -First 1
if (-not $core) { throw "exécutable de l'enregistreur introuvable dans target\release" }
Copy-Item "target\release\$core" $dist
Write-Host "Enregistreur : $core"

$iscc = Get-Command iscc -ErrorAction SilentlyContinue
if (-not $iscc) {
    $iscc = @("$env:ProgramFiles(x86)\Inno Setup 6\ISCC.exe", "$env:ProgramFiles\Inno Setup 6\ISCC.exe", "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe") |
        Where-Object { Test-Path $_ } | Select-Object -First 1
} else { $iscc = $iscc.Source }
if ($iscc) {
    & $iscc "/DCoreExe=$core" "installer\keystats.iss"
    Write-Host "Installateur : dist\KeyStats-Setup-*.exe"
} else {
    Write-Host "Inno Setup non trouvé : dist\ contient les exécutables (version portable)."
}
