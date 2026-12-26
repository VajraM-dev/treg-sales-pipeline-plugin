$ErrorActionPreference = 'Stop'

function Fail {
  param([string]$Message)
  throw $Message
}

function Get-RemoteFile {
  param([string]$Url, [string]$Path)
  try {
    Invoke-WebRequest -Uri $Url -OutFile $Path -UseBasicParsing
  } catch {
    Fail "Could not download $Url."
  }
}

if ([Environment]::OSVersion.Platform -ne [System.PlatformID]::Win32NT) {
  Fail "This installer is for Windows. On macOS or Linux, run install.sh."
}

try {
  [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
} catch {
}

$arch = $env:PROCESSOR_ARCHITECTURE
if ($env:PROCESSOR_ARCHITEW6432) {
  $arch = $env:PROCESSOR_ARCHITEW6432
}
switch -Regex (([string]$arch).ToUpperInvariant()) {
  '^(AMD64|ARM64)$' { $target = 'x86_64-pc-windows-msvc' }
  default { Fail "Unsupported processor: $arch. This installer supports 64-bit Windows." }
}

$releases = 'https://github.com/VajraM-dev/treg-sales-pipeline-plugin/releases'
$version = $env:PIPELINE_VERSION
$baseUrl = $env:PIPELINE_BASE_URL
if ([string]::IsNullOrEmpty($baseUrl)) {
  if ([string]::IsNullOrEmpty($version)) {
    $baseUrl = "$releases/latest/download"
  } else {
    $baseUrl = "$releases/download/v" + $version.TrimStart('v')
  }
}
$baseUrl = $baseUrl.TrimEnd('/')

if (-not ($baseUrl -match '^https://' -or $baseUrl -match '^http://(127\.0\.0\.1|localhost)([:/]|$)')) {
  Fail "The download address must use HTTPS."
}

$file = "pipeline-$target.zip"

$localAppData = $env:LOCALAPPDATA
if ([string]::IsNullOrEmpty($localAppData)) {
  Fail "LOCALAPPDATA is not set."
}
$dest = Join-Path $localAppData 'Programs\sales-pipeline'

$tmp = Join-Path ([IO.Path]::GetTempPath()) ('sales-pipeline-' + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $tmp -Force | Out-Null

try {
  $archive = Join-Path $tmp $file
  Get-RemoteFile "$baseUrl/$file" $archive

  if (-not [string]::IsNullOrEmpty($env:PIPELINE_SHA256)) {
    $expected = $env:PIPELINE_SHA256
  } else {
    $sums = Join-Path $tmp 'SHA256SUMS'
    Get-RemoteFile "$baseUrl/SHA256SUMS" $sums
    $expected = $null
    foreach ($line in (Get-Content -LiteralPath $sums)) {
      if ($line -match '^\s*([0-9A-Fa-f]{64})\s+\*?(.+?)\s*$') {
        if ($Matches[2] -eq $file) {
          $expected = $Matches[1]
          break
        }
      }
    }
    if ([string]::IsNullOrEmpty($expected)) {
      Fail "The checksum file has no entry for $file."
    }
  }

  $expected = $expected.Trim().ToLowerInvariant()
  if ($expected -notmatch '^[0-9a-f]{64}$') {
    Fail "The expected checksum is not a valid SHA-256 value."
  }
  $actual = (Get-FileHash -LiteralPath $archive -Algorithm SHA256).Hash.ToLowerInvariant()
  if ($actual -ne $expected) {
    Remove-Item -LiteralPath $archive -Force -ErrorAction SilentlyContinue
    Fail "The download did not match its checksum. Nothing was installed."
  }

  $unpack = Join-Path $tmp 'unpack'
  Expand-Archive -LiteralPath $archive -DestinationPath $unpack -Force
  $found = Get-ChildItem -LiteralPath $unpack -Recurse -File -Filter 'pipeline.exe' | Select-Object -First 1
  if ($null -eq $found) {
    Fail "The download did not contain the pipeline program."
  }

  New-Item -ItemType Directory -Path $dest -Force | Out-Null
  $target = Join-Path $dest 'pipeline.exe'
  $old = $null
  if (Test-Path -LiteralPath $target) {
    $old = "$target.old"
    if (Test-Path -LiteralPath $old) {
      Remove-Item -LiteralPath $old -Force -ErrorAction SilentlyContinue
    }
    if (Test-Path -LiteralPath $old) {
      $old = "$target." + [guid]::NewGuid().ToString('N') + '.old'
    }
    Move-Item -LiteralPath $target -Destination $old -Force
  }
  try {
    Move-Item -LiteralPath $found.FullName -Destination $target -Force
  } catch {
    if ($null -ne $old -and (Test-Path -LiteralPath $old)) {
      Move-Item -LiteralPath $old -Destination $target -Force -ErrorAction SilentlyContinue
    }
    throw
  }
  if ($null -ne $old -and (Test-Path -LiteralPath $old)) {
    Remove-Item -LiteralPath $old -Force -ErrorAction SilentlyContinue
  }
  Write-Host "Installed pipeline to $target."
} finally {
  if (Test-Path -LiteralPath $tmp) {
    Remove-Item -LiteralPath $tmp -Recurse -Force -ErrorAction SilentlyContinue
  }
}

$envKeyPath = 'HKCU:\Environment'
$envKey = Get-Item -LiteralPath $envKeyPath
$pathName = 'Path'
$hasPath = $false
foreach ($name in $envKey.GetValueNames()) {
  if ($name -ieq 'Path') {
    $pathName = $name
    $hasPath = $true
    break
  }
}
if ($hasPath) {
  $userPath = [string]$envKey.GetValue($pathName, '', [Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames)
  $pathKind = $envKey.GetValueKind($pathName)
} else {
  $userPath = ''
  $pathKind = [Microsoft.Win32.RegistryValueKind]::ExpandString
}
$destNorm = $dest.TrimEnd('\')
$present = $false
foreach ($entry in ($userPath -split ';')) {
  if ($entry.Trim().TrimEnd('\') -ieq $destNorm) {
    $present = $true
    break
  }
}
if ($present) {
  Write-Host "PATH already includes $dest. Nothing changed."
} else {
  if ([string]::IsNullOrWhiteSpace($userPath)) {
    $newPath = $dest
  } else {
    $newPath = $userPath.TrimEnd(';') + ';' + $dest
  }
  Set-ItemProperty -LiteralPath $envKeyPath -Name $pathName -Value $newPath -Type $pathKind
  [Environment]::SetEnvironmentVariable('PIPELINE_InstallRefresh', '1', 'User')
  [Environment]::SetEnvironmentVariable('PIPELINE_InstallRefresh', $null, 'User')
  Write-Host "Added $dest to your user PATH. Open a new terminal to use pipeline."
}
