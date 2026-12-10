# Phát hành bản mới lên GitHub Releases (app tự cập nhật từ đây).
# Trước khi chạy: tăng `version` trong Cargo.toml, commit và push.
# Dùng: pwsh ./release.ps1 -Notes "Nội dung thay đổi"
param([string]$Notes = "")
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
Set-Location $PSScriptRoot

$repo = 'Kiel-learn-to-dev/ksk-import-v20'
$asset = 'KSK-import-V20.exe'   # phải trùng update::ASSET
$ver = (Select-String -Path Cargo.toml -Pattern '^version = "(.+)"').Matches[0].Groups[1].Value
$tag = "v$ver"

if (git status --porcelain) { throw "Còn thay đổi chưa commit" }
cargo test
cargo build --release
$dist = Join-Path $PSScriptRoot '..\dist'
New-Item -ItemType Directory -Force $dist | Out-Null
$exe = Join-Path $dist $asset
Copy-Item target\release\ksk-convert.exe $exe -Force
& $exe --cli --version

git push origin HEAD
gh release create $tag $exe --repo $repo --title $tag --notes $Notes --target (git rev-parse HEAD)
Write-Host "Đã phát hành $tag"
