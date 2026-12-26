param(
    [switch]$Debug,
    [string[]]$Abis = @("armeabi-v7a", "arm64-v8a")
)

$ErrorActionPreference = "Stop"

# Ensure ANDROID_NDK_HOME points to an installed NDK if unset.
if (-not $env:ANDROID_NDK_HOME) {
    $ndkRoot = Join-Path $env:LOCALAPPDATA "Android\Sdk\ndk"
    if (Test-Path $ndkRoot) {
        $latest = Get-ChildItem $ndkRoot -Directory | Sort-Object Name -Descending | Select-Object -First 1
        if ($latest) {
            $env:ANDROID_NDK_HOME = $latest.FullName
            Write-Host "Using ANDROID_NDK_HOME=$($env:ANDROID_NDK_HOME)"
        }
    }
}

# Load TG_API_ID / TG_API_HASH from local.properties if not already in environment.
$propsFile = Join-Path $PSScriptRoot "..\local.properties"
if (Test-Path $propsFile) {
    Get-Content $propsFile | ForEach-Object {
        $line = $_.Trim()
        if ($line -and -not $line.StartsWith("#") -and $line.Contains("=")) {
            $idx = $line.IndexOf("=")
            $k = $line.Substring(0, $idx).Trim()
            $v = $line.Substring($idx + 1).Trim().Trim('"')
            if ($k -in @("TG_API_ID", "TG_API_HASH", "TMDB_API_KEY", "OPENSUBTITLES_API_KEY", "OMDB_PROXY_URL")) {
                if (-not [Environment]::GetEnvironmentVariable($k)) {
                    [Environment]::SetEnvironmentVariable($k, $v, "Process")
                }
            }
        }
    }
}

$argsList = @("ndk")
foreach ($abi in $Abis) {
    $argsList += @("-t", $abi)
}
$argsList += @("-p", "23", "-o", "app\src\main\jniLibs", "build")
if (-not $Debug) {
    $argsList += "--release"
}

Write-Host "Running: cargo $($argsList -join ' ')"
& cargo @argsList
if ($LASTEXITCODE -ne 0) {
    throw "cargo-ndk build failed with exit code $LASTEXITCODE"
}

Write-Host "Built libtmplayer_tv.so for: $($Abis -join ', ')"
Get-ChildItem "app\src\main\jniLibs\*\libtmplayer_tv.so" | Select-Object FullName, @{n='SizeKB';e={[math]::Round($_.Length/1KB,1)}} | Format-Table -AutoSize
