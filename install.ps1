# FullBar installer for Windows 10 / 11 (x64).
#
#   irm https://raw.githubusercontent.com/Gangtiedaguanzi/fullbar/main/install.ps1 | iex
#
# Downloads the latest release from GitHub, installs it for the current user
# (no administrator rights needed) and starts it. Run it again to update.
# Uninstall: Settings > Apps > Installed apps > FullBar.

& {
  $ErrorActionPreference = 'Stop'
  $ProgressPreference = 'SilentlyContinue'
  [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
  $repo = 'Gangtiedaguanzi/fullbar'

  if (-not [Environment]::Is64BitOperatingSystem) { throw 'FullBar needs 64-bit Windows 10 or 11.' }

  Write-Host 'FullBar: looking up the latest version...'
  $resp = Invoke-WebRequest -UseBasicParsing -TimeoutSec 30 "https://github.com/$repo/releases/latest/download/latest.json"
  $text = if ($resp.Content -is [byte[]]) { [Text.Encoding]::UTF8.GetString($resp.Content) } else { [string]$resp.Content }
  $version = ($text | ConvertFrom-Json).version
  if ($version -notmatch '^\d+\.\d+\.\d+$') { throw "Unexpected version '$version' in latest.json." }

  $name = "FullBar_${version}_x64-setup.exe"
  $setup = Join-Path $env:TEMP $name
  Write-Host "FullBar: downloading $name ..."
  Invoke-WebRequest -UseBasicParsing -TimeoutSec 900 "https://github.com/$repo/releases/download/v$version/$name" -OutFile $setup
  if ((Get-Item $setup).Length -lt 1MB) { throw 'The download looks incomplete. Please try again.' }

  Write-Host 'FullBar: installing...'
  $p = Start-Process -FilePath $setup -ArgumentList '/S' -Wait -PassThru
  if ($p.ExitCode -ne 0) { throw "The installer exited with code $($p.ExitCode)." }
  Remove-Item $setup -ErrorAction SilentlyContinue

  $exe = Join-Path $env:LOCALAPPDATA 'FullBar\usage-cockpit.exe'
  if (-not (Test-Path $exe)) { throw "Installed, but $exe was not found." }
  if (-not (Get-Process usage-cockpit -ErrorAction SilentlyContinue)) { Start-Process $exe }
  Write-Host "FullBar $version is installed and running. Look for the capsule on your desktop and the icon in the system tray."
}
