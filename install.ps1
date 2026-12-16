& {
  $ErrorActionPreference = 'Stop'
  $ProgressPreference = 'SilentlyContinue'
  [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12

  $repo = 'pulkitxm/rasp'
  $asset = 'rasp-x86_64-pc-windows-msvc.zip'
  $dir = if ($env:RASP_INSTALL_DIR) { $env:RASP_INSTALL_DIR } else { Join-Path $HOME '.rasp\bin' }

  $cpu = if ($env:PROCESSOR_ARCHITEW6432) { $env:PROCESSOR_ARCHITEW6432 } else { $env:PROCESSOR_ARCHITECTURE }
  if ($cpu -notin @('AMD64', 'ARM64')) {
    throw "rasp: unsupported CPU $cpu; use cargo install rasp-cli"
  }

  $base = if ($env:RASP_VERSION) { "https://github.com/$repo/releases/download/$env:RASP_VERSION" } else { "https://github.com/$repo/releases/latest/download" }
  $tmp = Join-Path ([IO.Path]::GetTempPath()) ("rasp-" + [Guid]::NewGuid())
  New-Item -ItemType Directory -Force -Path $tmp | Out-Null
  try {
    Write-Host "Downloading $asset"
    Invoke-WebRequest -UseBasicParsing -Uri "$base/$asset" -OutFile (Join-Path $tmp $asset)
    Invoke-WebRequest -UseBasicParsing -Uri "$base/SHA256SUMS" -OutFile (Join-Path $tmp 'SHA256SUMS')

    $line = Get-Content (Join-Path $tmp 'SHA256SUMS') | Where-Object { $_ -match "\s\*?$([regex]::Escape($asset))$" } | Select-Object -First 1
    $expected = if ($line) { ($line -split '\s+')[0].ToLowerInvariant() } else { '' }
    $actual = (Get-FileHash -Algorithm SHA256 -Path (Join-Path $tmp $asset)).Hash.ToLowerInvariant()
    if (-not $expected -or $expected -ne $actual) {
      throw "rasp: checksum mismatch for $asset"
    }

    Expand-Archive -Force -Path (Join-Path $tmp $asset) -DestinationPath (Join-Path $tmp 'unpacked')
    New-Item -ItemType Directory -Force -Path $dir | Out-Null
    Move-Item -Force -Path (Join-Path $tmp 'unpacked\rasp.exe') -Destination (Join-Path $dir 'rasp.exe')
  } finally {
    Remove-Item -Recurse -Force -Path $tmp -ErrorAction SilentlyContinue
  }
  Write-Host "Installed rasp to $(Join-Path $dir 'rasp.exe')"

  $userPath = [Environment]::GetEnvironmentVariable('Path', 'User')
  $entries = @($userPath -split ';' | Where-Object { $_ })
  if ($entries -notcontains $dir) {
    [Environment]::SetEnvironmentVariable('Path', (($entries + $dir) -join ';'), 'User')
    Write-Host "Added $dir to your user PATH."
  }
  if (@($env:Path -split ';') -notcontains $dir) {
    $env:Path = "$env:Path;$dir"
  }
}
