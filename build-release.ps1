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

# Recherche d'Inno Setup (toutes versions : 6, 7…) : PATH, puis dossiers d'installation habituels.
$iscc = $null
$cmd = Get-Command iscc -ErrorAction SilentlyContinue
if ($cmd) { $iscc = $cmd.Source }
if (-not $iscc) {
    $roots = @($env:ProgramFiles, ${env:ProgramFiles(x86)}, "$env:LOCALAPPDATA\Programs") |
        Where-Object { $_ -and (Test-Path $_) }
    $iscc = $roots | ForEach-Object {
            Get-ChildItem $_ -Directory -Filter "Inno Setup*" -ErrorAction SilentlyContinue |
                Sort-Object Name -Descending | ForEach-Object { Join-Path $_.FullName "ISCC.exe" }
        } | Where-Object { Test-Path $_ } | Select-Object -First 1
}
if ($iscc) {
    Write-Host "Inno Setup : $iscc"
    & $iscc "/DCoreExe=$core" "installer\keystats.iss"
    if ($LASTEXITCODE -ne 0) { throw "la compilation de l'installateur a échoué" }
    Write-Host "Installateur : dist\KeyStats-Setup-*.exe"
} else {
    Write-Host "Inno Setup non trouvé : dist\ contient les exécutables (version portable)."
}
