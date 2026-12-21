param(
  [string]$Version = 'latest',
  [string]$Dir = (Join-Path $env:LOCALAPPDATA 'bone\bin'),
  [string]$Name = 'bone',
  [switch]$Source,
  [switch]$NoDesktop
)

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
[Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
$repo = 'vincentm65/bone'
$Version = $Version.TrimStart('v')

$checkout = $null
if ($PSScriptRoot -and (Test-Path (Join-Path $PSScriptRoot '..\Cargo.toml'))) {
  $checkout = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
  if (-not $PSBoundParameters.ContainsKey('Version')) { $Source = $true }
}

function Put($from, $to) {
  $leaf = Split-Path $to -Leaf
  $folder = Split-Path $to
  New-Item -ItemType Directory -Force -Path $folder | Out-Null
  Get-ChildItem -LiteralPath $folder -Filter "$leaf.*.old" -ErrorAction SilentlyContinue |
    Remove-Item -Force -ErrorAction SilentlyContinue
  if (Test-Path -LiteralPath $to) {
    try { Remove-Item -LiteralPath $to -Force }
    catch { Rename-Item -LiteralPath $to -NewName "$leaf.$([DateTimeOffset]::Now.ToUnixTimeSeconds()).old" }
  }
  Copy-Item -LiteralPath $from -Destination $to
}

function Download {
  $asset = 'bone-win32-x64.zip'
  $base = if ($Version -eq 'latest') { "https://github.com/$repo/releases/latest/download" }
    else { "https://github.com/$repo/releases/download/v$Version" }
  $tmp = Join-Path ([IO.Path]::GetTempPath()) "bone-install-$([guid]::NewGuid())"
  New-Item -ItemType Directory -Path $tmp | Out-Null
  try {
    Write-Host "downloading bone ($Version, windows-x64)"
    Invoke-WebRequest -UseBasicParsing -Uri "$base/$asset" -OutFile (Join-Path $tmp $asset)
    Invoke-WebRequest -UseBasicParsing -Uri "$base/SHA256SUMS" -OutFile (Join-Path $tmp 'SHA256SUMS')
    $want = Get-Content (Join-Path $tmp 'SHA256SUMS') |
      Where-Object { $_ -match "^(\S+)\s+\*?$([regex]::Escape($asset))$" } | ForEach-Object { $Matches[1] }
    $got = (Get-FileHash -Algorithm SHA256 -LiteralPath (Join-Path $tmp $asset)).Hash
    if (-not $want -or $want -ne $got) { throw "$asset does not match its checksum; try again" }
    Expand-Archive -LiteralPath (Join-Path $tmp $asset) -DestinationPath (Join-Path $tmp 'x')
    Put (Join-Path $tmp 'x\bone.exe') (Join-Path $Dir "$Name.exe")
    Put (Join-Path $tmp 'x\bone-gui.exe') (Join-Path $Dir 'bone-gui.exe')
  } finally {
    Remove-Item -Recurse -Force -LiteralPath $tmp -ErrorAction SilentlyContinue
  }
}

function Needs {
  $missing = @()
  if (-not $checkout -and -not (Get-Command git -ErrorAction SilentlyContinue)) { $missing += 'Git: winget install Git.Git' }
  if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
    $missing += 'Rust: winget install Rustlang.Rustup'
  } elseif ([int]((rustc --version) -split '[ .]')[2] -lt 95) {
    $missing += 'Rust 1.95 or newer: rustup update'
  }
  $vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
  $vc = (Test-Path $vswhere) -and (& $vswhere -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath)
  if (-not $vc) {
    $missing += 'the MSVC build tools: winget install Microsoft.VisualStudio.2022.BuildTools --override "--quiet --wait --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"'
  }
  if ($missing) {
    throw "building bone needs:`n  $($missing -join "`n  ")`nInstall them, open a new terminal, then run this again. Or leave out -Source to download a ready-made bone."
  }
}

function Build {
  Needs
  $src = $checkout
  if (-not $src) {
    $src = Join-Path $env:LOCALAPPDATA 'bone\src'
    if (Test-Path (Join-Path $src '.git')) {
      Write-Host "updating $src"
      git -C $src pull --ff-only --quiet
    } else {
      Write-Host "cloning bone into $src"
      git clone --quiet "https://github.com/$repo.git" $src
    }
    if ($LASTEXITCODE) { throw 'git failed' }
  }
  $manifest = Join-Path $src 'Cargo.toml'
  $built = Join-Path $src 'target\release\bone.exe'
  cargo build --release --locked -p bone --manifest-path $manifest
  if ($LASTEXITCODE) { throw 'cargo build failed' }
  Put $built (Join-Path $Dir "$Name.exe")
  cargo build --release --locked -p bone --features windowed --manifest-path $manifest
  if ($LASTEXITCODE) { throw 'cargo build failed' }
  Put $built (Join-Path $Dir 'bone-gui.exe')
}

function Shortcuts {
  $gui = Join-Path $Dir 'bone-gui.exe'
  $shell = New-Object -ComObject WScript.Shell
  foreach ($folder in 'Programs', 'Desktop') {
    $link = $shell.CreateShortcut((Join-Path ([Environment]::GetFolderPath($folder)) 'Bone.lnk'))
    $link.TargetPath = $gui
    $link.Arguments = '--gui'
    $link.WorkingDirectory = $env:USERPROFILE
    $link.IconLocation = "$gui,0"
    $link.Description = 'Open the Bone desktop app'
    $link.Save()
  }
  Write-Host 'added Bone to the Start menu and the desktop'
}

function AddToPath {
  $user = [Environment]::GetEnvironmentVariable('Path', 'User')
  if (($user -split ';') -contains $Dir) { return }
  [Environment]::SetEnvironmentVariable('Path', $(if ($user) { "$($user.TrimEnd(';'));$Dir" } else { $Dir }), 'User')
  $env:Path = "$env:Path;$Dir"
  Write-Host "added $Dir to your PATH; open a new terminal to run bone there"
}

try {
  if ($Source) { Build } else { Download }
  $exe = Join-Path $Dir "$Name.exe"
  $installed = & $exe --version
  if ($LASTEXITCODE -or -not $installed) { throw "$exe is installed but does not run here (exit code $LASTEXITCODE)" }
  if (-not $NoDesktop) { Shortcuts }
  AddToPath
  Write-Host "installed $installed as $exe"
} catch {
  Write-Host "bone install: $($_.Exception.Message)" -ForegroundColor Red
  if ($PSCommandPath -or $env:BONE_SCRIPT) { exit 1 }
}
