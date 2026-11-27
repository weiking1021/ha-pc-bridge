param(
    [ValidateSet("all", "linux", "windows", "ha", "check")]
    [string]$Target = "all",
    [string]$OutDir = "out"
)

$ErrorActionPreference = "Stop"
$env:DOCKER_BUILDKIT = "1"

Push-Location $PSScriptRoot
try {
    if ($Target -eq "check") {
        docker build --target check .
        exit $LASTEXITCODE
    }

    $stage = switch ($Target) {
        "linux"   { "export-linux" }
        "windows" { "export-windows" }
        "ha"      { "export-ha" }
        "all"     { "export-all" }
    }

    New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
    docker build --target $stage --output "type=local,dest=$OutDir" .
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

    Write-Host "`nPackaged outputs in ${OutDir}:" -ForegroundColor Green
    Get-ChildItem $OutDir | Select-Object Name, Length
}
finally {
    Pop-Location
}
