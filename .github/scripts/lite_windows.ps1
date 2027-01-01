$ErrorActionPreference = "Stop"
$PSNativeCommandUseErrorActionPreference = $true
if (-not $env:LITE_VERSION) { throw "Missing package version" }
$payload = (Resolve-Path "target/release/clipboardx.exe").Path
$dist = (New-Item -ItemType Directory -Force dist).FullName
python tools/windows-build/verify-pe-imports.py $payload
$zip = Join-Path $dist "clipboardx-windows-x86_64-portable.zip"
$portable = Join-Path $dist "ClipboardX.exe"
Copy-Item -LiteralPath $payload -Destination $portable
Compress-Archive -LiteralPath $portable -DestinationPath $zip
python -B .github/scripts/verify_desktop_zip.py $zip $payload "v$env:LITE_VERSION"
Remove-Item -LiteralPath $portable

cargo build --locked --release -p cbx-host --example windows_setup
$worker = (Resolve-Path "target/release/examples/windows_setup.exe").Path
python tools/windows-build/verify-pe-imports.py $worker
$icon = (Resolve-Path "assets/brand/clipboardx.ico").Path
$sha = (Get-FileHash -Algorithm SHA256 -LiteralPath $payload).Hash
$setup = Join-Path $dist "clipboardx-windows-x86_64-setup.exe"
function Find-MakeNsis {
    $cmd = Get-Command makensis.exe -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($cmd) { return $cmd.Source }
    foreach ($path in @("C:\Program Files (x86)\NSIS\makensis.exe", "C:\Program Files\NSIS\makensis.exe")) {
        if (Test-Path -LiteralPath $path) { return $path }
    }
}
$makensis = Find-MakeNsis
if (-not $makensis) {
    choco install nsis -y --no-progress
    $makensis = Find-MakeNsis
    if (-not $makensis) { throw "makensis.exe not found after installing NSIS" }
}
$defines = @(
    "/DSETUP_PAYLOAD=$payload", "/DSETUP_PAYLOAD_SHA=$sha", "/DSETUP_WORKER=$worker",
    "/DSETUP_ICON=$icon", "/DSETUP_VERSION=$env:LITE_VERSION", "/DSETUP_OUTPUT=$setup"
)
& $makensis /V2 @defines tools/windows-build/clipboardx-setup.nsi
if (-not (Test-Path -LiteralPath $setup -PathType Leaf)) { throw "Installer missing" }
