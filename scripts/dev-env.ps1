# Points this PowerShell process at a Rust toolchain kept outside the default location.
# Never touches user-level or machine-level environment variables.
# Usage:  . .\scripts\dev-env.ps1      (note the leading dot)
# The root comes from $env:UC_RUST_ROOT, or from the first line of local\rust-root.txt (not in the repo).
# With neither set this does nothing and the rustup / cargo already on PATH are used.
$ucRoot = $env:UC_RUST_ROOT
$ucRootFile = Join-Path $PSScriptRoot '..\local\rust-root.txt'
if (-not $ucRoot -and (Test-Path $ucRootFile)) { $ucRoot = (Get-Content $ucRootFile -TotalCount 1).Trim() }
if ($ucRoot) {
  $env:CARGO_HOME = Join-Path $ucRoot 'cargo'
  $env:RUSTUP_HOME = Join-Path $ucRoot 'rustup'
  $ucBin = Join-Path $env:CARGO_HOME 'bin'
  if (-not (($env:PATH -split ';') -contains $ucBin)) { $env:PATH = "$ucBin;$env:PATH" }
  Write-Host "Rust: CARGO_HOME=$env:CARGO_HOME"
} else {
  Write-Host 'Rust: using the toolchain on PATH'
}
