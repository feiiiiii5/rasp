$ErrorActionPreference = 'Stop'
$toolsDir = Split-Path -Parent $MyInvocation.MyCommand.Definition

$download = @{
  PackageName    = $env:ChocolateyPackageName
  UnzipLocation  = $toolsDir
  Url64bit       = 'https://github.com/pulkitxm/rasp/releases/download/v@VERSION@/rasp-x86_64-pc-windows-msvc.zip'
  Checksum64     = '@SHA256_WINDOWS_X86_64@'
  ChecksumType64 = 'sha256'
}
Install-ChocolateyZipPackage @download
